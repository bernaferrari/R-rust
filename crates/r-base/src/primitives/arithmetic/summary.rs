use super::super::*;
use super::numeric::numerics_of;
use super::seq::concat_vectors;
use super::subtotal;
use r_core::support::extended::{Extended, USE_EXTENDED};
use std::borrow::Cow;

/// `sum`/`prod`/`min`/`max` — scalar folds with GNU NA propagation: any NA
/// element poisons the reduction (the slice has no na.rm yet). Integer and
/// logical inputs fold in integer arithmetic exactly as GNU does; real
/// inputs fold in real.
pub fn reduction(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Evaluate each argument once. Keep argument boundaries for sum,
    // which accumulates each vector separately before combining totals.
    let roots = heap.eval.eval_roots.frame();
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args = Vec::new();
    let mut na_rm = false;
    let mut seen_na_rm = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", inputs.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        roots.protect(value);
        evaluated_args.push(value);
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("na.rm") {
            if seen_na_rm {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(
                    heap,
                    interner,
                    if call == ValueId::NIL {
                        ValueId::NO_CALL
                    } else {
                        call
                    },
                );
                return Err(EvalError::TypeError(
                    "formal argument \"na.rm\" matched by multiple actual arguments",
                )
                .into());
            }
            seen_na_rm = true;
            na_rm = matches!(
                heap.object(value),
                Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
            );
        } else if value != ValueId::NIL {
            // GNU documents NULL as integer(0) in the variadic summary
            // functions: it contributes no elements and, unlike a real or
            // character zero-length vector, no type promotion either.
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if let Some(value) = dispatch::group_method(
        heap,
        interner,
        "Summary",
        op,
        args,
        caller_env,
        &evaluated_args,
    )? {
        return Ok(value);
    }
    // GNU's temporal Summary methods: Date and POSIXt admit only the
    // extreme/range operations, while difftime additionally admits sum. The
    // group-method table is still sparse in this port, so the fallback keeps
    // the same user-visible contract here rather than silently degrading the
    // result to a bare number.
    let first_input = inputs.first().copied();
    if let Some(source) = first_input {
        let temporal_date = is_date_classed(heap, interner, source);
        let temporal_posix = is_posixct_classed(heap, interner, source);
        if (temporal_date || temporal_posix) && matches!(op, SUM | PROD) {
            let generic = if op == SUM { "sum" } else { "prod" };
            let message = if temporal_date {
                format!("{generic} not defined for \"Date\" objects")
            } else {
                format!("'{generic}' not defined for \"POSIXt\" objects")
            };
            return Err(EvalError::Condition(message).into());
        }
        if is_difftime_classed(heap, interner, source) && op == PROD {
            return Err(EvalError::Condition(
                "'prod' not defined for \"difftime\" objects".to_string(),
            )
            .into());
        }
    }

    // GNU do_summary: only NULL/logical/integer/double/complex enter the
    // arithmetic reductions; min/max additionally admit character. Every
    // other SEXPTYPE is "invalid 'type' (<type>) of argument".
    for &input in &inputs {
        if let Some(RObject::Altrep(provider)) = heap.object(input)
            && let Some(sequence) = provider.compact_integer_sequence()
        {
            if op == SUM {
                continue;
            }
            if inputs.len() == 1
                && matches!(op, MIN | MAX)
                && get_attrib(heap, interner, input, "class").is_none()
                && let Some((lo, hi)) = sequence.bounds()
            {
                return Ok(heap.alloc(RObject::Integer(vec![if op == MIN { lo } else { hi }])));
            }
        }
        materialize_operand(heap, input)?;
        let object = heap.object(input);
        let admitted = match object {
            Some(RObject::Nil | RObject::Logical(_) | RObject::Integer(_) | RObject::Real(_)) => {
                true
            }
            Some(RObject::Complex(_)) => !matches!(op, MIN | MAX),
            Some(RObject::String(_)) => matches!(op, MIN | MAX),
            _ => false,
        };
        if !admitted {
            return Err(EvalError::Condition(format!(
                "invalid 'type' ({}) of argument",
                subset::extraction_type_name(object)
            ))
            .into());
        }
    }
    let difftime_sum = op == SUM
        && first_input.is_some_and(|source| is_difftime_classed(heap, interner, source))
        && inputs
            .iter()
            .all(|input| is_difftime_classed(heap, interner, *input));
    let mut reduction_inputs = inputs.clone();
    let mut difftime_target_units = first_input
        .map(|source| difftime_units(heap, interner, source))
        .unwrap_or_else(|| "secs".to_string());
    if difftime_sum {
        let input_units: Vec<String> = inputs
            .iter()
            .map(|input| difftime_units(heap, interner, *input))
            .collect();
        let mixed = input_units.iter().any(|units| units != &input_units[0]);
        if mixed {
            difftime_target_units = "secs".to_string();
        }
        let target_scale = unit_seconds(&difftime_target_units);
        if mixed {
            let mut scaled_inputs = Vec::with_capacity(inputs.len());
            for (input, units) in inputs.iter().zip(input_units.iter()) {
                let scale = unit_seconds(units) / target_scale;
                let values: Vec<f64> = reals_of_value(heap, *input)
                    .map_err(RSignal::from)?
                    .into_iter()
                    .map(|value| value * scale)
                    .collect();
                scaled_inputs.push(heap.alloc(RObject::Real(values)));
            }
            reduction_inputs = scaled_inputs;
        }
    }

    let folded = if op == SUM {
        let total = sum_arguments(heap, &reduction_inputs, na_rm)?;
        heap.alloc(total)
    } else {
        let combined = if reduction_inputs.is_empty() {
            // GNU seeds prod in REALSXP for absent or NULL inputs.
            // min/max use their
            // real infinities after the no-non-missing warning.
            if op == PROD {
                heap.alloc(RObject::Real(Vec::new()))
            } else {
                heap.alloc(RObject::Logical(Vec::new()))
            }
        } else if matches!(op, MIN | MAX)
            && reduction_inputs
                .iter()
                .any(|v| matches!(heap.object(*v), Some(RObject::String(_))))
        {
            // GNU summary.c (PR#17160): when any argument to min/max is character,
            // all arguments coerce to character (with logical -> integer "0"/"1"
            // before string conversion, matching GNU's summary coercion order).
            let na_int = r_core::object::NA_INTEGER;
            let na_str = interner.intern_string("\0NA");
            let mut out = Vec::new();
            for &inp in &reduction_inputs {
                match heap.object(inp).cloned() {
                    Some(RObject::String(vals)) => out.extend(vals),
                    Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                        for v in vals {
                            if v == na_int {
                                out.push(na_str);
                            } else {
                                out.push(interner.intern_string(&v.to_string()));
                            }
                        }
                    }
                    Some(RObject::Real(vals)) => {
                        for v in vals {
                            if v.is_nan() {
                                out.push(na_str);
                            } else {
                                out.push(interner.intern_string(&r_core::print::format_real(v)));
                            }
                        }
                    }
                    _ => {
                        let coerced = coercion::coerce_character(heap, interner, inp)?;
                        if let Some(RObject::String(vals)) = heap.object(coerced).cloned() {
                            out.extend(vals);
                        }
                    }
                }
            }
            heap.alloc(RObject::String(out))
        } else {
            concat_vectors(heap, &reduction_inputs)?
        };
        reduction_fold(
            heap,
            interner,
            op,
            combined,
            na_rm,
            caller_env,
            ReductionCall::Primitive,
        )?
    };
    if let Some(source) = first_input {
        if matches!(op, MIN | MAX)
            && (is_date_classed(heap, interner, source)
                || is_posixct_classed(heap, interner, source)
                || is_difftime_classed(heap, interner, source))
        {
            return preserve_range_attributes(heap, interner, folded, source);
        }
        if difftime_sum {
            let stamped = preserve_range_attributes(heap, interner, folded, source)?;
            if difftime_target_units != difftime_units(heap, interner, source) {
                let units = heap.alloc(RObject::String(vec![
                    interner.intern_string(&difftime_target_units),
                ]));
                return copy_with_attrib(heap, interner, stamped, "units", units)
                    .map_err(RSignal::from);
            }
            return Ok(stamped);
        }
    }
    Ok(folded)
}

fn sum_integer(values: &[i32], na_rm: bool) -> Option<f64> {
    use r_core::object::NA_INTEGER;

    if !na_rm && values.contains(&NA_INTEGER) {
        return None;
    }
    // Any u32-sized vector of i32s has a sum that fits in i64.
    let len = values.len();
    fn total(iter: impl Iterator<Item = i32>, len: usize) -> i128 {
        if len <= u32::MAX as usize {
            i128::from(iter.map(i64::from).sum::<i64>())
        } else {
            iter.map(i128::from).sum()
        }
    }
    let iter = values.iter().copied();
    Some(if na_rm {
        total(iter.filter(|&value| value != NA_INTEGER), len)
    } else {
        total(iter, len)
    } as f64)
}

/// As in GNU summary.c, choose a result type before visiting elements, then
/// add one subtotal per argument. Flattening changes rounding and needlessly
/// materializes compact sequences.
fn sum_arguments(heap: &Heap, inputs: &[ValueId], na_rm: bool) -> Result<RObject, EvalError> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};

    let complex = inputs
        .iter()
        .any(|&v| matches!(heap.object(v), Some(RObject::Complex(_))));
    let mut integer = !complex
        && !inputs
            .iter()
            .any(|&v| matches!(heap.object(v), Some(RObject::Real(_))));
    let mut total = RComplex { r: 0.0, i: 0.0 };
    for &input in inputs {
        let part = match heap.object(input) {
            Some(RObject::Altrep(provider)) => provider
                .compact_integer_sequence()
                .ok_or(EvalError::TypeError("invalid sum argument"))?
                .sum(),
            Some(RObject::Integer(values) | RObject::Logical(values)) => {
                let Some(part) = heap
                    .sequence_sum(input)
                    .or_else(|| sum_integer(values, na_rm))
                else {
                    let missing = f64::from_bits(NA_REAL_BITS);
                    return Ok(if complex {
                        RObject::Complex(vec![RComplex {
                            r: missing,
                            i: missing,
                        }])
                    } else if integer {
                        RObject::Integer(vec![NA_INTEGER])
                    } else {
                        RObject::Real(vec![missing])
                    });
                };
                part
            }
            Some(RObject::Real(values)) => heap
                .sequence_sum(input)
                .unwrap_or_else(|| subtotal::sum_real(values, na_rm)),
            Some(RObject::Complex(values)) => {
                let subtotal = subtotal::sum_complex(values, na_rm);
                if !total.i.is_nan() {
                    total.i += subtotal.i;
                }
                subtotal.r
            }
            _ => return Err(EvalError::TypeError("invalid sum argument")),
        };
        // Keep the first NaN payload across argument boundaries. Once an
        // integer total overflows, cancellation cannot demote it back.
        if !total.r.is_nan() {
            total.r += part;
        }
        integer &= total.r.abs() <= f64::from(i32::MAX);
    }
    Ok(if complex {
        RObject::Complex(vec![total])
    } else if integer {
        RObject::Integer(vec![total.r as i32])
    } else {
        RObject::Real(vec![total.r])
    })
}

/// The range fast path performs the same two reductions as base::.rangeNum.
/// Materialize their R calls only when a condition makes them observable.
#[derive(Clone, Copy)]
pub(super) enum ReductionCall {
    Primitive,
    NumericRange,
    OtherRange,
}

impl ReductionCall {
    pub(super) fn warning_call(
        self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        op: PrimitiveId,
    ) -> ValueId {
        if matches!(self, Self::Primitive) {
            return heap.eval.primitive_call;
        }
        let symbol =
            |heap: &mut Heap, name| heap.install_symbol_object(name, ValueId::NIL, ValueId::NIL);
        let head = symbol(
            heap,
            names.intern_symbol(if op == MIN { "min" } else { "max" }),
        );
        let x = symbol(heap, names.intern_symbol("x"));
        // Numeric inputs have already been filtered. Logical, character
        // and NULL inputs pass na.rm to both min and max explicitly.
        let tail = if matches!(self, Self::OtherRange) {
            let na_rm = symbol(heap, names.intern_symbol("na.rm"));
            heap.alloc(RObject::Pairlist {
                car: na_rm,
                cdr: ValueId::NIL,
                tag: na_rm,
            })
        } else {
            ValueId::NIL
        };
        let args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: tail,
            tag: ValueId::NIL,
        });
        heap.alloc(RObject::Language {
            car: head,
            cdr: args,
            tag: ValueId::NIL,
        })
    }
}

pub(super) fn reduction_fold(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    input: ValueId,
    na_rm: bool,
    caller_env: ValueId,
    origin: ReductionCall,
) -> EvalResult {
    // GNU's character extreme behavior exactly as summary.c arranges — the
    // variadic combine already coerced every argument through the character
    // discipline, so the fold here compares lexicographically; NA positions
    // poison unless na.rm strips them, and an empty result answers NA with
    // the no-non-missing warning rather than the real infinity.
    if matches!(op, MIN | MAX)
        && let Some(RObject::String(vals)) = heap.object(input)
    {
        let vals = vals.clone();
        let na_str = interner.intern_string("\0NA");
        let mut seen: Option<r_core::intern::InternedStr> = None;
        let mut any_na = false;
        for v in &vals {
            if *v == na_str {
                any_na = true;
                continue;
            }
            seen = Some(match seen {
                None => *v,
                Some(cur) => {
                    let cur_text = interner.string_text(cur);
                    let v_text = interner.string_text(*v);
                    let better = if op == MIN {
                        v_text < cur_text
                    } else {
                        v_text > cur_text
                    };
                    if better { *v } else { cur }
                }
            });
        }
        if any_na && !na_rm {
            return Ok(heap.alloc(RObject::String(vec![na_str])));
        }
        if let Some(best) = seen {
            return Ok(heap.alloc(RObject::String(vec![best])));
        }
        // GNU's empty character extreme exactly as summary.c arranges: NA
        // with a warning whose message omits the min/max naming the real
        // path carries.
        let call = origin.warning_call(heap, interner, op);
        conditions::signal_warning_with_call(
            heap,
            interner,
            "no non-missing arguments, returning NA",
            caller_env,
            call,
        )?;
        return Ok(heap.alloc(RObject::String(vec![na_str])));
    }
    if op == PROD
        && let Some(RObject::Complex(values)) = heap.object(input)
    {
        let mut pr = 1.0f64;
        let mut pi = 0.0f64;
        for c in values {
            if na_rm && (c.r.is_nan() || c.i.is_nan()) {
                continue;
            }
            let nr = pr * c.r - pi * c.i;
            let ni = pr * c.i + pi * c.r;
            pr = nr;
            pi = ni;
        }
        return Ok(heap.alloc(RObject::Complex(vec![r_core::object::RComplex {
            r: pr,
            i: pi,
        }])));
    }
    // GNU type fidelity: integer/logical inputs fold in integer arithmetic
    // for sum/prod and preserve type for min/max; real inputs fold in real.
    if let Some(RObject::Integer(values)) | Some(RObject::Logical(values)) = heap.object(input) {
        // GNU's rprod accumulates integers in long double and always
        // answers a double, so products never wrap.
        if op == PROD {
            let mut product = 1.0f64;
            for &v in values {
                if v == r_core::object::NA_INTEGER {
                    if na_rm {
                        continue;
                    }
                    return Ok(heap.alloc(RObject::Real(vec![f64::from_bits(
                        r_core::object::NA_REAL_BITS,
                    )])));
                }
                product *= v as f64;
            }
            return Ok(heap.alloc(RObject::Real(vec![product])));
        }
        let mut values = Cow::Borrowed(values.as_slice());
        if values.contains(&r_core::object::NA_INTEGER) {
            if !na_rm {
                return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER])));
            }
            values.to_mut().retain(|v| *v != r_core::object::NA_INTEGER);
        }
        // GNU's empty-extreme rule exactly — na.rm stripping every
        // element answering the real infinity exactly as the arrangement
        // arranges, the warning riding the no-non-missing condition.
        if values.is_empty() && (op == MIN || op == MAX) {
            warn_empty_extreme(heap, interner, op, caller_env, origin)?;
            let extreme = if op == MIN {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            return Ok(heap.alloc(RObject::Real(vec![extreme])));
        }
        let result: i32 = match op {
            MIN => values.iter().copied().fold(i32::MAX, i32::min),
            _ => values.iter().copied().fold(i32::MIN, i32::max),
        };
        return Ok(heap.alloc(RObject::Integer(vec![result])));
    }
    let mut values = match heap.object(input) {
        Some(RObject::Real(values)) => Cow::Borrowed(values.as_slice()),
        _ => Cow::Owned(reals_of_value(heap, input).map_err(RSignal::from)?),
    };
    if values.iter().any(|v| v.is_nan()) {
        if !na_rm {
            return Ok(heap.alloc(RObject::Real(vec![f64::from_bits(
                r_core::object::NA_REAL_BITS,
            )])));
        }
        values.to_mut().retain(|v| !v.is_nan());
    }
    let empty_extreme = values.is_empty() && matches!(op, MIN | MAX);
    let result = match op {
        PROD => values.iter().product(),
        MIN => values.iter().copied().fold(f64::INFINITY, f64::min),
        _ => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    };
    // GNU's empty-extreme warning exactly as the arrangement arranges.
    if empty_extreme {
        warn_empty_extreme(heap, interner, op, caller_env, origin)?;
    }
    Ok(heap.alloc(RObject::Real(vec![result])))
}

pub(super) fn warn_empty_extreme(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    caller_env: ValueId,
    origin: ReductionCall,
) -> Result<(), RSignal> {
    let message = if op == MIN {
        "no non-missing arguments to min; returning Inf"
    } else {
        "no non-missing arguments to max; returning -Inf"
    };
    let call = origin.warning_call(heap, interner, op);
    conditions::signal_warning_with_call(heap, interner, message, caller_env, call)
}

/// Summary methods on classed times wrap the unclassed range result with
/// the first argument's temporal attributes exactly as Summary.Date and
/// Summary.POSIXct arrange.
pub(super) fn preserve_range_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    source: ValueId,
) -> Result<ValueId, RSignal> {
    let mut out = result;
    if let Some(class_attr) = get_attrib(heap, interner, source, "class") {
        out = copy_with_attrib(heap, interner, out, "class", class_attr)?;
    }
    if let Some(tzone) = get_attrib(heap, interner, source, "tzone") {
        out = copy_with_attrib(heap, interner, out, "tzone", tzone)?;
    }
    if let Some(units) = get_attrib(heap, interner, source, "units") {
        out = copy_with_attrib(heap, interner, out, "units", units)?;
    }
    Ok(out)
}

/// `mean`/`var`/`sd`/`median` with GNU's na.rm handling: absent or FALSE,
/// any NA poisons the result to NA; TRUE drops NA positions first. The
/// na.rm argument resolves tagged or positional.
/// GNU real_mean exactly on platforms where long double is double (the
/// reference macOS/Linux aarch64 platform): first-pass mean, overflow
/// rescaling, then the mean-centered correction pass.
pub(in crate::primitives) fn gnu_real_mean_exact(xs: &[f64]) -> f64 {
    if USE_EXTENDED && let Some(mean) = Extended::corrected_mean(xs) {
        return mean;
    }
    // GNU's two-pass real mean discards a non-finite first pass and then
    // rescans with scaled terms. That makes the first NaN-payload input
    // decisive: an R NA must survive as the NA payload rather than being
    // canonicalized into a plain NaN by the floating-point fold, while an
    // earlier ordinary NaN remains ordinary even when a later element is
    // NA. Preserve that ordered payload rule explicitly instead of
    // relying on hardware NaN propagation through Rust's `+` lowering.
    let n = xs.len() as f64;
    let mut total = 0.0f64;
    for x in xs {
        total += *x;
    }
    if total.is_nan() {
        return xs
            .iter()
            .copied()
            .find(|value| value.is_nan())
            .unwrap_or(total);
    }
    let finite_total = total.is_finite();
    let mut mean = if finite_total {
        total / n
    } else {
        let mut scaled = 0.0f64;
        for x in xs {
            scaled += *x / n;
        }
        scaled
    };
    if finite_total && mean.is_finite() {
        let mut correction = 0.0f64;
        for x in xs {
            correction += *x - mean;
        }
        mean += correction / n;
    } else if mean.is_finite() {
        let mut correction = 0.0f64;
        for x in xs {
            correction += (*x - mean) / n;
        }
        mean += correction;
    }
    mean
}

/// GNU complex_mean exactly: independent component means followed by the
/// finite-component correction pass. Unlike the real mean's rescaling
/// path, the complex component fold lets an R NA payload win over an
/// ordinary NaN in the same component regardless of order; preserve that
/// distinction before Rust arithmetic canonicalizes the payload.
fn gnu_complex_mean_exact(vals: &[r_core::object::RComplex]) -> r_core::object::RComplex {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let mut re_missing: Option<f64> = None;
    let mut im_missing: Option<f64> = None;
    for z in vals {
        if z.r.to_bits() == r_core::object::NA_REAL_BITS {
            re_missing = Some(na);
        } else if re_missing.is_none() && z.r.is_nan() {
            re_missing = Some(z.r);
        }
        if z.i.to_bits() == r_core::object::NA_REAL_BITS {
            im_missing = Some(na);
        } else if im_missing.is_none() && z.i.is_nan() {
            im_missing = Some(z.i);
        }
    }
    let n = vals.len() as f64;
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for z in vals {
        re += z.r;
        im += z.i;
    }
    re /= n;
    im /= n;
    if re_missing.is_some() || im_missing.is_some() {
        return r_core::object::RComplex {
            r: re_missing.unwrap_or(re),
            i: im_missing.unwrap_or(im),
        };
    }
    if re.is_finite() && im.is_finite() {
        let mut re_correction = 0.0f64;
        let mut im_correction = 0.0f64;
        for z in vals {
            re_correction += z.r - re;
            im_correction += z.i - im;
        }
        re += re_correction / n;
        im += im_correction / n;
    }
    r_core::object::RComplex { r: re, i: im }
}

pub fn stat_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let input = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("statistic requires input"))?;
    let na_rm = match named
        .iter()
        .find(|(n, _)| n == "na.rm")
        .map(|(_, v)| *v)
        .or_else(|| positional.get(1).copied())
    {
        Some(flag) => matches!(
            heap.object(flag),
            Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
        ),
        None => false,
    };
    // GNU's covariance discipline exactly: a matrix input to var answers
    // the column-covariance matrix rather than a scalar — the entrywise
    // mean-centered cross-products with the m-1 divisor, dimensioned n×n
    // as GNU's cov arranges.
    if op == VAR {
        let dim = get_attrib(heap, interner, input, "dim").and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            _ => None,
        });
        if let Some((rows, cols)) = dim
            && rows > 1
            && cols > 0
        {
            let flat = numerics_of(heap, input).map_err(RSignal::from)?;
            if flat.len() == rows * cols {
                // Column-major exactly as R matrices store.
                let col =
                    |j: usize| -> Vec<f64> { (0..rows).map(|i| flat[i + j * rows]).collect() };
                let cols_data: Vec<Vec<f64>> = (0..cols).map(col).collect();
                let means: Vec<f64> = cols_data
                    .iter()
                    .map(|c| c.iter().sum::<f64>() / rows as f64)
                    .collect();
                let mut entries = vec![0.0f64; cols * cols];
                for a in 0..cols {
                    for b in 0..cols {
                        let mut acc = 0.0f64;
                        for (&xa, &xb) in cols_data[a].iter().zip(&cols_data[b]) {
                            acc += (xa - means[a]) * (xb - means[b]);
                        }
                        entries[a + b * cols] = acc / (rows as f64 - 1.0);
                    }
                }
                let result = heap.alloc(RObject::Real(entries));
                let dim_vec = heap.alloc(RObject::Integer(vec![cols as i32, cols as i32]));
                return copy_with_attrib(heap, interner, result, "dim", dim_vec)
                    .map_err(RSignal::from);
            }
        }
    }
    if op == MEAN {
        let na_int = r_core::object::NA_INTEGER;
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        return match heap.object(input) {
            Some(RObject::Complex(values)) => {
                let mean = gnu_complex_mean_exact(values);
                Ok(heap.alloc(RObject::Complex(vec![mean])))
            }
            Some(RObject::Real(values)) => {
                let mean = gnu_real_mean_exact(values);
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            Some(RObject::Integer(values) | RObject::Logical(values)) => {
                let mean = if values.contains(&na_int) {
                    na
                } else {
                    values.iter().map(|&x| f64::from(x)).sum::<f64>() / values.len() as f64
                };
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            // A compact integer sequence has unit stride and no missing
            // elements. Its midpoint is exact even across the i32 range.
            Some(RObject::Altrep(provider)) => {
                let mean = provider
                    .compact_integer_sequence()
                    .ok_or(EvalError::TypeError(
                        "mean requires numeric or logical data",
                    ))?
                    .bounds()
                    .map_or(f64::NAN, |(lo, hi)| (f64::from(lo) + f64::from(hi)) / 2.0);
                Ok(heap.alloc(RObject::Real(vec![mean])))
            }
            _ => Err(EvalError::TypeError("mean requires numeric or logical data").into()),
        };
    }
    let mut xs = numerics_of(heap, input).map_err(RSignal::from)?;
    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
    let any_na = xs.iter().any(|v| v.is_nan());
    if any_na && !na_rm {
        return Ok(heap.alloc(RObject::Real(vec![na_real])));
    }
    xs.retain(|v| !v.is_nan());
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![na_real])));
    }
    let result = match op {
        VAR => {
            // GNU's sample variance with the mean-centered two-pass form.
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            xs.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (xs.len() as f64 - 1.0)
        }
        SD => {
            let mean = xs.iter().sum::<f64>() / xs.len() as f64;
            (xs.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (xs.len() as f64 - 1.0))
                .sqrt()
        }
        _ => {
            // GNU's median: mean of the two central order statistics for
            // even lengths.
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = xs.len();
            if n % 2 == 1 {
                xs[n / 2]
            } else {
                (xs[n / 2 - 1] + xs[n / 2]) / 2.0
            }
        }
    };
    Ok(heap.alloc(RObject::Real(vec![result])))
}
