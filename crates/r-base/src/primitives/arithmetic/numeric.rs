use super::super::*;
use super::attributes::shallow_duplicate_attrib;
use r_core::support::extended::{Extended, USE_EXTENDED};
use std::borrow::Cow;

pub enum Numeric {
    Integer(Vec<i32>),
    Real(Vec<f64>),
}

pub(super) enum NumericInput<'a> {
    Integer(&'a [i32]),
    Real(&'a [f64]),
}

impl<'a> NumericInput<'a> {
    pub(super) fn into_reals(self) -> Cow<'a, [f64]> {
        match self {
            NumericInput::Real(values) => Cow::Borrowed(values),
            NumericInput::Integer(values) => Cow::Owned(integer_reals(values)),
        }
    }
}

pub(super) fn numeric_input(heap: &Heap, value: ValueId) -> Result<NumericInput<'_>, EvalError> {
    match heap.object(value) {
        // NULL participates as an empty numeric vector.
        Some(RObject::Nil) | None if value == ValueId::NIL => Ok(NumericInput::Integer(&[])),
        Some(RObject::Integer(values) | RObject::Logical(values)) => {
            Ok(NumericInput::Integer(values))
        }
        Some(RObject::Real(values)) => Ok(NumericInput::Real(values)),
        _ => Err(EvalError::TypeError(
            "non-numeric argument to binary operator",
        )),
    }
}

pub fn numeric_operands(heap: &Heap, value: ValueId) -> Result<Numeric, EvalError> {
    Ok(match numeric_input(heap, value)? {
        NumericInput::Integer(values) => Numeric::Integer(values.to_vec()),
        NumericInput::Real(values) => Numeric::Real(values.to_vec()),
    })
}

fn integer_reals(values: &[i32]) -> Vec<f64> {
    values
        .iter()
        .map(|&value| {
            if value == r_core::object::NA_INTEGER {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                f64::from(value)
            }
        })
        .collect()
}

pub fn as_reals(numeric: Numeric) -> Vec<f64> {
    match numeric {
        Numeric::Real(values) => values,
        Numeric::Integer(values) => integer_reals(&values),
    }
}

pub fn fold_numeric<T: Copy>(
    a: Vec<T>,
    b: Vec<T>,
    _op: PrimitiveId,
    f: impl Fn(T, T) -> T,
) -> Result<Vec<T>, EvalError> {
    Ok(fold_recycled(&a, &b, f))
}

/// GNU arithmetic.c's R_pow rules exactly: the finite host pow path is
/// used only after zero/unit and small integer special cases, while all
/// infinite base/exponent combinations resolve through R's explicit IEEE
/// table rather than the host libm's negative-infinity shortcuts.
pub(super) fn r_pow_gnu(x: f64, y: f64) -> f64 {
    if y == 2.0 {
        return x * x;
    }
    if x == 1.0 || y == 0.0 {
        return 1.0;
    }
    if x == 0.0 {
        if y > 0.0 {
            return 0.0;
        }
        if y < 0.0 {
            return f64::INFINITY;
        }
        return y;
    }
    if (-11.0..=11.0).contains(&x) {
        if y == 4.0 {
            return x * x * x * x;
        }
        if y == 3.0 {
            return x * x * x;
        }
    }
    if x.is_finite() && y.is_finite() {
        // Wasm pow loses a bit for some binary fractional exponents.
        // exp2 handles this base directly without taking a logarithm.
        if cfg!(target_arch = "wasm32") && x == 2.0 {
            return y.exp2();
        }
        return x.powf(y);
    }
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    if !x.is_finite() {
        if x > 0.0 {
            return if y < 0.0 { 0.0 } else { f64::INFINITY };
        }
        if y.is_finite() && y == y.floor() {
            return if y < 0.0 {
                0.0
            } else if y % 2.0 != 0.0 {
                x
            } else {
                -x
            };
        }
    }
    if !y.is_finite() && x >= 0.0 {
        if y > 0.0 {
            return if x >= 1.0 { f64::INFINITY } else { 0.0 };
        }
        return if x < 1.0 { f64::INFINITY } else { 0.0 };
    }
    f64::NAN
}

// The pinned GNU oracle prioritizes signaling NaNs, then quiet NaNs in
// operand order. Select payloads as integers so Wasm engines cannot replace
// an R missing value with an unrelated canonical NaN. This rule applies to
// arithmetic operations only, never to a copied NA or an integer result.
fn arithmetic_nan(inputs: &[f64]) -> f64 {
    const QUIET: u64 = 1 << 51;
    if USE_EXTENDED {
        // SSE2 arithmetic quiets the first NaN in operand order. Invalid
        // divisions on this target return the negative indefinite NaN.
        return inputs
            .iter()
            .find(|v| v.is_nan())
            .map_or(-f64::NAN, |v| f64::from_bits(v.to_bits() | QUIET));
    }
    let mut first = None;
    for &v in inputs {
        if v.is_nan() {
            let bits = v.to_bits();
            if bits & QUIET == 0 {
                return f64::from_bits(bits | QUIET);
            }
            first.get_or_insert(v);
        }
    }
    first.unwrap_or(f64::NAN)
}

fn real_operation(x: f64, y: f64, result: f64) -> f64 {
    if result.is_nan() && (!USE_EXTENDED || x.is_nan() || y.is_nan()) {
        arithmetic_nan(&[x, y])
    } else {
        result
    }
}

// GNU arithmetic.c myfmod and myfloor, using the runtime's double-width
// long double. The pinned compiler fuses x - floor(q) * y. In particular,
// reusing x % y would miss both the rounded-quotient correction and the
// sign of a NaN from the negated quotient.
fn subtract_product(x: f64, q: f64, y: f64) -> f64 {
    let factor = -q.floor();
    let result = factor.mul_add(y, x);
    if result.is_nan() {
        arithmetic_nan(&[x, factor, y])
    } else {
        result
    }
}

fn opposite_signs(x: f64, y: f64) -> bool {
    (x < 0. && y > 0.) || (x > 0. && y < 0.)
}

const DIVISION_EPSILON: f64 = if USE_EXTENDED {
    1. / ((1u64 << 63) as f64)
} else {
    f64::EPSILON
};

fn real_modulus(x: f64, y: f64, warnings: &mut usize) -> f64 {
    if y == 0. {
        return f64::NAN;
    }
    if y.abs() * DIVISION_EPSILON > 1. && x.is_finite() && x.abs() <= y.abs() {
        return if x.abs() == y.abs() {
            0.
        } else if opposite_signs(x, y) {
            x + y
        } else {
            x
        };
    }
    let quotient = real_operation(x, y, x / y);
    if quotient.is_finite() && quotient.abs() * DIVISION_EPSILON > 1. {
        *warnings += 1;
    }
    if USE_EXTENDED {
        if quotient.is_finite() {
            return Extended::corrected_division(x, y, quotient, true);
        }
        // Conversion to x87 quiets signaling inputs. Its binary operations
        // prefer the larger NaN significand; invalid infinity subtraction
        // without an input NaN produces the x87 indefinite value.
        return [x, y]
            .into_iter()
            .filter(|v| v.is_nan())
            .map(|v| f64::from_bits(v.to_bits() | (1 << 51)))
            .max_by_key(|v| v.abs().to_bits())
            .unwrap_or(-f64::NAN);
    }
    let remainder = subtract_product(x, quotient, y);
    subtract_product(remainder, real_operation(remainder, y, remainder / y), y)
}

fn real_floor_division(x: f64, y: f64) -> f64 {
    let q = real_operation(x, y, x / y);
    if y == 0. || q.abs() * DIVISION_EPSILON > 1. || !q.is_finite() {
        return q;
    }
    if q.abs() < 1. {
        return if q < 0. || opposite_signs(x, y) {
            -1.
        } else {
            0.
        };
    }
    if USE_EXTENDED {
        return Extended::corrected_division(x, y, q, false);
    }
    let remainder = subtract_product(x, q, y);
    q.floor() + (remainder / y).floor()
}

pub(super) fn fold_real_arithmetic(
    op: PrimitiveId,
    a: &[f64],
    b: &[f64],
    warnings: &mut usize,
) -> Vec<f64> {
    match op {
        ADD => fold_real_fast(a, b, |x, y| x + y),
        SUB => fold_real_fast(a, b, |x, y| x - y),
        MUL => fold_real_fast(a, b, |x, y| x * y),
        POW => fold_recycled(a, b, |x, y| {
            // R_pow returns y itself when x is zero and y is NaN.
            if x == 0. && y.is_nan() {
                y
            } else {
                real_operation(x, y, r_pow_gnu(x, y))
            }
        }),
        IDIV => fold_recycled(a, b, real_floor_division),
        MOD => fold_recycled(a, b, |x, y| real_modulus(x, y, warnings)),
        _ => fold_real_fast(a, b, |x, y| x / y),
    }
}

/// A full reduction allows the compiler to test several lanes at once.
/// Early exit inhibits vectorization on the common, all-numeric path.
pub(super) fn contains_nan(values: &[f64]) -> bool {
    values.iter().fold(false, |seen, x| seen | x.is_nan())
}

/// Compute simple IEEE arithmetic without per-element NaN branches so LLVM can
/// vectorize the hot pass, then restore GNU NaN payloads only if any NaN appears.
fn fold_real_fast(a: &[f64], b: &[f64], mut f: impl FnMut(f64, f64) -> f64) -> Vec<f64> {
    let mut out = fold_recycled(a, b, &mut f);
    if contains_nan(&out) {
        fixup_real_nans(a, b, &mut out);
    }
    out
}

#[cold]
fn fixup_real_nans(a: &[f64], b: &[f64], out: &mut [f64]) {
    let na_len = a.len();
    let nb_len = b.len();
    for (i, slot) in out.iter_mut().enumerate() {
        if slot.is_nan() {
            let x = if na_len == 1 { a[0] } else { a[i % na_len] };
            let y = if nb_len == 1 { b[0] } else { b[i % nb_len] };
            if !USE_EXTENDED || x.is_nan() || y.is_nan() {
                *slot = arithmetic_nan(&[x, y]);
            }
        }
    }
}

/// Recycle an operand only where its length demands it. Equal-length and
/// scalar-vector operations can walk straight through the contiguous slices.
pub(super) fn fold_recycled<T: Copy>(a: &[T], b: &[T], mut f: impl FnMut(T, T) -> T) -> Vec<T> {
    match (a, b) {
        ([], _) | (_, []) => Vec::new(),
        ([x], ys) => ys.iter().map(|&y| f(*x, y)).collect(),
        (xs, [y]) => xs.iter().map(|&x| f(x, *y)).collect(),
        (xs, ys) if xs.len() == ys.len() => xs.iter().zip(ys).map(|(&x, &y)| f(x, y)).collect(),
        (xs, ys) => (0..xs.len().max(ys.len()))
            .map(|i| f(xs[i % xs.len()], ys[i % ys.len()]))
            .collect(),
    }
}

/// Numeric contents of a vector as doubles — the extraction the statistics
/// share. Logicals and integers coerce up exactly as GNU's as-double.
pub fn numerics_of(heap: &Heap, value: ValueId) -> Result<Vec<f64>, EvalError> {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    match heap.object(value) {
        Some(RObject::Real(v)) => Ok(v.clone()),
        Some(RObject::Integer(v)) => Ok(v
            .iter()
            .map(|x| {
                if *x == r_core::object::NA_INTEGER {
                    na
                } else {
                    *x as f64
                }
            })
            .collect()),
        Some(RObject::Logical(v)) => Ok(v
            .iter()
            .map(|x| {
                if *x == r_core::object::NA_INTEGER {
                    na
                } else {
                    *x as f64
                }
            })
            .collect()),
        _ => Err(EvalError::TypeError("statistic requires numeric")),
    }
}

/// Lenient positional collection: up to `max` arguments in call order,
/// named or not — the caller interprets positions. GNU's exact matching
/// of trailing named flags rides along positionally here because every
/// consumer reads trailing slots with their own defaults.
pub fn eval_args_up_to(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    max: usize,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    while operands.len() < max {
        let (car, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        if car == ValueId::MISSING {
            break;
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        operands.push(force_if_promise(heap, interner, evaluated)?);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(operands)
}

/// sign — the signum as double throughout exactly as GNU: even integer
/// input yields double output, NA propagates.
pub fn sign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_math1 case 4 exactly — sign is a member of the Math group
    // generic: the group method dispatches first, the input's entire
    // attribute chain riding the result exactly as math1's
    // SHALLOW_DUPLICATE_ATTRIB epilogue arranges.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", SIGN, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    // GNU's validation rules exactly as do_math1 arranges — complex
    // operands refuse through the cmathfuns gate, non-numeric operands
    // raising the mathematical-function message verbatim.
    if matches!(heap.object(operands[0]), Some(RObject::Complex(_))) {
        return Err(EvalError::TypeError("unimplemented complex function").into());
    }
    let sign_valid = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    if !sign_valid {
        return Err(EvalError::TypeError("non-numeric argument to mathematical function").into());
    }
    let values = numeric_vector(heap, operands[0]);
    let out: Vec<f64> = values
        .iter()
        .map(|&v| {
            if v.is_nan() {
                v
            } else if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    Ok(shallow_duplicate_attrib(heap, result, operands[0]))
}
