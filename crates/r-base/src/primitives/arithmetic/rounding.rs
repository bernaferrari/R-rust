use super::super::*;
use super::attributes::{math2_attrib, shallow_duplicate_attrib};
use super::math_unary::fround_gnu;
use r_math::special::mlutils::R_pow_di as pow_di;

/// Round at an integer decimal position using the same path as R's round().
pub fn round_half_even(v: f64, digits: i32) -> f64 {
    fround_gnu(v, f64::from(digits))
}

/// GNU's fprec exactly as nmath/fprec.c: digits rounding half-away to an
/// integer capped at 22 and floored at 1, infinite digits answering the
/// input unchanged or collapsing to one digit, NaN in either operand
/// propagating through the IEEE addition. The scaling splits at the
/// denormal boundary exactly as the max10e discipline arranges.
fn fprec(x: f64, digits: f64) -> f64 {
    const MAX_DIGITS: i32 = 22;
    const MAX10E: i32 = 308;
    if x.is_nan() || digits.is_nan() {
        // GNU relies on the hardware propagating the NaN payload through
        // the addition — x + digits of an NA operand answering NA. Rust's
        // arithmetic canonicalizes, so the payload propagates explicitly:
        // an NA in either operand answers NA, plain NaN otherwise.
        let na_bits = r_core::object::NA_REAL_BITS;
        if r_core::object::is_na_real(x) || r_core::object::is_na_real(digits) {
            return f64::from_bits(na_bits);
        }
        return x + digits;
    }
    if !x.is_finite() {
        return x;
    }
    let mut digits = digits;
    if !digits.is_finite() {
        if digits > 0.0 {
            return x;
        } else {
            digits = 1.0;
        }
    }
    if x == 0.0 {
        return x;
    }
    // C round() rounds half away from zero — digits 2.5 answering three
    // significant digits exactly as GNU.
    let mut dig = digits.round() as i32;
    if dig > MAX_DIGITS {
        return x;
    } else if dig < 1 {
        dig = 1;
    }
    let sgn = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let l10 = x.log10();
    let mut e10 = dig - 1 - l10.floor() as i32;
    if l10.abs() < (MAX10E - 2) as f64 {
        let mut p10 = 1.0;
        if e10 > MAX10E {
            p10 = pow_di(10.0, e10 - MAX10E);
            e10 = MAX10E;
        }
        if e10 > 0 {
            let pow10 = pow_di(10.0, e10);
            sgn * (((x * pow10) * p10).round_ties_even() / pow10) / p10
        } else {
            let pow10 = pow_di(10.0, -e10);
            sgn * ((x / pow10).round_ties_even() * pow10)
        }
    } else {
        // The large/small-magnitude path: scaled rounding through floor
        // with the half offset exactly as the full-precision discipline.
        let do_round = f64::MAX.log10() - l10 >= pow_di(10.0, -dig);
        let e2 = dig + if e10 > 0 { 1 } else { -1 } * MAX_DIGITS;
        let p10 = pow_di(10.0, e2);
        let p10_big = pow_di(10.0, e10 - e2);
        let mut xr = x * p10;
        xr *= p10_big;
        if do_round {
            xr += 0.5;
        }
        let xr = xr.floor() / p10;
        sgn * xr / p10_big
    }
}

/// Signif through the exact fprec port — the digits argument carrying
/// its f64 value so NA/NaN/Inf distinctions survive.
fn signif_digits(v: f64, digits: f64) -> f64 {
    fprec(v, digits)
}

pub(in crate::primitives) fn round_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's rounding family: round is half-to-even at digit
    // position, signif counts significant digits — digits
    // defaulting 0 and 6 respectively exactly as GNU.
    //
    // GNU do_Math2's dispatch ordering exactly as arithmetic.c arranges:
    // the rounding family are Math group members whose method dispatch
    // precedes the strict two-formal matching, because methods are allowed
    // to carry extra formals the primitive signature does not — round.POSIXt's
    // units — so round first matches the lenient (x, ...) signature, which
    // absorbs every extra actual instead of erroring, and only the
    // non-dispatched fallback re-matches (x, digits) strictly. signif strict-
    // matches before dispatch exactly as do_Math2's is_signif branch arranges.
    //
    // evalListKeepMissing exactly: every argument evaluates exactly once in
    // supplied order before anything else runs — the oracle fires a side-
    // effecting extra argument even when the method application errors
    // afterwards — and every downstream step carries the resulting VALUES
    // exactly as GNU's value semantics arrange, so nothing can re-evaluate
    // whether or not a method answers.
    let mut supplied: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let val = if car == ValueId::MISSING {
            ValueId::MISSING
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let forced = force_if_promise(heap, interner, evaluated)?;
            materialize_operand(heap, forced)?
        };
        supplied.push((val, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if supplied.is_empty() {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    let tags: Vec<Option<String>> = supplied
        .iter()
        .map(|(_, tag)| match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        })
        .collect();
    let values: Vec<ValueId> = supplied.iter().map(|(value, _)| *value).collect();
    let default_digits = if id == ROUND { 0.0 } else { 6.0 };
    let slots: Vec<Option<ValueId>> = if id == ROUND {
        // match_round_gen_args exactly: the exact-x actual leads the list
        // — a second exact-x actual raising the multiple-match error before
        // dispatch exactly as the (x, ...) pre-match arranges — otherwise the
        // first untagged actual leads, the remainder following in supplied
        // order. The leading cell carries no tag exactly as the matchArgs
        // rules arrange.
        let exact_x: Vec<usize> = (0..supplied.len())
            .filter(|&i| tags[i].as_deref() == Some("x"))
            .collect();
        if exact_x.len() > 1 {
            return Err(EvalError::TypeError(
                "formal argument \"x\" matched by multiple actual arguments",
            )
            .into());
        }
        let x_index: Option<usize> = exact_x
            .first()
            .copied()
            .or_else(|| (0..supplied.len()).find(|&i| tags[i].is_none()));
        let order: Vec<usize> = match x_index {
            Some(xi) if xi != 0 => {
                let mut arranged = vec![xi];
                arranged.extend((0..supplied.len()).filter(|&i| i != xi));
                arranged
            }
            _ => (0..supplied.len()).collect(),
        };
        if let Some(xi) = x_index
            && values[xi] != ValueId::MISSING
        {
            let mut spine = ValueId::NIL;
            for &i in order.iter().rev() {
                let tag = if Some(i) == x_index {
                    ValueId::NIL
                } else {
                    supplied[i].1
                };
                spine = heap.alloc(RObject::Pairlist {
                    car: values[i],
                    cdr: spine,
                    tag,
                });
            }
            let ordered_values: Vec<ValueId> = order.iter().map(|&i| values[i]).collect();
            // GNU's DispatchGroup exactly — round.POSIXt/round.Date answering
            // through the rearranged arguments before any strict matching runs,
            // the continuation key staying the primitive's entry name so
            // round.Date's NextMethod re-entry skips the classes already
            // walked exactly as the group dispatch arranges.
            if let Some(value) = dispatch::group_method_keyed(
                heap,
                interner,
                "Math",
                id,
                spine,
                caller_env,
                &ordered_values,
                args,
            )? {
                return Ok(value);
            }
        }
        // The non-dispatched fallback re-matches strictly exactly as
        // do_Math2's !dispatched branch arranges — the unused-argument gate
        // firing only now that every method had the original arguments first.
        // Using match_raw_args preserves ValueId::MISSING slots instead of
        // evaluating MISSING into logical TRUE.
        let mut fallback_spine = ValueId::NIL;
        for &i in order.iter().rev() {
            let tag = if Some(i) == x_index {
                ValueId::NIL
            } else {
                supplied[i].1
            };
            fallback_spine = heap.alloc(RObject::Pairlist {
                car: values[i],
                cdr: fallback_spine,
                tag,
            });
        }
        r_core::prim::match_raw_args(heap, interner, fallback_spine, &["x", "digits"])?
    } else {
        // signif exactly as do_Math2's is_signif branch arranges: the strict
        // (x, digits) matching precedes dispatch, so extra actuals error
        // before the method scan exactly as the oracle arranges.
        let mut strict_spine = ValueId::NIL;
        for (value, tag) in supplied.iter().rev() {
            strict_spine = heap.alloc(RObject::Pairlist {
                car: *value,
                cdr: strict_spine,
                tag: *tag,
            });
        }
        let strict_slots =
            r_core::prim::match_raw_args(heap, interner, strict_spine, &["x", "digits"])?;
        if let Some(x_value) = strict_slots[0].filter(|&v| v != ValueId::MISSING) {
            // The dispatch arguments arrange in formal order exactly as the
            // matchArgs arrangement answers it — x then digits, digits
            // defaulting exactly as do_Math2's SETCADR arranges, both cells
            // untagged exactly as the matched list arranges.
            let digits_value = strict_slots[1]
                .filter(|&v| v != ValueId::MISSING)
                .unwrap_or_else(|| heap.alloc(RObject::Real(vec![default_digits])));
            let mut spine = heap.alloc(RObject::Pairlist {
                car: digits_value,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            spine = heap.alloc(RObject::Pairlist {
                car: x_value,
                cdr: spine,
                tag: ValueId::NIL,
            });
            let operands = [x_value, digits_value];
            if let Some(value) = dispatch::group_method_keyed(
                heap, interner, "Math", id, spine, caller_env, &operands, args,
            )? {
                return Ok(value);
            }
        }
        strict_slots
    };
    let slots: Vec<Option<ValueId>> = slots
        .into_iter()
        .map(|slot| slot.filter(|&v| v != ValueId::MISSING))
        .collect();
    if slots.first().is_none_or(|slot| slot.is_none()) {
        return Err(EvalError::TypeError("argument \"x\" is missing, with no default").into());
    }
    let operands: Vec<ValueId> = slots.into_iter().flatten().collect();
    // GNU's digits rules exactly as do_Math2 arranges: absent, the
    // default answers; present but empty errors immediately; non-numeric
    // raises the mathematical-function message exactly as math2's gate.
    let default_digits = if id == ROUND { 0.0 } else { 6.0 };
    let digits_vec: Vec<f64> = if operands.len() > 1 {
        match reals_of_value(heap, operands[1]) {
            Ok(vals) => {
                if vals.is_empty() {
                    return Err(EvalError::TypeError("invalid second argument of length 0").into());
                }
                vals.clone()
            }
            Err(_) => {
                return Err(
                    EvalError::TypeError("non-numeric argument to mathematical function").into(),
                );
            }
        }
    } else {
        vec![default_digits]
    };
    let x_numeric = matches!(
        heap.object(operands[0]),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::Logical(_))
    );
    let x_complex = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
    if !x_numeric && !x_complex {
        return Err(EvalError::TypeError("non-numeric argument to mathematical function").into());
    }
    // GNU's complex rounding exactly as complex.c: round answers
    // z_rround — ties-even at the digit position per part, digits
    // recycling per element — while signif answers z_prec, both
    // parts scaling by the element's shared maximum magnitude
    // before the significant-digit rounding.
    // The absent-digits case reads as GNU's defaulted scalar — a
    // length-one constant carrying no attributes exactly as do_Math2's
    // SETCADR arranges.
    let sb = operands.get(1).copied().unwrap_or(ValueId::NIL);
    if let Some(RObject::Complex(vals)) = heap.object(operands[0]) {
        let vals = vals.clone();
        // GNU's complex_math2 empty-operand rule exactly — either operand
        // empty answering the bare empty vector, no attribute chain
        // riding exactly as the early return arranges.
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::Complex(Vec::new())));
        }
        // GNU's complex_math2 recycling exactly — both operands recycling
        // in lockstep to the longer extent exactly as MOD_ITERATE2
        // arranges, no multiplicity warning exactly as math2.
        let out_len = vals.len().max(digits_vec.len());
        let out: Vec<r_core::object::RComplex> = (0..out_len)
            .map(|index| {
                let z = vals[index % vals.len()];
                let el_digits = digits_vec[index % digits_vec.len()];
                if z.r.is_nan() || z.i.is_nan() {
                    return r_core::object::RComplex { r: z.r, i: z.i };
                }
                if id == ROUND {
                    let part = |v: f64| {
                        if v.is_nan() || !v.is_finite() {
                            v
                        } else {
                            fround_gnu(v, el_digits)
                        }
                    };
                    r_core::object::RComplex {
                        r: part(z.r),
                        i: part(z.i),
                    }
                } else {
                    // z_prec exactly as complex.c: significance keys on the
                    // larger finite component magnitude, digit counts clamp to
                    // 1..22, and decimal positions beyond 306 pre-scale by
                    // 1e4 so fround's power-of-ten scaling cannot underflow.
                    let m1 = z.r.abs();
                    let m2 = z.i.abs();
                    let mut mag = 0.0;
                    if m1.is_finite() {
                        mag = m1;
                    }
                    if m2.is_finite() && m2 > mag {
                        mag = m2;
                    }
                    if mag == 0.0 {
                        return r_core::object::RComplex { r: z.r, i: z.i };
                    }
                    if !el_digits.is_finite() {
                        if el_digits > 0.0 {
                            return r_core::object::RComplex { r: z.r, i: z.i };
                        }
                        return r_core::object::RComplex { r: 0.0, i: 0.0 };
                    }
                    let mut dig = (el_digits + 0.5).floor() as i32;
                    if dig > 22 {
                        return r_core::object::RComplex { r: z.r, i: z.i };
                    }
                    if dig < 1 {
                        dig = 1;
                    }
                    let mag10 = mag.log10().floor() as i32;
                    dig = dig - mag10 - 1;
                    if dig > 306 {
                        let pow10 = 1.0e4;
                        let digits = (dig - 4) as f64;
                        r_core::object::RComplex {
                            r: fround_gnu(pow10 * z.r, digits) / pow10,
                            i: fround_gnu(pow10 * z.i, digits) / pow10,
                        }
                    } else {
                        let digits = dig as f64;
                        r_core::object::RComplex {
                            r: fround_gnu(z.r, digits),
                            i: fround_gnu(z.i, digits),
                        }
                    }
                }
            })
            .collect();
        let result = heap.alloc(RObject::Complex(out));
        return Ok(math2_attrib(
            heap,
            result,
            operands[0],
            sb,
            out_len,
            vals.len(),
            digits_vec.len(),
        ));
    }
    let values = reals_of_value(heap, operands[0]).map_err(RSignal::from)?;
    // GNU's SETUP_Math2 empty arrangement exactly — the empty input
    // answering the empty vector with its own attribute chain.
    if values.is_empty() {
        let result = heap.alloc(RObject::Real(Vec::new()));
        return Ok(shallow_duplicate_attrib(heap, result, operands[0]));
    }
    // GNU's math2 recycling exactly — both operands recycling in lockstep
    // to the longer extent exactly as MOD_ITERATE2 arranges.
    let out_len = values.len().max(digits_vec.len());
    let out: Vec<f64> = (0..out_len)
        .map(|index| {
            let v = values[index % values.len()];
            let el_digits = digits_vec[index % digits_vec.len()];
            if id == ROUND {
                if v.is_nan() || !v.is_finite() {
                    v
                } else {
                    fround_gnu(v, el_digits)
                }
            } else {
                // fprec handles its own NaN/Inf discipline — the
                // digits operand's NA propagating through the IEEE
                // addition exactly as GNU.
                signif_digits(v, el_digits)
            }
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    Ok(math2_attrib(
        heap,
        result,
        operands[0],
        sb,
        out_len,
        values.len(),
        digits_vec.len(),
    ))
}
