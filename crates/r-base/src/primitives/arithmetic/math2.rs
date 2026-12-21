use super::super::*;
use super::attributes::{PairlistVisited, math2_attrib, shallow_duplicate_attrib};
use super::complex::as_complex_vec;
use super::math_unary::signal_nans_produced;

/// atan2/beta/lbeta/choose/lchoose — GNU's two-argument elementwise
/// math exactly: both operands recycle in lockstep, NA propagates,
/// and the nmath kernels carry GNU's domain semantics.
pub fn math2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut operands: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    let mut visited = PairlistVisited::new();
    while cursor != ValueId::NIL && visited.visit(cursor) {
        let (car, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let value = materialize_operand(heap, value)?;
        operands.push(roots.protect(value));
        cursor = next;
    }
    if operands.len() != 2 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "{} argument(s) supplied but 2 needed",
            operands.len()
        ))));
    }
    // GNU's z_atan2 exactly: complex operands evaluate catan(y/x) with
    // the quadrant correction — zero denominators answer the signed
    // half-plane exactly as the C99 composition arranges.
    if op == ATAN2 {
        let cx = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
        let cy = matches!(heap.object(operands[1]), Some(RObject::Complex(_)));
        if cx || cy {
            use r_core::object::RComplex;
            let xs = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
            let ys = as_complex_vec(heap, interner, operands[1]).map_err(RSignal::from)?;
            if xs.is_empty() || ys.is_empty() {
                return Ok(heap.alloc(RObject::Complex(Vec::new())));
            }
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            let cdiv = |x: RComplex, y: RComplex| {
                let d = y.r * y.r + y.i * y.i;
                RComplex {
                    r: (x.r * y.r + x.i * y.i) / d,
                    i: (x.i * y.r - x.r * y.i) / d,
                }
            };
            // C99's branch-exact catan exactly as the Hull decomposition
            // arranges — the real part answers through the signed
            // four-quadrant atan2 so the imaginary-axis singularities
            // resolve to the signed quarter-plane exactly as the platform
            // libm arranges, and the imaginary part carries the logarithm
            // ratio without the composition's catastrophic cancellation.
            let catan = |z: RComplex| -> RComplex {
                let x2 = z.r * z.r;
                let y2 = z.i * z.i;
                let num = x2 + (z.i + 1.0) * (z.i + 1.0);
                let den = x2 + (z.i - 1.0) * (z.i - 1.0);
                // The exact imaginary-axis singularities resolve the
                // real part to the signed quarter plane exactly as the
                // platform libm's branch discipline arranges — the
                // naive four-quadrant form would answer zero there.
                let real = if num == 0.0 || den == 0.0 {
                    (std::f64::consts::FRAC_PI_4).copysign(z.r)
                } else {
                    0.5 * (2.0 * z.r).atan2(1.0 - x2 - y2)
                };
                let imag = 0.25 * (num / den).ln();
                RComplex { r: real, i: imag }
            };
            let n = xs.len().max(ys.len());
            let mut naflag = false;
            let out: Vec<RComplex> = (0..n)
                .map(|i| {
                    let yv = xs[i % xs.len()];
                    let xv = ys[i % ys.len()];
                    // GNU's complex_math2 missingness exactly: only when
                    // every part of both operands carries the NA bits does
                    // the element answer NA directly — anything less flows
                    // through the computation exactly as GNU arranges.
                    if [yv.r, yv.i, xv.r, xv.i]
                        .into_iter()
                        .all(r_core::object::is_na_real)
                    {
                        return RComplex { r: na, i: na };
                    }
                    let input_nan =
                        yv.r.is_nan() || yv.i.is_nan() || xv.r.is_nan() || xv.i.is_nan();
                    let result = if xv.r == 0.0 && xv.i == 0.0 {
                        if yv.r == 0.0 && yv.i == 0.0 {
                            RComplex { r: na, i: na }
                        } else {
                            let y = yv.r;
                            let dr = if y.is_nan() {
                                y
                            } else if y >= 0.0 {
                                std::f64::consts::FRAC_PI_2
                            } else {
                                -std::f64::consts::FRAC_PI_2
                            };
                            RComplex { r: dr, i: 0.0 }
                        }
                    } else {
                        let mut dr = catan(cdiv(yv, xv));
                        if xv.r < 0.0 {
                            dr.r += std::f64::consts::PI;
                        }
                        if dr.r > std::f64::consts::PI {
                            dr.r -= 2.0 * std::f64::consts::PI;
                        }
                        dr
                    };
                    // GNU's naflag exactly: a NaN part surfacing from
                    // NaN-free inputs raises the produced-NaNs warning.
                    if (result.r.is_nan() || result.i.is_nan()) && !input_nan {
                        naflag = true;
                    }
                    result
                })
                .collect();
            if naflag && !heap.conditions.warn_suppressed {
                r_math::error::warn_message_to(
                    "NaNs produced in function \"atan2\"",
                    &mut heap.math.warnings,
                );
            }
            // GNU's complex_math2 attribute arrangement exactly — the
            // recycled output length selecting the operand chain it
            // matches, ties favoring the first operand.
            let result = heap.alloc(RObject::Complex(out));
            return Ok(math2_attrib(
                heap,
                result,
                operands[0],
                operands[1],
                n,
                xs.len(),
                ys.len(),
            ));
        }
    }
    real_math2(
        heap,
        interner,
        op,
        args,
        caller_env,
        [operands[0], operands[1]],
    )
}

/// Recycle two evaluated real operands with GNU's NA precedence, warning
/// policy and attribute selection. Dispatch and argument order are caller-specific.
pub(super) fn real_math2(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    operands: [ValueId; 2],
) -> EvalResult {
    // GNU's isNumeric gate exactly — logical, integer, and real operands
    // reach the elementwise kernel, factor-classed integers excluded
    // exactly as the inherits check arranges; every other type raises
    // the mathematical-function error verbatim.
    let numericish = |v: ValueId| {
        matches!(
            heap.object(v),
            Some(RObject::Logical(_)) | Some(RObject::Real(_))
        ) || (matches!(heap.object(v), Some(RObject::Integer(_))) && !is_factor(heap, interner, v))
    };
    if !numericish(operands[0]) || !numericish(operands[1]) {
        return Err(EvalError::Condition(
            "non-numeric argument to mathematical function".to_string(),
        )
        .into());
    }
    let xs = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    let ys = reals_of_value(heap, operands[1]).map_err(RSignal::from)?;
    // GNU's SETUP_Math2 empty-input rules exactly — either operand empty
    // answering the empty real vector, the first operand's attribute
    // chain riding only when the first operand itself is empty.
    if xs.is_empty() || ys.is_empty() {
        let result = heap.alloc(RObject::Real(Vec::new()));
        return Ok(if xs.is_empty() {
            shallow_duplicate_attrib(heap, result, operands[0])
        } else {
            result
        });
    }
    let na_bits = r_core::object::NA_REAL_BITS;
    let n = xs.len().max(ys.len());
    let mut produced_nan = false;
    let out: Vec<f64> = (0..n)
        .map(|i| {
            let x = xs[i % xs.len()];
            let y = ys[i % ys.len()];
            // GNU's if_NA_Math2_set exactly — the NA payload wins outright,
            // any other NaN input answering R_NaN before the kernel runs.
            if r_core::object::is_na_real(x) || r_core::object::is_na_real(y) {
                f64::from_bits(na_bits)
            } else if x.is_nan() || y.is_nan() {
                f64::NAN
            } else {
                let value = match op {
                    LOG if y == 2.0 => x.log2(),
                    LOG if y == 10.0 => x.log10(),
                    LOG => x.ln() / y.ln(),
                    ATAN2 => x.atan2(y),
                    BETA => r_math::special::beta_util::beta_with_warnings(
                        x,
                        y,
                        &mut heap.math.warnings,
                    ),
                    LBETA => {
                        r_math::special::lbeta::lbeta_with_warnings(x, y, &mut heap.math.warnings)
                    }
                    CHOOSE => {
                        r_math::special::choose::choose_with_warnings(x, y, &mut heap.math.warnings)
                    }
                    LCHOOSE => r_math::special::choose::lchoose_with_warnings(
                        x,
                        y,
                        &mut heap.math.warnings,
                    ),
                    PSIGAMMA => r_math::special::polygamma::psigamma(x, y),
                    _ => f64::NAN,
                };
                if value.is_nan() {
                    produced_nan = true;
                }
                value
            }
        })
        .collect();
    // GNU's FINISH_Math2 arrangement exactly — NaN results produced by the
    // kernel warn once, then the recycled output length selects the operand
    // chain it matches, ties favoring the first.
    if produced_nan && op == LOG {
        signal_warning(heap, interner, "NaNs produced", caller_env)?;
    } else if produced_nan {
        let fname = match op {
            ATAN2 => "atan2",
            BETA => "beta",
            LBETA => "lbeta",
            CHOOSE => "choose",
            LCHOOSE => "lchoose",
            PSIGAMMA => "psigamma",
            _ => "math2",
        };
        signal_nans_produced(heap, interner, fname, args, caller_env)?;
    }
    let result = heap.alloc(RObject::Real(out));
    Ok(math2_attrib(
        heap,
        result,
        operands[0],
        operands[1],
        n,
        xs.len(),
        ys.len(),
    ))
}
