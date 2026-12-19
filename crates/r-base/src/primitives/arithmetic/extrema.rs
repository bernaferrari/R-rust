use super::super::*;
use super::numeric::numerics_of;
use super::seq::concat_vectors;
use super::summary::{
    ReductionCall, preserve_range_attributes, reduction_fold, warn_empty_extreme,
};

fn empty_range(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    origin: ReductionCall,
) -> EvalResult {
    warn_empty_extreme(heap, interner, MIN, caller_env, origin)?;
    warn_empty_extreme(heap, interner, MAX, caller_env, origin)?;
    Ok(heap.alloc(RObject::Real(vec![f64::INFINITY, f64::NEG_INFINITY])))
}

/// range(...) — min and max of the concatenated inputs as a two-element
/// vector, integer-typed for integer inputs exactly as GNU.
pub fn range_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args: Vec<ValueId> = Vec::new();
    let mut na_rm = false;
    let mut finite = false;
    let mut seen_na_rm = false;
    let mut seen_finite = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        evaluated_args.push(roots.protect(value));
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
            na_rm = logical_scalar(heap, value);
        } else if tag_name.as_deref() == Some("finite") {
            if seen_finite {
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
                    "formal argument \"finite\" matched by multiple actual arguments",
                )
                .into());
            }
            seen_finite = true;
            finite = logical_scalar(heap, value);
        } else {
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if finite {
        na_rm = true;
    }
    // GNU's range is a Summary-group internal generic: method dispatch
    // follows argument evaluation and na.rm fixup, before the numeric
    // fallback interprets the concatenated inputs.
    if let Some(value) = dispatch::group_method(
        heap,
        interner,
        "Summary",
        RANGE_FN,
        args,
        caller_env,
        &evaluated_args,
    )? {
        return Ok(value);
    }
    // range.default concatenates via c(), which drops NULL arguments.
    // Keep them during Summary dispatch and omit them only in the fallback.
    inputs.retain(|&value| value != ValueId::NIL);
    for &input in &inputs {
        r_core::prim::materialize_operand(heap, input)?;
    }
    if inputs.is_empty() {
        return empty_range(heap, interner, caller_env, ReductionCall::OtherRange);
    }
    let source = inputs[0];
    if class_contains(heap, interner, source, "factor")
        || class_contains(heap, interner, source, "ordered")
    {
        return Err(EvalError::Condition("‘range’ not meaningful for factors".to_string()).into());
    }
    // range.default uses c(...) before the two reductions. In
    // particular a logical mixed with strings becomes "TRUE" or "FALSE".
    if inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::String(_))))
    {
        let mut text = Vec::new();
        for value in inputs {
            let chars = coercion::coerce_character(heap, interner, value)?;
            if let Some(RObject::String(values)) = heap.object(chars) {
                heap.check_allocation(
                    text.len().saturating_add(values.len()),
                    size_of::<r_core::intern::InternedStr>(),
                )?;
                text.extend_from_slice(values);
            }
        }
        let combined = roots.protect(heap.alloc(RObject::String(text)));
        let min = roots.protect(reduction_fold(
            heap,
            interner,
            MIN,
            combined,
            na_rm,
            caller_env,
            ReductionCall::OtherRange,
        )?);
        let max = reduction_fold(
            heap,
            interner,
            MAX,
            combined,
            na_rm,
            caller_env,
            ReductionCall::OtherRange,
        )?;
        let (Some(RObject::String(lo)), Some(RObject::String(hi))) =
            (heap.object(min), heap.object(max))
        else {
            return Err(EvalError::TypeError("invalid character range").into());
        };
        return Ok(heap.alloc(RObject::String(vec![lo[0], hi[0]])));
    }
    let combined = concat_vectors(heap, &inputs).map_err(RSignal::from)?;
    if let Some(RObject::Integer(values)) | Some(RObject::Logical(values)) = heap.object(combined) {
        let mut values = values.clone();
        if values.contains(&r_core::object::NA_INTEGER) {
            if !na_rm {
                let result = heap.alloc(RObject::Integer(vec![
                    r_core::object::NA_INTEGER,
                    r_core::object::NA_INTEGER,
                ]));
                return preserve_range_attributes(heap, interner, result, source);
            }
            values.retain(|v| *v != r_core::object::NA_INTEGER);
        }
        if values.is_empty() {
            let origin = if inputs
                .iter()
                .all(|&v| matches!(heap.object(v), Some(RObject::Logical(_))))
            {
                ReductionCall::OtherRange
            } else {
                ReductionCall::NumericRange
            };
            let result = empty_range(heap, interner, caller_env, origin)?;
            return preserve_range_attributes(heap, interner, result, source);
        }
        let lo = values.iter().copied().fold(i32::MAX, i32::min);
        let hi = values.iter().copied().fold(i32::MIN, i32::max);
        let result = heap.alloc(RObject::Integer(vec![lo, hi]));
        return preserve_range_attributes(heap, interner, result, source);
    }
    let mut values = reals_of_value(heap, combined).map_err(RSignal::from)?;
    if finite {
        values.retain(|v| v.is_finite());
    } else if values.iter().any(|v| v.is_nan()) {
        if !na_rm {
            let missing = if values.iter().copied().any(r_core::object::is_na_real) {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                f64::NAN
            };
            let result = heap.alloc(RObject::Real(vec![missing, missing]));
            return preserve_range_attributes(heap, interner, result, source);
        }
        values.retain(|v| !v.is_nan());
    }
    if values.is_empty() {
        let result = empty_range(heap, interner, caller_env, ReductionCall::NumericRange)?;
        return preserve_range_attributes(heap, interner, result, source);
    }
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let result = heap.alloc(RObject::Real(vec![lo, hi]));
    preserve_range_attributes(heap, interner, result, source)
}

/// Copy GNU's `mostattributes(mmm) <- attributes(elts[[1L]])` onto a pmin/pmax
/// result: preserves `dim` (and `dimnames`) when the product matches `len`,
/// `names` when its length matches `len`, and other non-structural attributes.
fn copy_pminmax_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    source: ValueId,
    len: usize,
) -> Result<ValueId, RSignal> {
    let mut out = result;
    let mut dim_ok = false;
    if let Some(dim) = get_attrib(heap, interner, source, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim)
    {
        let prod: i64 = dims.iter().map(|d| *d as i64).product();
        if prod == len as i64 {
            out = copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)?;
            dim_ok = true;
            if let Some(dn) = get_attrib(heap, interner, source, "dimnames") {
                out =
                    copy_with_attrib(heap, interner, out, "dimnames", dn).map_err(RSignal::from)?;
            }
        }
    }
    if !dim_ok
        && let Some(names) = get_attrib(heap, interner, source, "names")
        && vector_length(heap, names) == Some(len)
    {
        out = copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)?;
    }
    Ok(out)
}

/// pmin/pmax — elementwise extrema across the input vectors with recycling.
/// NA poisons a position unless na.rm strips it; integer inputs stay integer.
pub fn pminmax_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (inputs, na_rm, _) = collect_variadic_inputs(heap, interner, args, caller_env)?;
    if inputs.is_empty() {
        return Err(EvalError::TypeError("pmin/pmax require input").into());
    }
    // GNU do_pmin validates each atomic input until encountering
    // mixed empty/nonempty lengths. Later columns are then ignored.
    let empty = vector_length(heap, inputs[0]).unwrap_or(0) == 0;
    for &input in &inputs {
        if matches!(
            heap.object(input),
            Some(RObject::Complex(_) | RObject::Raw(_))
        ) {
            return Err(EvalError::TypeError("invalid input type").into());
        }
        if (vector_length(heap, input).unwrap_or(0) == 0) != empty {
            break;
        }
    }
    let want_min = op == PMIN;
    // GNU's character coercion rules exactly: any character input lifts every
    // operand to character — numbers rendering through as.character —
    // and the extrema compare lexicographically byte-wise.
    let any_character = inputs
        .iter()
        .any(|v| matches!(heap.object(*v), Some(RObject::String(_))));
    if any_character {
        let columns: Vec<Vec<Option<String>>> = inputs
            .iter()
            .map(|v| {
                let n = vector_length(heap, *v).unwrap_or(0);
                match heap.object(*v).cloned() {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|s| {
                            let text = interner.string_text(*s).to_string();
                            // NA strings ride the interner's NA sentinel —
                            // the raw text never answers NA exactly as
                            // the character vector's own NA discipline.
                            if text == "\0NA" { None } else { Some(text) }
                        })
                        .collect(),
                    _ => {
                        let rs = reals_of_value(heap, *v).unwrap_or_default();
                        (0..n)
                            .map(|i| {
                                let x = rs.get(i).copied().unwrap_or(f64::NAN);
                                if x.is_nan() {
                                    None
                                } else if x.fract() == 0.0 && x.abs() < 1e15 {
                                    Some(format!("{}", x as i64))
                                } else {
                                    Some(format!("{x}"))
                                }
                            })
                            .collect()
                    }
                }
            })
            .collect();
        let len = columns.iter().map(|c| c.len()).max().unwrap_or(0);
        if len == 0 || columns.iter().any(|c| c.is_empty()) {
            return Ok(heap.alloc(RObject::String(Vec::new())));
        }
        let mut out: Vec<r_core::intern::InternedStr> = Vec::with_capacity(len);
        for i in 0..len {
            let mut acc: Option<String> = None;
            let mut saw_na = false;
            for col in &columns {
                let v = col[i % col.len().max(1)].clone();
                match v {
                    None => {
                        if !na_rm {
                            saw_na = true;
                            break;
                        }
                        continue;
                    }
                    Some(text) => {
                        acc = Some(match acc {
                            None => text,
                            Some(cur) => {
                                let better = if want_min { text < cur } else { text > cur };
                                if better { text } else { cur }
                            }
                        });
                    }
                }
            }
            if saw_na || acc.is_none() {
                out.push(interner.intern_string("\0NA"));
            } else if let Some(text) = acc {
                out.push(interner.intern_string(&text));
            }
        }
        let res = heap.alloc(RObject::String(out));
        return copy_pminmax_attributes(heap, interner, res, inputs[0], len);
    }
    let all_int = inputs.iter().all(|v| {
        *v == ValueId::NIL
            || matches!(
                heap.object(*v),
                Some(RObject::Integer(_)) | Some(RObject::Logical(_)) | Some(RObject::Nil)
            )
    });
    let columns: Vec<Vec<f64>> = inputs.iter().map(|v| numeric_vector(heap, *v)).collect();
    let int_columns: Vec<Vec<i32>> = if all_int {
        inputs
            .iter()
            .map(|v| match heap.object(*v) {
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.clone(),
                _ => Vec::new(),
            })
            .collect()
    } else {
        Vec::new()
    };
    // GNU's empty-input rule exactly — any zero-length column yields the
    // empty result rather than recycling the others.
    let len = columns.iter().map(|c| c.len()).max().unwrap_or(0);
    if len == 0 || columns.iter().any(|c| c.is_empty()) {
        return Ok(heap.alloc(if all_int {
            RObject::Integer(Vec::new())
        } else {
            RObject::Real(Vec::new())
        }));
    }
    if all_int {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let mut acc: Option<i32> = None;
            let mut saw_na = false;
            for col in &int_columns {
                let v = col[i % col.len().max(1)];
                if v == r_core::object::NA_INTEGER {
                    if !na_rm {
                        saw_na = true;
                        break;
                    }
                    continue;
                }
                acc = Some(match acc {
                    None => v,
                    Some(a) if want_min => a.min(v),
                    Some(a) => a.max(v),
                });
            }
            out.push(if saw_na {
                r_core::object::NA_INTEGER
            } else {
                acc.unwrap_or(r_core::object::NA_INTEGER)
            });
        }
        let res = heap.alloc(RObject::Integer(out));
        return copy_pminmax_attributes(heap, interner, res, inputs[0], len);
    }
    // Preserve the first value on ties (including signed zero).
    // With na.rm the next input replaces a missing accumulator, even
    // when also missing. Otherwise the last NA or NaN wins.
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let mut acc = columns[0][i % columns[0].len()];
        for col in &columns[1..] {
            let v = col[i % col.len()];
            let better = if want_min { v < acc } else { v > acc };
            if better || (na_rm && acc.is_nan()) || (!na_rm && v.is_nan()) {
                acc = v;
            }
        }
        out.push(acc);
    }
    let res = heap.alloc(RObject::Real(out));
    copy_pminmax_attributes(heap, interner, res, inputs[0], len)
}

/// `summary(x)` — the default methods exactly as GNU's summary.default
/// family: numeric yields the five-number summary plus mean as a classed
/// vector, logical yields mode and counts, character yields the length/
/// unique/nchar profile, and factor/ordered yields level counts exactly
/// as summary.factor. The classed object prints through the
/// summaryDefault table path.
pub fn summary_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // promiseArgs before dispatch exactly as GNU's UseMethod rules: the
    // selected method re-matches every supplied argument, dots included,
    // rather than receiving only the already-forced object.
    let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if cells.is_empty() {
        let _ = eval_args(heap, interner, args, caller_env, 1)?;
        unreachable!();
    }
    let mut promised_cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(cells.len());
    for (car, tag) in cells {
        let cell = if car == ValueId::MISSING
            || matches!(heap.object(car), Some(RObject::Promise { .. }))
        {
            car
        } else {
            r_core::eval::new_promise(heap, car, caller_env)
        };
        promised_cells.push((cell, tag));
    }
    let mut promised_args = ValueId::NIL;
    for (car, tag) in promised_cells.iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: promised_args,
            tag: *tag,
        });
    }
    let first_cell = promised_cells[0].0;
    if first_cell == ValueId::MISSING {
        return Err(EvalError::Condition("argument 1 is empty".to_string()).into());
    }
    let value = force_if_promise(heap, interner, first_cell)?;

    // GNU's UseMethod arrangement exactly — classed objects dispatch to
    // summary.<class> before any type-based computation. Primitive summary
    // has no closure activation whose home environment supplies the base
    // registered-methods table, so after the user-visible chain this probe
    // consults that table explicitly; this is where baked registrations
    // such as stats' summary.infl live.
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let base_table = heap
        .packages
        .base_env_id
        .and_then(|base| r_core::env::lookup_in_frame(heap, base, table_sym))
        .map(|binding| binding.value);
    let classes = class_vector(heap, interner, value);
    for (idx, class) in classes.iter().enumerate() {
        let method_sym = interner.intern_symbol(&format!("summary.{class}"));
        let mut found =
            dispatch::lookup_method_function_in_chain(heap, interner, caller_env, method_sym)?;
        if found.is_none()
            && let Some(genv) = heap.packages.global_env_id
            && genv != caller_env
        {
            found = dispatch::lookup_method_function_in_chain(heap, interner, genv, method_sym)?;
        }
        if found.is_none()
            && let Some(table) = base_table
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, method_sym)
        {
            let candidate = force_if_promise(heap, interner, binding.value)?;
            if matches!(
                heap.object(candidate),
                Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
            ) {
                found = Some(candidate);
            }
        }
        if let Some(method) = found {
            let method = force_if_promise(heap, interner, method)?;
            let remaining = classes[idx + 1..].to_vec();
            heap.eval
                .s3_dispatch
                .push(("summary".to_string(), value, remaining));
            let result = dispatch::s3_apply_args(heap, interner, method, promised_args, caller_env);
            heap.eval.s3_dispatch.pop();
            return result;
        }
    }

    // GNU's summary is UseMethod("summary"): with no class method the
    // R-level summary.default answers, so its quantile/mean logic (Inf
    // handling, digits, logical/character/matrix forwarding) is the one
    // GNU ships rather than a parallel native computation.
    let default_sym = interner.intern_symbol("summary.default");
    if let Some((method, _)) = dispatch::resolve_s3_method(heap, interner, caller_env, default_sym)?
    {
        heap.eval
            .s3_dispatch
            .push(("summary".to_string(), value, Vec::new()));
        let result = dispatch::s3_apply_args(heap, interner, method, promised_args, caller_env);
        heap.eval.s3_dispatch.pop();
        return result;
    }

    // Non-dispatching summary computations are ordinary visible primitive
    // results; only a selected method may make the answer invisible.
    heap.eval.visible = true;

    // GNU's summary.default forwarding exactly — a matrix reaching the
    // default computation hands off to summary.matrix through the
    // closure exactly as base R arranges, the AsIs wrapper
    // riding along precisely because no summary.AsIs exists.
    let is_matrix = get_attrib(heap, interner, value, "dim").is_some_and(
        |dim_id| matches!(heap.object(dim_id), Some(RObject::Integer(dims)) if dims.len() == 2),
    );
    if is_matrix {
        let method_sym = interner.intern_symbol("summary.matrix");
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let applied = r_core::eval::apply_closure_public(
                    heap,
                    interner,
                    formals,
                    body,
                    env,
                    promised_args,
                    caller_env,
                )?;
                return force_if_promise(heap, interner, applied);
            }
        }
    }

    let names_attr = |heap: &mut Heap,
                      interner: &mut SymbolInterner,
                      target: ValueId,
                      names: &[&str]|
     -> Result<ValueId, RSignal> {
        let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(interned));
        copy_with_attrib(heap, interner, target, "names", names_obj).map_err(Into::into)
    };
    let class_summary = |heap: &mut Heap,
                         interner: &mut SymbolInterner,
                         target: ValueId|
     -> Result<ValueId, RSignal> {
        // GNU's exact class vector — summaryDefault first, table riding
        // the second position exactly as summary.default arranges.
        let class_obj = heap.alloc(RObject::String(vec![
            interner.intern_string("summaryDefault"),
            interner.intern_string("table"),
        ]));
        copy_with_attrib(heap, interner, target, "class", class_obj).map_err(Into::into)
    };

    // factor/ordered: level counts exactly as summary.factor — a plain
    // named integer vector, NAs count appended when missing values exist.
    if is_factor(heap, interner, value) {
        let levels = get_attrib(heap, interner, value, "levels")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        let codes: Vec<i32> = match heap.object(value) {
            Some(RObject::Integer(vals)) => vals.clone(),
            _ => Vec::new(),
        };
        let mut counts = vec![0i32; levels.len()];
        let mut na_count = 0i32;
        for code in &codes {
            if *code == r_core::object::NA_INTEGER {
                na_count += 1;
            } else if *code >= 1 && (*code as usize) <= levels.len() {
                counts[(*code - 1) as usize] += 1;
            }
        }
        let mut names: Vec<&str> = levels.iter().map(|s| s.as_str()).collect();
        if na_count > 0 {
            counts.push(na_count);
            names.push("NAs");
        }
        let result = heap.alloc(RObject::Integer(counts));
        return names_attr(heap, interner, result, &names);
    }

    match heap.object(value) {
        Some(RObject::Real(_)) | Some(RObject::Integer(_)) => {
            let vals: Vec<f64> = match heap.object(value) {
                Some(RObject::Real(v)) => v.clone(),
                Some(RObject::Integer(v)) => v
                    .iter()
                    .map(|&x| {
                        if x == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            x as f64
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let mut finite: Vec<f64> = vals.iter().copied().filter(|v| !v.is_nan()).collect();
            let na_count = vals.len() - finite.len();
            finite.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            // GNU's quantile type 7 interpolation exactly as the default.
            let quantile7 = |sorted: &[f64], prob: f64| -> f64 {
                let n = sorted.len();
                if n == 0 {
                    return f64::from_bits(r_core::object::NA_REAL_BITS);
                }
                if n == 1 {
                    return sorted[0];
                }
                let h = 1.0 + (n as f64 - 1.0) * prob;
                let lower = h.floor() as usize;
                if lower >= n {
                    return sorted[n - 1];
                }
                let frac = h - lower as f64;
                sorted[lower - 1] + frac * (sorted[lower] - sorted[lower - 1])
            };
            let (min, q1, median, mean, q3, max);
            if finite.is_empty() {
                let na = f64::from_bits(r_core::object::NA_REAL_BITS);
                min = na;
                q1 = na;
                median = na;
                mean = f64::NAN;
                q3 = na;
                max = na;
            } else {
                min = finite[0];
                q1 = quantile7(&finite, 0.25);
                median = quantile7(&finite, 0.5);
                mean = finite.iter().sum::<f64>() / finite.len() as f64;
                q3 = quantile7(&finite, 0.75);
                max = finite[finite.len() - 1];
            }
            let mut stats = vec![min, q1, median, mean, q3, max];
            let mut names = vec!["Min.", "1st Qu.", "Median", "Mean", "3rd Qu.", "Max."];
            if na_count > 0 {
                stats.push(na_count as f64);
                names.push("NAs");
            }
            let result = heap.alloc(RObject::Real(stats));
            let result = names_attr(heap, interner, result, &names)?;
            class_summary(heap, interner, result)
        }
        Some(RObject::Logical(vals)) => {
            let vals = vals.clone();
            let mut false_count = 0i32;
            let mut true_count = 0i32;
            let mut na_count = 0i32;
            for v in &vals {
                if *v == r_core::object::NA_INTEGER {
                    na_count += 1;
                } else if *v != 0 {
                    true_count += 1;
                } else {
                    false_count += 1;
                }
            }
            // GNU's logical summary is a character matrix of mode plus
            // counts, NAs column only when missing values exist.
            let mut cells = vec!["logical".to_string()];
            let mut names = vec!["Mode".to_string()];
            // GNU table(object, exclude = NULL) behavior exactly: a count
            // column appears only for values actually present in the
            // input — table never reports the zero-count unused level of
            // a logical vector.
            if false_count > 0 {
                names.push("FALSE".to_string());
                cells.push(false_count.to_string());
            }
            if true_count > 0 {
                names.push("TRUE".to_string());
                cells.push(true_count.to_string());
            }
            if na_count > 0 {
                names.push("NAs".to_string());
                cells.push(na_count.to_string());
            }
            let interned: Vec<_> = cells.iter().map(|c| interner.intern_string(c)).collect();
            let result = heap.alloc(RObject::String(interned));
            let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            let result = names_attr(heap, interner, result, &name_refs)?;
            class_summary(heap, interner, result)
        }
        Some(RObject::String(vals)) => {
            let texts: Vec<String> = vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect();
            let total = texts.len() as i32;
            let non_na: Vec<&String> = texts.iter().filter(|s| !s.starts_with('\0')).collect();
            let na_count = total as usize - non_na.len();
            let mut unique = std::collections::HashSet::new();
            let mut blank = 0i32;
            for s in &non_na {
                unique.insert(s.as_str());
                if s.is_empty() {
                    blank += 1;
                }
            }
            let min_nchar = if non_na.is_empty() {
                r_core::object::NA_INTEGER
            } else {
                non_na
                    .iter()
                    .map(|s| s.chars().count() as i32)
                    .min()
                    .unwrap_or(0)
            };
            let max_nchar = if non_na.is_empty() {
                r_core::object::NA_INTEGER
            } else {
                non_na
                    .iter()
                    .map(|s| s.chars().count() as i32)
                    .max()
                    .unwrap_or(0)
            };
            let mut stats = vec![total, unique.len() as i32, blank, min_nchar, max_nchar];
            let mut names = vec!["Length", "N.unique", "N.blank", "Min.nchar", "Max.nchar"];
            if na_count > 0 {
                stats.push(na_count as i32);
                names.push("NAs");
            }
            let result = heap.alloc(RObject::Integer(stats));
            let result = names_attr(heap, interner, result, &names)?;
            class_summary(heap, interner, result)
        }
        _ => Ok(value),
    }
}

pub(in crate::primitives) fn which_min_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let roots = heap.eval.eval_roots.frame();
    let source = roots.protect(operands[0]);
    if source == ValueId::NIL {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    let input = match heap.object(source) {
        Some(RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_)) => source,
        _ => coercion::coerce_double(heap, interner, source, Some(caller_env))?,
    };
    let xs = numerics_of(heap, input)?;
    let mut best: Option<usize> = None;
    for (index, v) in xs.iter().enumerate() {
        if v.is_nan() {
            continue;
        }
        best = match best {
            None => Some(index),
            Some(b) => {
                let better = if id == WHICH_MIN {
                    *v < xs[b]
                } else {
                    *v > xs[b]
                };
                if better { Some(index) } else { Some(b) }
            }
        };
    }
    let Some(index) = best else {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    };
    let result = roots.protect(heap.alloc(RObject::Integer(vec![(index + 1) as i32])));
    if let Some(names) = get_attrib(heap, interner, source, "names")
        && let Some(RObject::String(values)) = heap.object(names)
        && let Some(&name) = values.get(index)
    {
        let names = heap.alloc(RObject::String(vec![name]));
        return Ok(copy_with_attrib(heap, interner, result, "names", names)?);
    }
    Ok(result)
}

pub(in crate::primitives) fn iqr_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // IQR(x) = diff(quantile(x, c(.25, .75))) with NA removal
    // exactly as GNU's default — type 7 interpolation.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let mut vals = numerics_of(heap, operands[0]).map_err(RSignal::from)?;
    vals.retain(|v| !v.is_nan());
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let quantile7 = |sorted: &[f64], prob: f64| -> f64 {
        let n = sorted.len();
        if n == 0 {
            return f64::NAN;
        }
        if n == 1 {
            return sorted[0];
        }
        let h = 1.0 + (n as f64 - 1.0) * prob;
        let lower = h.floor() as usize;
        if lower >= n {
            return sorted[n - 1];
        }
        let frac = h - lower as f64;
        sorted[lower - 1] + frac * (sorted[lower] - sorted[lower - 1])
    };
    let iqr = quantile7(&vals, 0.75) - quantile7(&vals, 0.25);
    Ok(heap.alloc(RObject::Real(vec![iqr])))
}
