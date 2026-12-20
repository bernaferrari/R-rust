use super::super::*;
use super::attributes::{math2_attrib, shallow_duplicate_attrib};
use super::complex::{
    complex_na, complex_sqrt, complex_zacos, complex_zacosh, complex_zasin, complex_zasinh,
    complex_zatan, complex_zatanh,
};
use super::complex_ops;
use r_math::special::mlutils::R_pow_di as pow_di;

/// Elementwise unary math — `sqrt`/`exp`/`log`/`abs` over real-coerced
/// inputs. NA inputs yield NA outputs; domain behavior matches IEEE, which
/// is what GNU inherits from libm.
pub fn math_unary(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's Math-group attribute rules exactly — the input's whole
    // attribute chain rides the result untouched exactly as math1's
    // SHALLOW_DUPLICATE_ATTRIB epilogue arranges.
    let input = eval_args(heap, interner, args, caller_env, 1)?[0];
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", op, args, caller_env, &[input])?
    {
        return Ok(value);
    }
    let result = math_unary_inner(heap, interner, op, args, input, caller_env)?;
    Ok(shallow_duplicate_attrib(heap, result, input))
}

/// Retain the original call, including aliases and unexpanded dots.
/// Internal adapters without a public call still need a synthetic head.
pub(super) fn signal_nans_produced(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fname: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let current = heap.eval.primitive_call;
    let call = match heap.object(current) {
        Some(RObject::Language { car, .. })
            if !matches!(heap.object(*car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal") =>
        {
            current
        }
        _ => {
            let name = interner.intern_symbol(fname);
            let car = heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
            heap.alloc(RObject::Language {
                car,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
    };
    crate::primitives::conditions::signal_warning_with_call(
        heap,
        interner,
        "NaNs produced",
        caller_env,
        call,
    )
}

/// Binary exponent exactly as C99 logb for finite nonzero doubles,
/// including the normalized exponent of a subnormal's leading bit.
fn logb_finite_nonzero(x: f64) -> f64 {
    let bits = x.abs().to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    if biased != 0 {
        return (biased - 1023) as f64;
    }
    let mantissa = bits & ((1u64 << 52) - 1);
    let highest = 63 - mantissa.leading_zeros() as i32;
    (highest - 1074) as f64
}

/// GNU nmath/fround.c compares the two representable decimal endpoints,
/// resolving equal distances toward the even multiple. Both fround and
/// fprec use R_pow_di's binary64 multiplication order for each scale.
pub(super) fn fround_gnu(x: f64, digits: f64) -> f64 {
    const MAX_DIGITS: i32 = 308 + 15;
    const MAX10E: i32 = 308;
    if x.is_nan() || digits.is_nan() {
        let na_bits = r_core::object::NA_REAL_BITS;
        if x.to_bits() == na_bits || digits.to_bits() == na_bits {
            return f64::from_bits(na_bits);
        }
        return x + digits;
    }
    if !x.is_finite() {
        return x;
    }
    if digits > MAX_DIGITS as f64 || x == 0.0 {
        return x;
    }
    if digits < -(MAX10E as f64) {
        return 0.0;
    }
    if digits == 0.0 {
        return x.round_ties_even();
    }
    let dig = (digits + 0.5).floor() as i32;
    let negative = x < 0.0;
    let ax = x.abs();
    // M_LOG10_2 * (0.5 + logb(x)), the inexpensive lower-bound-shaped
    // logarithm used only for fround's no-rounding-needed predicate.
    let l10x = std::f64::consts::LOG10_2 * (0.5 + logb_finite_nonzero(ax));
    if l10x + dig as f64 > 15.0 {
        return x;
    }
    let (pow10, p10, x10) = if dig <= MAX10E {
        let pow10 = pow_di(10.0, dig);
        (pow10, 1.0, ax * pow10)
    } else {
        let e10 = dig - MAX10E;
        let p10 = pow_di(10.0, e10);
        let pow10 = pow_di(10.0, MAX10E);
        (pow10, p10, (ax * pow10) * p10)
    };
    let i10 = x10.floor();
    let xd = i10 / pow10 / p10;
    let xu = x10.ceil() / pow10 / p10;
    let du = xu - ax;
    let dd = ax - xd;
    let rounded = if du < dd || ((i10 % 2.0).abs() == 1.0 && du == dd) {
        xu
    } else {
        xd
    };
    if negative { -rounded } else { rounded }
}

fn math_unary_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    input: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's complex mathematics exactly: abs answers the modulus as a
    // real vector; sqrt/exp/log evaluate their principal branches in the
    // complex plane — exp(z) = e^re·(cos im + i·sin im), log the
    // principal logarithm, sqrt the principal root.
    if let Some(RObject::Complex(vals)) = heap.object(input) {
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let is_na = |z: &r_core::object::RComplex| {
            z.r.to_bits() == r_core::object::NA_REAL_BITS
                || z.i.to_bits() == r_core::object::NA_REAL_BITS
        };
        if op == ABS {
            let out: Vec<f64> = vals
                .iter()
                .map(|z| if is_na(z) { na } else { z.r.hypot(z.i) })
                .collect();
            return Ok(heap.alloc(RObject::Real(out)));
        }
        let out: Vec<r_core::object::RComplex> = vals
            .iter()
            .map(|z| {
                if is_na(z) {
                    r_core::object::RComplex { r: na, i: na }
                } else {
                    match op {
                        EXP => {
                            let m = z.r.exp();
                            if z.i == 0.0 || z.r == f64::NEG_INFINITY {
                                return r_core::object::RComplex {
                                    r: m * if z.i.is_finite() { z.i.cos() } else { 1.0 },
                                    i: if z.i.is_finite() {
                                        0.0f64.copysign(z.i.sin())
                                    } else {
                                        0.0
                                    },
                                };
                            }
                            if z.r == f64::INFINITY && !z.i.is_finite() {
                                return r_core::object::RComplex { r: m, i: f64::NAN };
                            }
                            r_core::object::RComplex {
                                r: m * z.i.cos(),
                                i: m * z.i.sin(),
                            }
                        }
                        LOG => r_core::object::RComplex {
                            r: complex_ops::log_abs(*z),
                            i: z.i.atan2(z.r),
                        },
                        SQRT => complex_sqrt(*z),
                        ACOSH => complex_zacosh(*z),
                        ASINH => complex_zasinh(*z),
                        ATANH => complex_zatanh(*z),
                        _ => r_core::object::RComplex { r: na, i: na },
                    }
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    // GNU's math validation rules exactly — non-numeric operands raise
    // the mathematical-function message exactly as the math dispatch
    // arranges.
    let math_valid = matches!(
        heap.object(input),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    if !math_valid {
        return Err(RSignal::error(EvalError::TypeError(
            "non-numeric argument to mathematical function",
        )));
    }
    if op == ABS {
        match heap.object(input) {
            Some(RObject::Real(values)) => {
                heap.check_allocation(values.len(), size_of::<f64>())?;
                let out = values.iter().map(|x| x.abs()).collect();
                return Ok(heap.alloc(RObject::Real(out)));
            }
            Some(RObject::Integer(values) | RObject::Logical(values)) => {
                heap.check_allocation(values.len(), size_of::<i32>())?;
                // NA_INTEGER is i32::MIN, which wrapping_abs preserves.
                let out = values.iter().map(|x| x.wrapping_abs()).collect();
                return Ok(heap.alloc(RObject::Integer(out)));
            }
            _ => unreachable!(),
        }
    }
    let values = reals_of_value(heap, input).map_err(RSignal::from)?;
    let out: Vec<f64> = values
        .iter()
        .map(|v| {
            // GNU's math1 loop preserves incoming NaN payloads exactly and
            // only NA inputs canonicalize to NA — `ISNAN(x)` guarding the
            // copyback there covers both because NA is one particular NaN
            // payload. Distinguishing the bit pattern here keeps ordinary
            // NaN from collapsing into NA.
            if v.to_bits() == r_core::object::NA_REAL_BITS {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                match op {
                    SQRT => v.sqrt(),
                    #[cfg(target_arch = "wasm32")]
                    EXP => r_math::wasm_real::exp(*v),
                    #[cfg(not(target_arch = "wasm32"))]
                    EXP => v.exp(),
                    LOG => v.ln(),
                    FLOOR => v.floor(),
                    CEILING => v.ceil(),
                    TRUNC => v.trunc(),
                    EXPM1 => v.exp_m1(),
                    LOG1P => v.ln_1p(),
                    ACOSH => v.acosh(),
                    ASINH => v.asinh(),
                    ATANH => v.atanh(),
                    COSPI => cospi_exact(*v),
                    SINPI => sinpi_exact(*v),
                    TANPI => tanpi_exact(*v),
                    _ => v.abs(),
                }
            }
        })
        .collect();
    // GNU's domain warning exactly: a NaN produced from non-NaN input
    // raises "NaNs produced" — the deferred attribution reconstructing
    // the primitive call from its raw argument syntax exactly as
    // findCall answers it.
    let na_bits = r_core::object::NA_REAL_BITS;
    let produced = out.iter().any(|v| v.is_nan() && v.to_bits() != na_bits)
        && values.iter().enumerate().any(|(i, v)| {
            !v.is_nan()
                && out
                    .get(i)
                    .map(|o| o.is_nan() && o.to_bits() != na_bits)
                    .unwrap_or(false)
        });
    if produced {
        let fname = match op {
            SQRT => "sqrt",
            LOG => "log",
            EXP => "exp",
            ACOSH => "acosh",
            ASINH => "asinh",
            ATANH => "atanh",
            COSPI => "cospi",
            SINPI => "sinpi",
            TANPI => "tanpi",
            EXPM1 => "expm1",
            LOG1P => "log1p",
            FLOOR => "floor",
            CEILING => "ceiling",
            TRUNC => "trunc",
            _ => "abs",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    Ok(heap.alloc(RObject::Real(out)))
}

// On a coordinate axis the zero factor in the complex trigonometric
// identities is exact, even when the other factor overflows or is undefined.
// Avoid Inf * 0 and NaN * 0 without losing the sign of a directed zero.
fn trig_product(x: f64, y: f64) -> f64 {
    if x == 0.0 && !y.is_finite() {
        return if y.is_nan() { x } else { x * y.signum() };
    }
    if y == 0.0 && !x.is_finite() {
        return if x.is_nan() { y } else { y * x.signum() };
    }
    x * y
}

/// sin/cos/tan and the log10/log2/gamma family — GNU's do_math1 and
/// do_log1arg arrangement exactly: the Math group dispatches first, the
/// elementwise computation answering over real-coerced or complex inputs,
/// the input's entire attribute chain riding the result exactly as
/// SHALLOW_DUPLICATE_ATTRIB arranges.
pub fn trig_unary(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::{NA_REAL_BITS, RComplex};
    let argc = raw_args(heap, args).len();
    if argc != 1 {
        let name = match op {
            LOG10 => "log10",
            LOG2 => "log2",
            SIN => "sin",
            COS => "cos",
            TAN => "tan",
            ASIN => "asin",
            ACOS => "acos",
            ATAN => "atan",
            SINH => "sinh",
            COSH => "cosh",
            TANH_F => "tanh",
            ASINH => "asinh",
            ACOSH => "acosh",
            ATANH => "atanh",
            COSPI => "cospi",
            SINPI => "sinpi",
            TANPI => "tanpi",
            GAMMAFN => "gamma",
            LGAMMAFN => "lgamma",
            DIGAMMA => "digamma",
            TRIGAMMA => "trigamma",
            FACTORIAL => "factorial",
            LFACTORIAL => "lfactorial",
            _ => "math",
        };
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to '{name}' which requires 1",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(value) =
        dispatch::group_method(heap, interner, "Math", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        if !matches!(
            op,
            LOG10 | LOG2 | SIN | COS | SINH | COSH | ASIN | ACOS | ATAN | TAN | TANH_F
        ) {
            return Err(EvalError::TypeError("unimplemented complex function").into());
        }
        let log_base = matches!(op, LOG10 | LOG2);
        // do_log1arg routes complex arguments through complex_math2, whose
        // empty result has no attributes, even when the input is named.
        if log_base && vals.is_empty() {
            return Ok(heap.alloc(RObject::Complex(Vec::new())));
        }
        let na = f64::from_bits(NA_REAL_BITS);
        let mut produced_nan = false;
        let out: Vec<RComplex> = vals
            .iter()
            .map(|z| {
                // z_logbase is a binary operation in GNU R. Unlike
                // cmath1 it lets clog observe the individual components.
                // Infinity dominates NaN in the modulus. Otherwise carry
                // the first NaN payload, including R's distinguished NA.
                if log_base && (z.r.is_nan() || z.i.is_nan()) {
                    if z.r.is_infinite() || z.i.is_infinite() {
                        return RComplex {
                            r: f64::INFINITY,
                            i: f64::NAN,
                        };
                    }
                    let part = if z.r.is_nan() { z.r } else { z.i };
                    return RComplex { r: part, i: part };
                }
                if complex_na(*z) {
                    return RComplex { r: na, i: na };
                }
                let (a, b) = (z.r, z.i);
                let value = match op {
                    // GNU z_logbase divides the principal logarithms as
                    // complex numbers, including the imaginary NaN at zero.
                    LOG10 | LOG2 => {
                        let base = if op == LOG10 {
                            std::f64::consts::LN_10
                        } else {
                            std::f64::consts::LN_2
                        };
                        complex_ops::divide(
                            RComplex {
                                r: complex_ops::log_abs(*z),
                                i: b.atan2(a),
                            },
                            RComplex { r: base, i: 0.0 },
                        )
                    }
                    ASIN => complex_zasin(*z),
                    ACOS => complex_zacos(*z),
                    ATAN => complex_zatan(*z),
                    SIN => RComplex {
                        r: trig_product(a.sin(), b.cosh()),
                        i: trig_product(a.cos(), b.sinh()),
                    },
                    COS => RComplex {
                        r: trig_product(a.cos(), b.cosh()),
                        i: trig_product(-a.sin(), b.sinh()),
                    },
                    SINH => RComplex {
                        r: trig_product(a.sinh(), b.cos()),
                        i: trig_product(a.cosh(), b.sin()),
                    },
                    COSH => RComplex {
                        r: trig_product(a.cosh(), b.cos()),
                        i: trig_product(a.sinh(), b.sin()),
                    },
                    TAN | TANH_F => {
                        // tan(z) = -i * tanh(i * z).
                        let (a, b) = if op == TAN { (-b, a) } else { (a, b) };
                        // tanh = sinh/cosh stabilized through the tanh(a)
                        // composition — dividing numerator and denominator
                        // by cosh(a) keeps large-real inputs finite exactly
                        // as libm's saturated complex tanh.
                        let ta = a.tanh();
                        let num = RComplex {
                            r: ta * b.cos(),
                            i: b.sin(),
                        };
                        let den = RComplex {
                            r: b.cos(),
                            i: ta * b.sin(),
                        };
                        let denom = den.r * den.r + den.i * den.i;
                        if denom == 0.0 {
                            RComplex {
                                r: f64::NAN,
                                i: f64::NAN,
                            }
                        } else {
                            let re = (num.r * den.r + num.i * den.i) / denom;
                            let im = (num.i * den.r - num.r * den.i) / denom;
                            if op == TAN {
                                RComplex { r: im, i: -re }
                            } else {
                                RComplex { r: re, i: im }
                            }
                        }
                    }
                    _ => unreachable!("unexpected primitive in trig_unary"),
                };
                // complex.c:cmath1 warns once only for a newly produced NaN.
                produced_nan |=
                    (value.r.is_nan() || value.i.is_nan()) && !a.is_nan() && !b.is_nan();
                value
            })
            .collect();
        if produced_nan && !heap.conditions.warn_suppressed {
            let name = match op {
                LOG10 => Some("log10"),
                LOG2 => Some("log2"),
                SIN => Some("sin"),
                COS => Some("cos"),
                SINH => Some("sinh"),
                COSH => Some("cosh"),
                _ => None,
            };
            if let Some(name) = name {
                r_math::error::warn_message_to(
                    &format!("NaNs produced in function \"{name}\""),
                    &mut heap.math.warnings,
                );
            }
        }
        let result = heap.alloc(RObject::Complex(out));
        // GNU's complex_math1 epilogue exactly — the input's attribute
        // chain riding the complex result exactly as the real path.
        return Ok(shallow_duplicate_attrib(heap, result, operands[0]));
    }
    let values = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let out: Vec<f64> = values
        .iter()
        .map(|v| {
            if v.is_nan() {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                match op {
                    SIN => v.sin(),
                    COS => v.cos(),
                    SINH => v.sinh(),
                    COSH => v.cosh(),
                    TANH_F => v.tanh(),
                    LOG10 => v.log10(),
                    LOG2 => v.log2(),
                    TAN => v.tan(),
                    ASIN => v.asin(),
                    ACOS => v.acos(),
                    ATAN => v.atan(),
                    GAMMAFN => {
                        r_math::special::gamma::gammafn_with_warnings(*v, &mut heap.math.warnings)
                    }
                    LGAMMAFN => {
                        r_math::special::gamma::lgammafn_with_warnings(*v, &mut heap.math.warnings)
                    }
                    DIGAMMA => r_math::special::polygamma::digamma(*v),
                    TRIGAMMA => r_math::special::polygamma::trigamma(*v),
                    // factorial and lfactorial are gamma(x+1) exactly as
                    // GNU's math1.c.
                    FACTORIAL => r_math::special::gamma::gammafn_with_warnings(
                        *v + 1.0,
                        &mut heap.math.warnings,
                    ),
                    LFACTORIAL => r_math::special::gamma::lgammafn_with_warnings(
                        *v + 1.0,
                        &mut heap.math.warnings,
                    ),
                    _ => v.tanh(),
                }
            }
        })
        .collect();
    // GNU's domain warning exactly as math_unary arranges — a NaN
    // produced from non-NaN input raising the deferred "NaNs produced"
    // with the primitive call reconstructed from raw argument syntax.
    let na_bits = r_core::object::NA_REAL_BITS;
    let produced = values.iter().enumerate().any(|(i, v)| {
        !v.is_nan()
            && out
                .get(i)
                .map(|o| o.is_nan() && o.to_bits() != na_bits)
                .unwrap_or(false)
    });
    if produced {
        let fname = match op {
            GAMMAFN => "gamma",
            LGAMMAFN => "lgamma",
            DIGAMMA => "digamma",
            TRIGAMMA => "trigamma",
            FACTORIAL => "factorial",
            LFACTORIAL => "lfactorial",
            SIN => "sin",
            COS => "cos",
            TAN => "tan",
            ASIN => "asin",
            ACOS => "acos",
            ATAN => "atan",
            SINH => "sinh",
            COSH => "cosh",
            _ => "tanh",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    let result = heap.alloc(RObject::Real(out));
    Ok(shallow_duplicate_attrib(heap, result, operands[0]))
}

/// GNU sinpi exactness: integer inputs are exactly zero, half-integers
/// exactly ±1 — computed by remainder reduction into (-1, 1], matching
/// GNU R's `src/nmath/cospi.c` so `sinpi(x + 2*k) == sinpi(x)` bit-for-bit.
pub fn sinpi_exact(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return f64::NAN;
    }
    let mut r = x % 2.0;
    if r <= -1.0 {
        r += 2.0;
    } else if r > 1.0 {
        r -= 2.0;
    }
    if r == 0.0 || r == 1.0 {
        return 0.0;
    }
    if r == 0.5 {
        return 1.0;
    }
    if r == -0.5 {
        return -1.0;
    }
    (r * std::f64::consts::PI).sin()
}

/// GNU cospi exactness: integer inputs alternate ±1, half-integers are
/// exactly zero, matching GNU R's `src/nmath/cospi.c`.
pub fn cospi_exact(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return f64::NAN;
    }
    let r = x.abs() % 2.0;
    if r % 1.0 == 0.5 {
        return 0.0;
    }
    if r == 1.0 {
        return -1.0;
    }
    if r == 0.0 {
        return 1.0;
    }
    (r * std::f64::consts::PI).cos()
}

/// GNU `Rtanpi` exactly: reduce modulo one period into (-1/2, 1/2],
/// answer NaN at the half-period singularity, and keep integral and
/// quarter-period inputs exact.
pub fn tanpi_exact(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x.is_infinite() {
        return f64::NAN;
    }
    let mut r = x % 1.0;
    if r <= -0.5 {
        r += 1.0;
    } else if r > 0.5 {
        r -= 1.0;
    }
    if r == 0.0 {
        0.0
    } else if r == 0.5 {
        f64::NAN
    } else if r == 0.25 {
        1.0
    } else if r == -0.25 {
        -1.0
    } else {
        (r * std::f64::consts::PI).tan()
    }
}

/// lgamma(x + 1) — log-factorial exactly as GNU's multinomial needs.
pub fn lgamma1p(x: f64, warnings: &mut r_math::error::WarningSink) -> f64 {
    r_math::special::gamma::lgammafn1p_with_warnings(x, warnings)
}

pub(in crate::primitives) fn log_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's log rules exactly — match formal names (x, base) like
    // do_log's matchArgs before deciding between unary natural log and
    // two-argument base-log division.
    let raw_matched = r_core::prim::match_raw_args(heap, interner, args, &["x", "base"])?;
    if raw_matched[0].is_none() {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    if raw_matched[1].is_some() {
        let matched = eval_matched_args(heap, interner, args, caller_env, &["x", "base"])?;
        let x_val = matched[0].ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))?;
        let b_val = matched[1].ok_or(EvalError::TypeError(
            "argument \"base\" is missing, with no default",
        ))?;
        let operands = vec![x_val, b_val];
        // GNU's do_log arrangement exactly — classed operands dispatch
        // the Math group before the default math2 computation answers,
        // exactly as the general path arranges.
        if let Some(value) =
            dispatch::group_method(heap, interner, "Math", id, args, caller_env, &operands)?
        {
            return Ok(value);
        }
        if matches!(heap.object(operands[0]), Some(RObject::Complex(_)))
            || matches!(heap.object(operands[1]), Some(RObject::Complex(_)))
        {
            let to_complex =
                |heap: &Heap, val: ValueId| -> Result<Vec<r_core::object::RComplex>, EvalError> {
                    match heap.object(val) {
                        Some(RObject::Complex(v)) => Ok(v.clone()),
                        Some(RObject::Real(_))
                        | Some(RObject::Integer(_))
                        | Some(RObject::Logical(_)) => {
                            let reals = reals_of_value(heap, val)?;
                            Ok(reals
                                .into_iter()
                                .map(|r| {
                                    if r.is_nan() {
                                        r_core::object::RComplex { r, i: r }
                                    } else {
                                        r_core::object::RComplex { r, i: 0.0 }
                                    }
                                })
                                .collect())
                        }
                        _ => Err(EvalError::TypeError(
                            "non-numeric argument to mathematical function",
                        )),
                    }
                };
            let xs = to_complex(heap, operands[0]).map_err(RSignal::from)?;
            let bs = to_complex(heap, operands[1]).map_err(RSignal::from)?;
            if xs.is_empty() || bs.is_empty() {
                let result = heap.alloc(RObject::Complex(Vec::new()));
                return Ok(if xs.is_empty() {
                    shallow_duplicate_attrib(heap, result, operands[0])
                } else {
                    result
                });
            }
            let clog = |z: r_core::object::RComplex| -> r_core::object::RComplex {
                if z.r.is_nan() || z.i.is_nan() {
                    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
                    r_core::object::RComplex { r: na, i: na }
                } else {
                    r_core::object::RComplex {
                        r: complex_ops::log_abs(z),
                        i: z.i.atan2(z.r),
                    }
                }
            };
            let out_len = xs.len().max(bs.len());
            let out: Vec<r_core::object::RComplex> = (0..out_len)
                .map(|i| complex_ops::divide(clog(xs[i % xs.len()]), clog(bs[i % bs.len()])))
                .collect();
            let result = heap.alloc(RObject::Complex(out));
            return Ok(math2_attrib(
                heap,
                result,
                operands[0],
                operands[1],
                out_len,
                xs.len(),
                bs.len(),
            ));
        }
        let xs = match reals_of_value(heap, operands[0]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RSignal::error(EvalError::TypeError(
                    "non-numeric argument to mathematical function",
                )));
            }
        };
        let bs = match reals_of_value(heap, operands[1]) {
            Ok(v) => v,
            Err(_) => {
                return Err(RSignal::error(EvalError::TypeError(
                    "non-numeric argument to mathematical function",
                )));
            }
        };
        // GNU's SETUP_Math2 empty-input rules exactly — either operand empty
        // answering the empty real vector, the first operand's attribute
        // chain riding only when the first operand itself is empty.
        if xs.is_empty() || bs.is_empty() {
            let result = heap.alloc(RObject::Real(Vec::new()));
            return Ok(if xs.is_empty() {
                shallow_duplicate_attrib(heap, result, operands[0])
            } else {
                result
            });
        }
        let out_len = xs.len().max(bs.len());
        let out: Vec<f64> = (0..out_len)
            .map(|i| xs[i % xs.len()].ln() / bs[i % bs.len()].ln())
            .collect();
        let result = heap.alloc(RObject::Real(out));
        // GNU's FINISH_Math2 arrangement exactly — the recycled output
        // length selecting the attribute chain it matches, ties favoring
        // the first operand.
        return Ok(math2_attrib(
            heap,
            result,
            operands[0],
            operands[1],
            out_len,
            xs.len(),
            bs.len(),
        ));
    }
    math_unary(heap, interner, id, args, caller_env)
}
