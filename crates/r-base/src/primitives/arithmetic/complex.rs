use super::super::*;
use super::attributes::{PairlistVisited, propagate_arithmetic_attributes};
use super::complex_ops;
use super::numeric::fold_recycled;
use super::parse_gnu_double;

/// C99/GNU complex inverse-trigonometric kernels used by complex.c. The
/// elementary forms follow Abramowitz & Stegun through hypot-stabilized
/// magnitudes; the z_ wrappers replace the library result exactly on GNU's
/// branch cuts rather than trusting host-signed-zero behavior.
fn complex_casin(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let x = z.r;
    let y = z.i;
    let t1 = 0.5 * (x + 1.0).hypot(y);
    let t2 = 0.5 * (x - 1.0).hypot(y);
    let alpha = t1 + t2;
    let mut ri = (alpha + (alpha * alpha - 1.0).sqrt()).ln();
    if y < 0.0 || (y == 0.0 && x > 1.0) {
        ri = -ri;
    }
    r_core::object::RComplex {
        r: (t1 - t2).asin(),
        i: ri,
    }
}

pub(super) fn complex_zasin(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.i == 0.0 && z.r.abs() > 1.0 {
        let x = z.r;
        let t1 = 0.5 * (x + 1.0).abs();
        let t2 = 0.5 * (x - 1.0).abs();
        let alpha = t1 + t2;
        let mut ri = (alpha + (alpha * alpha - 1.0).sqrt()).ln();
        if x > 1.0 {
            ri = -ri;
        }
        return r_core::object::RComplex {
            r: (t1 - t2).asin(),
            i: ri,
        };
    }
    complex_casin(z)
}

pub(super) fn complex_zacos(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.i == 0.0 && z.r.abs() > 1.0 {
        let s = complex_zasin(z);
        return r_core::object::RComplex {
            r: std::f64::consts::FRAC_PI_2 - s.r,
            i: -s.i,
        };
    }
    let s = complex_casin(z);
    r_core::object::RComplex {
        r: std::f64::consts::FRAC_PI_2 - s.r,
        i: -s.i,
    }
}

fn complex_catan(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let x = z.r;
    let y = z.i;
    r_core::object::RComplex {
        r: 0.5 * (2.0 * x).atan2(1.0 - x * x - y * y),
        i: 0.25 * ((x * x + (y + 1.0) * (y + 1.0)) / (x * x + (y - 1.0) * (y - 1.0))).ln(),
    }
}

pub(super) fn complex_zatan(z: r_core::object::RComplex) -> r_core::object::RComplex {
    if z.r == 0.0 && z.i.abs() > 1.0 {
        let y = z.i;
        return r_core::object::RComplex {
            r: if y > 0.0 {
                std::f64::consts::FRAC_PI_2
            } else {
                -std::f64::consts::FRAC_PI_2
            },
            i: 0.25 * (((y + 1.0) * (y + 1.0)) / ((y - 1.0) * (y - 1.0))).ln(),
        };
    }
    complex_catan(z)
}

// Compute the larger component without cancellation, then use
// 2*Re(w)*Im(w) = Im(z). Scaling avoids squaring extreme inputs.
pub(super) fn complex_sqrt(z: r_core::object::RComplex) -> r_core::object::RComplex {
    use r_core::object::RComplex;
    let (x, y) = (z.r, z.i);
    if y.is_infinite() {
        return RComplex {
            r: f64::INFINITY,
            i: y,
        };
    }
    if x.is_infinite() {
        let small = if y.is_nan() { f64::NAN } else { 0.0 };
        return if x > 0.0 {
            RComplex {
                r: x,
                i: small.copysign(y),
            }
        } else {
            RComplex {
                r: small,
                i: f64::INFINITY.copysign(y),
            }
        };
    }
    if y == 0.0 && !x.is_nan() {
        return if x < 0.0 {
            RComplex {
                r: 0.0,
                i: (-x).sqrt().copysign(y),
            }
        } else {
            RComplex {
                r: x.abs().sqrt(),
                i: y,
            }
        };
    }
    let scale = x.abs().max(y.abs());
    let (a, b, factor) = if scale > f64::MAX / 4.0 {
        (x * 0.25, y * 0.25, 2.0)
    } else if scale < f64::MIN_POSITIVE * 2.0 {
        (
            x * 2.0_f64.powi(54),
            y * 2.0_f64.powi(54),
            2.0_f64.powi(-27),
        )
    } else {
        (x, y, 1.0)
    };
    let large = factor * ((a.hypot(b) + a.abs()) * 0.5).sqrt();
    let small = y / (2.0 * large);
    if x < 0.0 {
        RComplex {
            r: small.abs(),
            i: large.copysign(y),
        }
    } else {
        RComplex { r: large, i: small }
    }
}

pub(super) fn complex_zacosh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let w = complex_zacos(z);
    r_core::object::RComplex { r: -w.i, i: w.r }
}

pub(super) fn complex_zasinh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let rotated = r_core::object::RComplex { r: -z.i, i: z.r };
    let w = complex_zasin(rotated);
    r_core::object::RComplex { r: w.i, i: -w.r }
}

pub(super) fn complex_zatanh(z: r_core::object::RComplex) -> r_core::object::RComplex {
    let rotated = r_core::object::RComplex { r: -z.i, i: z.r };
    let w = complex_zatan(rotated);
    r_core::object::RComplex { r: w.i, i: -w.r }
}

/// Numeric inputs gain an imaginary zero, including missing real values.
pub fn as_complex_vec(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::object::RComplex>, EvalError> {
    as_complex_vec_checked(heap, interner, value, &mut false)
}

pub(in crate::primitives) fn as_complex_vec_checked(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    invalid: &mut bool,
) -> Result<Vec<r_core::object::RComplex>, EvalError> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};
    match heap.object(value) {
        Some(RObject::Complex(vals)) => Ok(vals.clone()),
        Some(RObject::Real(vals)) => Ok(vals.iter().map(|&r| RComplex { r, i: 0.0 }).collect()),
        Some(RObject::Integer(vals) | RObject::Logical(vals)) => Ok(vals
            .iter()
            .map(|&n| RComplex {
                r: if n == NA_INTEGER {
                    f64::from_bits(NA_REAL_BITS)
                } else {
                    f64::from(n)
                },
                i: 0.0,
            })
            .collect()),
        Some(RObject::Raw(vals)) => Ok(vals
            .iter()
            .map(|&v| RComplex {
                r: v as f64,
                i: 0.0,
            })
            .collect()),
        Some(RObject::String(vals)) => Ok(vals
            .iter()
            .map(|&v| coercion::complex_from_text(interner.string_text(v), invalid))
            .collect()),
        Some(RObject::Nil) => Ok(Vec::new()),
        Some(RObject::List(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let sub = as_complex_vec_checked(heap, interner, *item, invalid)?;
                if sub.len() != 1 {
                    return Err(EvalError::Condition(
                        "'list' object cannot be coerced to type 'complex'".to_string(),
                    ));
                }
                out.push(sub[0]);
            }
            Ok(out)
        }
        None if value == ValueId::NIL => Ok(Vec::new()),
        _ => Err(EvalError::TypeError(
            "non-numeric argument to binary operator",
        )),
    }
}

/// Is this complex element NA — either part carrying GNU's NA payload.
pub fn complex_na(z: r_core::object::RComplex) -> bool {
    r_core::object::is_na_real(z.r) || r_core::object::is_na_real(z.i)
}

/// Binary arithmetic preserves partially missing components and recycles
/// only when both operands have at least one element.
pub fn complex_arithmetic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    a_id: ValueId,
    b_id: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let a = as_complex_vec(heap, interner, a_id)?;
    let b = as_complex_vec(heap, interner, b_id)?;
    let folded = match op {
        ADD => fold_recycled(&a, &b, |x, y| RComplex {
            r: x.r + y.r,
            i: x.i + y.i,
        }),
        SUB => fold_recycled(&a, &b, |x, y| RComplex {
            r: x.r - y.r,
            i: x.i - y.i,
        }),
        MUL => fold_recycled(&a, &b, complex_ops::multiply),
        DIV => fold_recycled(&a, &b, complex_ops::divide),
        POW => fold_recycled(&a, &b, complex_ops::power),
        _ if a.is_empty() || b.is_empty() => Vec::new(),
        _ => return Err(EvalError::TypeError("unimplemented complex operation").into()),
    };
    let result = heap.alloc(RObject::Complex(folded));
    Ok(propagate_arithmetic_attributes(
        heap, interner, a_id, b_id, result,
    ))
}

/// `complex(length.out, real, imaginary)` — zeros by default exactly as
/// GNU's constructor, real/imaginary parts recycling through the length.
pub(in crate::primitives) fn complex_ctor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let mut length_out = 0usize;
    let mut real_vals: Vec<f64> = Vec::new();
    let mut imag_vals: Vec<f64> = Vec::new();
    let mut modulus_vals: Vec<f64> = Vec::new();
    let mut argument_vals: Vec<f64> = Vec::new();
    let mut saw_real = false;
    let mut saw_imag = false;
    let mut saw_modulus = false;
    let mut saw_argument = false;
    let mut collected: Vec<(Option<String>, Vec<f64>)> = Vec::new();
    let mut coercion_failure = false;
    let mut cursor = args;
    let mut visited = PairlistVisited::new();
    while cursor != ValueId::NIL && visited.visit(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        // Character input coerces through as.double exactly as GNU's
        // closure — decimal text parsing to its value, unparseable text
        // missing.
        let reals = match heap.object(value) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| {
                    let text = interner.string_text(*v);
                    if text == "\0NA" {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        match parse_gnu_double(text) {
                            Some(parsed) => parsed,
                            // GNU's coercion rules exactly — unparseable
                            // text missing exactly as the arrangement, the
                            // warning firing once per call downstream.
                            None => {
                                coercion_failure = true;
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            }
                        }
                    }
                })
                .collect(),
            _ => numeric_vector(heap, value),
        };
        // GNU's partial matching exactly: tags resolve as unique prefixes
        // of the formals — re/im/mod/arg all expand positionally.
        let resolved = match tag_name.as_deref() {
            Some(tag) => {
                let formals = ["length.out", "real", "imaginary", "modulus", "argument"];
                let exact = formals.iter().position(|f| *f == tag);
                let matches: Vec<&str> = formals
                    .iter()
                    .copied()
                    .filter(|f| f.starts_with(tag))
                    .collect();
                match exact {
                    Some(pos) => Some(formals[pos]),
                    None if matches.len() == 1 => Some(matches[0]),
                    _ => None,
                }
            }
            None => None,
        };
        let _ = resolved;
        collected.push((tag_name.clone(), reals));
        cursor = next;
    }
    // GNU's coercion warning rules exactly — the warning firing during
    // coercion exactly as the arrangement arranges, surviving downstream
    // error returns through the deferred buffer exactly as GNU arranges.
    if coercion_failure {
        let attribution = Some(
            internal_transparent_call_text(heap, interner)
                .unwrap_or_else(|| reconstruct_call_text(heap, interner, "complex", args)),
        );
        heap.defer_warning(("NAs introduced by coercion".to_string(), attribution));
    }
    // GNU's argument matching exactly: exact-then-partial tagged
    // resolution consumes its formals first, untagged arguments then
    // filling the remaining formals in declaration order — complex(1, 1,
    // length.out = 2) reading the positionals as real and imaginary.
    let formals = ["length.out", "real", "imaginary", "modulus", "argument"];
    let mut consumed = [false; 5];
    let mut untagged: Vec<Vec<f64>> = Vec::new();
    let mut length_raw: Vec<f64> = Vec::new();
    let mut saw_length = false;
    let mut unused: Vec<String> = Vec::new();
    for (tag_name, reals) in &collected {
        if let Some(tag) = tag_name {
            let exact = formals.iter().position(|f| *f == tag);
            let matches: Vec<&str> = formals
                .iter()
                .copied()
                .filter(|f| f.starts_with(tag.as_str()))
                .collect();
            let resolved_pos = match exact {
                Some(pos) => Some(pos),
                None if matches.len() == 1 => formals.iter().position(|f| *f == matches[0]),
                _ => None,
            };
            if let Some(pos) = resolved_pos {
                consumed[pos] = true;
                match pos {
                    0 => {
                        length_out = reals.first().copied().unwrap_or(0.0) as usize;
                        length_raw = reals.clone();
                        saw_length = true;
                    }
                    1 => {
                        real_vals = reals.clone();
                        saw_real = true;
                    }
                    2 => {
                        imag_vals = reals.clone();
                        saw_imag = true;
                    }
                    3 => {
                        modulus_vals = reals.clone();
                        saw_modulus = true;
                    }
                    _ => {
                        argument_vals = reals.clone();
                        saw_argument = true;
                    }
                }
            } else {
                // GNU's closure matching exactly: a tag matching no
                // formal is an unused argument error carrying its
                // spelling and value.
                let val_text = reals
                    .first()
                    .map(|v| {
                        if v.fract() == 0.0 && v.is_finite() {
                            format!("{}", *v as i64)
                        } else {
                            format!("{}", v)
                        }
                    })
                    .unwrap_or_default();
                unused.push(format!("{} = {}", tag, val_text));
            }
        } else {
            untagged.push(reals.clone());
        }
    }
    for reals in untagged {
        let slot = consumed.iter().position(|c| !c);
        let Some(pos) = slot else {
            // Positional arguments beyond the formals are unused exactly
            // as GNU's closure matching arranges.
            let val_text = reals
                .first()
                .map(|v| {
                    if v.fract() == 0.0 && v.is_finite() {
                        format!("{}", *v as i64)
                    } else {
                        format!("{}", v)
                    }
                })
                .unwrap_or_default();
            unused.push(val_text);
            continue;
        };
        consumed[pos] = true;
        match pos {
            0 => {
                length_out = reals.first().copied().unwrap_or(0.0) as usize;
                length_raw = reals.clone();
                saw_length = true;
            }
            1 => {
                real_vals = reals;
                saw_real = true;
            }
            2 => {
                imag_vals = reals;
                saw_imag = true;
            }
            3 => {
                modulus_vals = reals;
                saw_modulus = true;
            }
            _ => {
                argument_vals = reals;
                saw_argument = true;
            }
        }
    }
    // GNU's validation exactly: unused arguments error before any
    // construction, the length validation splitting its message across
    // the Cartesian do_complex path and the polar closure path.
    if let Some(first) = unused.first() {
        return Err(EvalError::Condition(format!("unused argument ({first})")).into());
    }
    let length_invalid = saw_length
        && (length_raw.is_empty()
            || length_raw
                .first()
                .map(|v| v.is_nan() || *v < 0.0)
                .unwrap_or(false));
    if length_invalid && !saw_modulus && !saw_argument {
        return Err(EvalError::Condition("invalid length".to_string()).into());
    }
    if length_invalid && (saw_modulus || saw_argument) {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let _ = length_raw;
    let _ = saw_length;
    // GNU's constructor discipline exactly: polar construction whenever
    // modulus or argument appear, the Cartesian form otherwise.
    if saw_modulus || saw_argument {
        let n = length_out.max(argument_vals.len()).max(modulus_vals.len());
        heap.check_allocation(n, 16)?;
        let out: Vec<RComplex> = (0..n)
            .map(|i| {
                let m = if modulus_vals.is_empty() {
                    if saw_modulus {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        1.0
                    }
                } else {
                    modulus_vals[i % modulus_vals.len()]
                };
                let a = if argument_vals.is_empty() {
                    if saw_argument {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        0.0
                    }
                } else {
                    argument_vals[i % argument_vals.len()]
                };
                // modulus * exp(1i * argument) exactly as GNU's closure —
                // the unit exponential carries cosine and sine directly.
                // An NA operand propagates as the complex NA rather than
                // washing out to NaN through the arithmetic.
                if m.to_bits() == r_core::object::NA_REAL_BITS
                    || a.to_bits() == r_core::object::NA_REAL_BITS
                {
                    RComplex {
                        r: f64::from_bits(r_core::object::NA_REAL_BITS),
                        i: 0.0,
                    }
                } else {
                    RComplex {
                        r: m * a.cos(),
                        i: m * a.sin(),
                    }
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    let _ = (saw_real, saw_imag);
    length_out = length_out.max(real_vals.len()).max(imag_vals.len());
    heap.check_allocation(length_out, 16)?;
    let out: Vec<RComplex> = (0..length_out)
        .map(|i| RComplex {
            r: if real_vals.is_empty() {
                0.0
            } else {
                real_vals[i % real_vals.len()]
            },
            i: if imag_vals.is_empty() {
                0.0
            } else {
                imag_vals[i % imag_vals.len()]
            },
        })
        .collect();
    Ok(heap.alloc(RObject::Complex(out)))
}

pub(in crate::primitives) fn re_c_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["z"])?;
    let operand = matched[0].ok_or(EvalError::TypeError(
        "argument \"z\" is missing, with no default",
    ))?;
    let operands = vec![operand];
    if let Some(value) =
        dispatch::group_method(heap, interner, "Complex", id, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    // A missing noncomplex value has a zero imaginary component. General
    // complex coercion would turn it into a pair of missing values.
    let real_input = matches!(
        heap.object(operand),
        Some(RObject::Logical(_) | RObject::Integer(_) | RObject::Real(_))
    );
    let converted;
    let vals = if let Some(RObject::Complex(z)) = heap.object(operand) {
        z.as_slice()
    } else {
        converted = as_complex_vec(heap, interner, operand).map_err(RSignal::from)?;
        converted.as_slice()
    };
    let out: Vec<f64> = vals
        .iter()
        .map(|z| match id {
            RE_C => z.r,
            IM_C if real_input => 0.0,
            IM_C => z.i,
            // Stay far from underflow and overflow for both squares.
            // Preserve hypot's scaling and exceptional-value rules outside
            // that range. Strict Wasm has sqrt but no hardware hypot.
            MOD_C
                if cfg!(target_arch = "wasm32")
                    && (1e-150..=1e150).contains(&z.r.abs())
                    && (1e-150..=1e150).contains(&z.i.abs()) =>
            {
                (z.r * z.r + z.i * z.i).sqrt()
            }
            MOD_C => z.r.hypot(z.i),
            _ => z.i.atan2(z.r),
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    // GNU's attribute discipline exactly: the complex extractors
    // carry the input's attribute chain — dim and dimnames of
    // matrix inputs surviving extraction.
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    Ok(result)
}

pub(in crate::primitives) fn conj_c_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["z"])?;
    let operand = matched[0].ok_or(EvalError::TypeError(
        "argument \"z\" is missing, with no default",
    ))?;
    let operands = vec![operand];
    if let Some(value) = dispatch::group_method(
        heap, interner, "Complex", CONJ_C, args, caller_env, &operands,
    )? {
        return Ok(value);
    }
    let vals = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
    let out: Vec<r_core::object::RComplex> = vals
        .iter()
        .map(|z| r_core::object::RComplex { r: z.r, i: -z.i })
        .collect();
    let result = heap.alloc(RObject::Complex(out));
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    Ok(result)
}
