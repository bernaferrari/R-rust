use super::*;

/// `from:to` — unit-step sequence, ascending or descending, inclusive of
/// `to` when it lands exactly. Integer when both operands are integer,
/// real otherwise — GNU's documented behaviour for the slice.
pub fn colon_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's factor interaction exactly as `?.` arranges: colon between
    // factors crosses them — the first factor's levels varying slowest,
    // pair names joined through the colon separator, NA codes poisoning.
    if is_factor(heap, interner, operands[0]) && is_factor(heap, interner, operands[1]) {
        let codes_of = |v: ValueId| -> Vec<i32> {
            match heap.object(v) {
                Some(RObject::Integer(vals)) => vals.clone(),
                _ => Vec::new(),
            }
        };
        let levels_of = |v: ValueId| -> Vec<String> {
            match get_attrib(heap, interner, v, "levels") {
                Some(id) => match heap.object(id) {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|x| interner.string_text(*x).to_string())
                        .collect(),
                    _ => Vec::new(),
                },
                None => Vec::new(),
            }
        };
        let acodes = codes_of(operands[0]);
        let bcodes = codes_of(operands[1]);
        let alevels = levels_of(operands[0]);
        let blevels = levels_of(operands[1]);
        let nb = blevels.len() as i32;
        if !acodes.is_empty() && !bcodes.is_empty() && nb > 0 {
            let n = acodes.len().max(bcodes.len());
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let a = acodes[i % acodes.len()];
                let b = bcodes[i % bcodes.len()];
                if a == r_core::object::NA_INTEGER || b == r_core::object::NA_INTEGER {
                    out.push(r_core::object::NA_INTEGER);
                } else {
                    out.push((a - 1) * nb + b);
                }
            }
            let mut level_texts = Vec::new();
            for al in &alevels {
                for bl in &blevels {
                    level_texts.push(interner.intern_string(&format!("{}:{}", al, bl)));
                }
            }
            let result = heap.alloc(RObject::Integer(out));
            let levels_vec = heap.alloc(RObject::String(level_texts));
            let result = copy_with_attrib(heap, interner, result, "levels", levels_vec)
                .map_err(RSignal::from)?;
            let class_vec = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
            return copy_with_attrib(heap, interner, result, "class", class_vec)
                .map_err(RSignal::from);
        }
    }
    let colon_trap = heap
        .io
        .environment_value("_R_CHECK_LENGTH_COLON_")
        .is_some_and(|val| {
            matches!(
                val.as_str(),
                "T" | "True" | "TRUE" | "true" | "1" | "yes" | "YES" | "Yes"
            )
        });
    let extract_endpoint =
        |heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId| -> Result<f64, RSignal> {
            let len_and_first = match heap.object(value) {
                Some(RObject::Integer(v) | RObject::Logical(v)) if !v.is_empty() => Some((
                    v.len(),
                    if v[0] == r_core::object::NA_INTEGER {
                        f64::NAN
                    } else {
                        v[0] as f64
                    },
                )),
                Some(RObject::Real(v)) if !v.is_empty() => Some((v.len(), v[0])),
                Some(obj @ RObject::Altrep(_)) => {
                    let len = r_core::altrep::vector_len(obj).unwrap_or(0);
                    if len == 0 {
                        None
                    } else if let Some(first) = r_core::altrep::int_elt(obj, 0) {
                        Some((
                            len,
                            if first == r_core::object::NA_INTEGER {
                                f64::NAN
                            } else {
                                first as f64
                            },
                        ))
                    } else {
                        r_core::altrep::real_elt(obj, 0).map(|first| (len, first))
                    }
                }
                _ => None,
            };
            let Some((len, first)) = len_and_first else {
                return Err(EvalError::TypeError("NA/NaN argument").into());
            };
            if len > 1 {
                if colon_trap {
                    return Err(EvalError::TypeError("numerical expression has length > 1").into());
                }
                conditions::signal_warning_with_call(
                    heap,
                    interner,
                    &format!("numerical expression has {len} elements: only the first used"),
                    caller_env,
                    heap.eval.primitive_call,
                )?;
            }
            Ok(first)
        };
    let from = extract_endpoint(heap, interner, operands[0])?;
    let to = extract_endpoint(heap, interner, operands[1])?;
    if from.is_nan() || to.is_nan() {
        return Err(EvalError::Condition("NA/NaN argument".to_string()).into());
    }
    seq_colon(heap, from, to)
}

// Shared by colon and seq.int. The effective endpoint is the last unit
// step within the range. INT_MIN is NA_INTEGER, so it requires doubles.
pub(in crate::primitives) fn seq_colon(heap: &mut Heap, from: f64, to: f64) -> EvalResult {
    let span = (to - from).abs();
    if !span.is_finite() || span >= (1u64 << 52) as f64 {
        return Err(EvalError::TypeError("result would be too long a vector").into());
    }
    let n = (span + 1.0 + f64::from(f32::EPSILON)) as usize;
    if from.fract() == 0.0
        && from > f64::from(i32::MIN)
        && from <= f64::from(i32::MAX)
        && let Some(sequence) =
            r_core::altrep::CompactSeq::new(n, from as i32, if from <= to { 1 } else { -1 })
    {
        return heap.alloc_integer_sequence(sequence).map_err(RSignal::from);
    }
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<f64>() {
        if let Some(sequence) =
            r_core::altrep::CompactRealSeq::new(n, from, if from <= to { 1.0 } else { -1.0 })
        {
            return Ok(heap.alloc_real_sequence(sequence));
        }
        return Err(EvalError::TypeError("allocation is too large").into());
    }
    heap.check_allocation(n, size_of::<f64>())?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(if from <= to {
            from + i as f64
        } else {
            from - i as f64
        });
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// Convert a POSIXlt broken-down object to the POSIXct scalar/vector shape
/// seq.POSIXt works on before delegating calendar stepping. The conversion
/// uses the object's governing tzone exactly as as.POSIXct.POSIXlt arranges;
/// seq itself drops element names because the result is freshly generated.
fn posixlt_as_posixct_for_seq(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(epochs) = posixlt_to_epochs(heap, interner, value)? else {
        return Ok(None);
    };
    let converted = heap.alloc(RObject::Real(epochs));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let classed =
        copy_with_attrib(heap, interner, converted, "class", class).map_err(RSignal::from)?;
    let zone = get_attrib(heap, interner, value, "tzone")
        .map(|tz| string_vec(heap, interner, tz))
        .and_then(|zones| zones.into_iter().find(|zone| !zone.is_empty()))
        .unwrap_or_else(|| "UTC".to_string());
    let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&zone)]));
    copy_with_attrib(heap, interner, classed, "tzone", tzone)
        .map(Some)
        .map_err(RSignal::from)
}

/// Whether a bare symbol actual forwards a missing no-default formal
/// through a promise chain. GNU's seq is an ordinary closure generic, so
/// seqDtime's syntactically present `end` actual still reaches seq.POSIXt
/// as missing when seqDtime itself was called without `end`; forcing-chain
/// inspection recognizes exactly that shape without evaluating anything.
/// Symbols protected by a default promise answer false — the default is a
/// real value exactly as GNU's missingness rules arrange.
fn bare_actual_forwards_missing(
    heap: &Heap,
    _interner: &SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> bool {
    if expr == ValueId::MISSING {
        return true;
    }
    let (mut frame, mut name) = match heap.object(expr) {
        Some(RObject::Symbol { name, .. }) => (caller_env, *name),
        Some(RObject::Promise {
            expr: inner,
            env,
            value,
        }) if *value == ValueId::UNBOUND => {
            if *inner == ValueId::MISSING {
                return true;
            }
            let Some(RObject::Symbol { name, .. }) = heap.object(*inner) else {
                return false;
            };
            (*env, *name)
        }
        _ => return false,
    };
    let mut visited = std::collections::HashSet::new();
    while visited.insert((frame, name)) {
        let Some(binding) = r_core::env::lookup_in_frame(heap, frame, name) else {
            return false;
        };
        if binding.value == ValueId::MISSING {
            return true;
        }
        let Some(RObject::Promise { expr, env, value }) = heap.object(binding.value) else {
            return false;
        };
        if *value != ValueId::UNBOUND {
            return false;
        }
        if *expr == ValueId::MISSING {
            return true;
        }
        let Some(RObject::Symbol { name: next, .. }) = heap.object(*expr) else {
            return false;
        };
        frame = *env;
        name = *next;
    }
    false
}

/// `seq(from, to, by)` — GNU's general sequence. Integer-valued from/to/by
/// yield integer sequences when from and by are both whole, matching the
/// colon operator's integer fidelity; otherwise real. Positional and named
/// argument shapes both resolve — named extraction uses the same eval_args
/// machinery since seq's operands are positional in practice.
pub fn seq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Collect raw operands with tags so seq(from=1, to=5, by=2) resolves.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cleaned_cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut pos_index: usize = 0;
    const SEQ_FORMALS: [&str; 5] = ["from", "to", "by", "length.out", "along.with"];
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let is_untagged = !matches!(heap.object(tag), Some(RObject::Symbol { .. }));
        // GNU's seq is a closure generic, so a missing formal forwarded
        // into it remains a missing actual rather than forcing an error.
        // seqDtime relies on exactly that hole: its length-only extension
        // calls seq(beg, end, ...) with end absent. The primitive path
        // evaluates arguments eagerly, so translate that missing-formal
        // failure back into the absent actual it represents.
        if bare_actual_forwards_missing(heap, interner, car, caller_env) {
            if is_untagged {
                pos_index += 1;
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
            continue;
        }
        let evaluated = match eval(heap, interner, car, caller_env) {
            Err(RSignal::Error(err)) if matches!(err.as_ref(), EvalError::MissingArgument(_)) => {
                if is_untagged {
                    pos_index += 1;
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
                continue;
            }
            other => other?,
        };
        let value = force_if_promise(heap, interner, evaluated)?;
        let cell_tag = if is_untagged {
            let t = SEQ_FORMALS.get(pos_index).map(|formal| {
                let sym = interner.intern_symbol(formal);
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            });
            pos_index += 1;
            t.unwrap_or(ValueId::NIL)
        } else {
            tag
        };
        cleaned_cells.push((car, cell_tag));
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
    // GNU's argument matching exactly as the closure rules arrange:
    // exact tags win first, then a tag that prefixes exactly one formal
    // matches partially — seq(-pi, pi, len = 8) reaches length.out
    // exactly as GNU — while ambiguous prefixes match nothing.
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(hit) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(hit);
        }
        let partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| name.starts_with(n.as_str()) && n.len() < name.len())
            .map(|(_, v)| *v)
            .collect();
        if partials.len() == 1 {
            return Some(partials[0]);
        }
        positional.get(position).copied()
    };
    // Explicit NULL length.out is still a supplied argument in GNU's
    // closure model, but the sequence methods test is.null(length.out)
    // and therefore take the endpoint-stepping branch exactly as if no
    // count constrained the sequence. prettyDate relies on that shape:
    // seqDtime always passes length.out = NULL positionally when the end
    // bound governs the sequence.
    let length_out_value = lookup("length.out", 3).filter(|value| {
        *value != ValueId::NIL && !matches!(heap.object(*value), Some(RObject::Nil))
    });
    // GNU's seq S3 dispatch for Date and POSIXt endpoints (including calls
    // with `from` omitted, such as `seq(to = to, by = ..., length.out = ...)`):
    // delegate directly to `seq.Date` / `seq.POSIXt` so optional `from`,
    // default `by`, integer preservation, and arity validation match GNU.
    let dispatch_probe = lookup("from", 0).or_else(|| lookup("to", 1));
    if let Some(probe) = dispatch_probe
        && (is_date_classed(heap, interner, probe)
            || is_posixct_classed(heap, interner, probe)
            || is_posixlt_classed(heap, interner, probe))
    {
        let mut clean_args = ValueId::NIL;
        for (car, tag) in cleaned_cells.iter().rev() {
            clean_args = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: clean_args,
                tag: *tag,
            });
        }
        // Preserve argument tags even on cell 0 (e.g. `seq(to = to,
        // length.out = 4L)` where `from` is omitted and `to` is cell 0):
        // invoke `seq.<class>` directly as a language call so `to = ...`
        // binds to formal `to` rather than positional `from`.
        if let Some(class_attr) = get_attrib(heap, interner, probe, "class") {
            for cls in string_vec(heap, interner, class_attr) {
                let method_name = format!("seq.{cls}");
                let method_sym = interner.intern_symbol(&method_name);
                if let Some((method, lexical)) =
                    dispatch::resolve_s3_method(heap, interner, caller_env, method_sym)?
                {
                    let head = if lexical {
                        heap.alloc(RObject::Symbol {
                            name: method_sym,
                            value: ValueId::NIL,
                            internal: ValueId::NIL,
                        })
                    } else {
                        method
                    };
                    let call = heap.alloc(RObject::Language {
                        car: head,
                        cdr: clean_args,
                        tag: ValueId::NIL,
                    });
                    return eval(heap, interner, call, caller_env);
                }
            }
        }
    }
    let value_len = |heap: &Heap, id: ValueId| -> usize {
        if id == ValueId::NIL || id == ValueId::EMPTY_ENV {
            return 0;
        }
        match heap.object(id) {
            Some(RObject::Nil) => 0,
            Some(RObject::Altrep(provider)) => provider.len(),
            Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => v.len(),
            Some(RObject::Real(v)) => v.len(),
            Some(RObject::Complex(v)) => v.len(),
            Some(RObject::String(v)) => v.len(),
            Some(RObject::Raw(v)) => v.len(),
            Some(RObject::List(v)) | Some(RObject::Expression(v)) => v.len(),
            Some(RObject::Pairlist { .. }) => {
                let mut n = 0;
                let mut cur = id;
                while let Some((_, next, _)) = pairlist_parts(heap, cur) {
                    n += 1;
                    if next == ValueId::NIL {
                        break;
                    }
                    cur = next;
                }
                n
            }
            None => 0,
            _ => 1,
        }
    };
    let from_opt = lookup("from", 0);
    if let Some(from) = from_opt {
        // GNU's seq.Date dispatch for numeric steps exactly as seq.Date
        // arranges: epoch days step directly, length.out supplies the count
        // when `to` is absent, and the result reclasses to Date without ever
        // passing through the one-argument seq.default path.
        if is_date_classed(heap, interner, from) {
            let by_numeric = match lookup("by", 2) {
                Some(by) if !matches!(heap.object(by), Some(RObject::String(_))) => {
                    Some(first_real(heap, by).map_err(RSignal::from)?)
                }
                None => Some(1.0),
                _ => None,
            };
            if let Some(step) = by_numeric {
                let start = first_real(heap, from).map_err(RSignal::from)?;
                let values: Vec<f64> = if let Some(endpoint) = lookup("to", 1) {
                    let end = first_real(heap, endpoint).map_err(RSignal::from)?;
                    if step == 0.0 {
                        return Err(EvalError::TypeError("seq by zero").into());
                    }
                    let mut out = Vec::new();
                    let mut current = start;
                    for _ in 0..100_000_000 {
                        if (step > 0.0 && current > end) || (step < 0.0 && current < end) {
                            break;
                        }
                        out.push(current);
                        current += step;
                    }
                    out
                } else if let Some(length_value) = length_out_value {
                    let n = first_real(heap, length_value).map_err(RSignal::from)?;
                    if n < 0.0 {
                        return Err(
                            EvalError::Condition("invalid 'length.out' value".to_string()).into(),
                        );
                    }
                    let n = n as usize;
                    (0..n).map(|i| start + i as f64 * step).collect()
                } else {
                    vec![start]
                };
                let out = heap.alloc(RObject::Real(values));
                let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
                return copy_with_attrib(heap, interner, out, "class", class)
                    .map_err(RSignal::from);
            }
        }
        // GNU's seq.Date/seq.POSIXt dispatch: a character `by` on classed
        // input selects calendar units — day/week fixed, month/quarter/year
        // civil — and `to` may be absent when length.out is given.
        if let Some(by_val) = lookup("by", 2) {
            let spec = match heap.object(by_val) {
                Some(RObject::String(values)) if !values.is_empty() => {
                    Some(interner.string_text(values[0]).to_string())
                }
                _ => None,
            };
            if let Some(spec) = spec {
                // seq.POSIXt begins with as.POSIXct on both endpoints. The
                // classed-list POSIXlt shape cannot participate in numeric
                // stepping directly, so convert it before entering the shared
                // fixed/civil calendar rules.
                let seq_from = if is_posixlt_classed(heap, interner, from) {
                    posixlt_as_posixct_for_seq(heap, interner, from)?.unwrap_or(from)
                } else {
                    from
                };
                let seq_to = match lookup("to", 1) {
                    Some(endpoint) if is_posixlt_classed(heap, interner, endpoint) => {
                        posixlt_as_posixct_for_seq(heap, interner, endpoint)?.or(Some(endpoint))
                    }
                    other => other,
                };
                if is_date_classed(heap, interner, seq_from)
                    || is_posixct_classed(heap, interner, seq_from)
                {
                    return seq_datetime(heap, interner, seq_from, seq_to, &spec, length_out_value);
                }
            }
        }
    }
    let to_opt = lookup("to", 1);
    let by_opt = lookup("by", 2);
    let along_with = lookup("along.with", 4);
    if let Some(by_val) = by_opt
        && value_len(heap, by_val) != 1
    {
        return Err(EvalError::Condition("'by' must be of length 1".to_string()).into());
    }
    let is_logint = |id| {
        matches!(
            heap.object(id),
            Some(RObject::Integer(_) | RObject::Logical(_))
        ) && get_attrib(heap, interner, id, "class").is_none()
    };
    let (length_out, length_out_is_int) = match length_out_value {
        Some(lo) => {
            if value_len(heap, lo) != 1 {
                return Err(
                    EvalError::Condition("'length.out' must be of length 1".to_string()).into(),
                );
            }
            let n = first_real(heap, lo).map_err(RSignal::from)?;
            if !n.is_finite() || n < 0.0 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            let is_int = is_logint(lo);
            (Some(n.ceil() as usize), is_int)
        }
        None => match along_with {
            Some(aw) => (Some(value_len(heap, aw)), true),
            None => (None, false),
        },
    };
    let in_i32 = |v: f64| v.fract() == 0.0 && v >= (i32::MIN + 1) as f64 && v <= i32::MAX as f64;
    // The default 'from' is a double. Supplying a step and a length
    // therefore uses 1 + (0L:(n-1L)) * by, even for integer steps.
    if let Some(n) = length_out {
        if n == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        if from_opt.is_none() && to_opt.is_none() && by_opt.is_none() {
            let last = i32::try_from(n)
                .map_err(|_| EvalError::TypeError("result would be too long a vector"))?;
            let sequence = r_core::altrep::CompactSeq::int_range(1, last)
                .ok_or(EvalError::TypeError("result would be too long a vector"))?;
            return heap.alloc_integer_sequence(sequence).map_err(RSignal::from);
        }
        let bytes = if [from_opt, to_opt, by_opt]
            .into_iter()
            .flatten()
            .any(|v| matches!(heap.object(v), Some(RObject::Complex(_))))
        {
            size_of::<r_core::object::RComplex>()
        } else {
            size_of::<f64>()
        };
        heap.check_allocation(n, bytes)?;
        if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
            return Err(EvalError::TypeError("allocation is too large").into());
        }
        if from_opt.is_none()
            && to_opt.is_none()
            && let Some(by) = by_opt
            && !matches!(heap.object(by), Some(RObject::Complex(_)))
        {
            if matches!(heap.object(by), Some(RObject::Integer(v) | RObject::Logical(v)) if v[0] == r_core::object::NA_INTEGER)
            {
                return Ok(heap.alloc(RObject::Real(vec![
                    f64::from_bits(
                        r_core::object::NA_REAL_BITS
                    );
                    n
                ])));
            }
            let step = first_real(heap, by)?;
            return Ok(heap.alloc(RObject::Real(
                (0..n).map(|i| 1.0 + i as f64 * step).collect(),
            )));
        }
    } else if from_opt.is_none() && to_opt.is_none() {
        return Ok(heap.alloc(RObject::Integer(vec![1])));
    }
    if let Some(from) = from_opt
        && to_opt.is_none()
    {
        let len = value_len(heap, from);
        if by_opt.is_none() && length_out.is_none() {
            // GNU's seq.default single-argument rule: a numeric scalar
            // must be finite and answers 1L:from (so seq(0) is c(1L, 0L)
            // and seq(-2) counts down); anything else answers seq_len of
            // its length.
            let numeric_scalar = len == 1
                && matches!(
                    heap.object(from),
                    Some(RObject::Integer(_) | RObject::Real(_))
                )
                && get_attrib(heap, interner, from, "class").is_none();
            if numeric_scalar {
                let to = first_real(heap, from).unwrap_or(f64::NAN);
                if !to.is_finite() {
                    return Err(EvalError::TypeError("'from' must be a finite number").into());
                }
                return seq_colon(heap, 1.0, to);
            }
            let n = len as i32;
            if n < 1 {
                return Ok(heap.alloc(RObject::Integer(Vec::new())));
            }
            let out: Vec<i32> = (1..=n).collect();
            return Ok(heap.alloc(RObject::Integer(out)));
        }
        if len != 1 {
            return Err(EvalError::Condition("'from' must be of length 1".to_string()).into());
        }
        let from_v = first_real(heap, from).map_err(RSignal::from)?;
        if let Some(n) = length_out {
            if n == 0 {
                return Ok(heap.alloc(RObject::Integer(Vec::new())));
            }
            let by_v = match by_opt {
                Some(b) => first_real(heap, b).map_err(RSignal::from)?,
                None => 1.0,
            };
            let out: Vec<f64> = (0..n).map(|i| from_v + i as f64 * by_v).collect();
            let from_is_int = is_logint(from);
            let by_is_int = by_opt.map_or(length_out_is_int, is_logint);
            if from_is_int && by_is_int && out.iter().all(|v| in_i32(*v)) {
                let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
                return Ok(heap.alloc(RObject::Integer(ints)));
            }
            return Ok(heap.alloc(RObject::Real(out)));
        }
    }
    if from_opt.is_none()
        && let Some(to) = to_opt
        && let Some(n) = length_out
    {
        if n == 0 {
            return Ok(heap.alloc(RObject::Integer(Vec::new())));
        }
        let to_v = first_real(heap, to).map_err(RSignal::from)?;
        let by_v = match by_opt {
            Some(b) => first_real(heap, b).map_err(RSignal::from)?,
            None => 1.0,
        };
        let from_v = to_v - (n - 1) as f64 * by_v;
        let mut out: Vec<f64> = (0..n).map(|i| from_v + i as f64 * by_v).collect();
        if let Some(last) = out.last_mut() {
            *last = to_v;
        }
        let to_is_int = is_logint(to);
        let by_is_int = by_opt.map_or(length_out_is_int, is_logint);
        if to_is_int && by_is_int && out.iter().all(|v| in_i32(*v)) {
            let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
            return Ok(heap.alloc(RObject::Integer(ints)));
        }
        return Ok(heap.alloc(RObject::Real(out)));
    }
    // GNU seq.default handles complex endpoints when length.out / along.with
    // (or by) is supplied by interpolating real and imaginary parts linearly.
    let any_complex = [from_opt, to_opt, by_opt]
        .into_iter()
        .flatten()
        .any(|v| matches!(heap.object(v), Some(RObject::Complex(_))));
    if any_complex {
        let to_cplx = |v: ValueId| -> Result<r_core::object::RComplex, RSignal> {
            match heap.object(v) {
                Some(RObject::Complex(vals)) if !vals.is_empty() => Ok(vals[0]),
                _ => Ok(r_core::object::RComplex {
                    r: first_real(heap, v).map_err(RSignal::from)?,
                    i: 0.0,
                }),
            }
        };
        let z_from = match from_opt {
            Some(f) => to_cplx(f)?,
            None => r_core::object::RComplex { r: 1.0, i: 0.0 },
        };
        if let Some(n) = length_out {
            if n == 0 {
                return Ok(heap.alloc(RObject::Complex(Vec::new())));
            }
            if n == 1 {
                return Ok(heap.alloc(RObject::Complex(vec![z_from])));
            }
            let out = if let Some(to_val) = to_opt {
                let z_to = to_cplx(to_val)?;
                let mut v: Vec<r_core::object::RComplex> = (0..n)
                    .map(|k| {
                        let t = k as f64 / (n - 1) as f64;
                        r_core::object::RComplex {
                            r: z_from.r + t * (z_to.r - z_from.r),
                            i: z_from.i + t * (z_to.i - z_from.i),
                        }
                    })
                    .collect();
                if let Some(last) = v.last_mut() {
                    *last = z_to;
                }
                v
            } else {
                let z_by = match by_opt {
                    Some(b) => to_cplx(b)?,
                    None => r_core::object::RComplex { r: 1.0, i: 0.0 },
                };
                (0..n)
                    .map(|k| r_core::object::RComplex {
                        r: z_from.r + k as f64 * z_by.r,
                        i: z_from.i + k as f64 * z_by.i,
                    })
                    .collect()
            };
            return Ok(heap.alloc(RObject::Complex(out)));
        }
    }
    let from_v = match from_opt {
        Some(from) => first_real(heap, from).map_err(RSignal::from)?,
        None => 1.0,
    };
    let to_v = match to_opt {
        Some(to) => first_real(heap, to).map_err(RSignal::from)?,
        None => 1.0,
    };
    if !from_v.is_finite() {
        return Err(EvalError::Condition("'from' must be a finite number".to_string()).into());
    }
    if !to_v.is_finite() {
        return Err(EvalError::Condition("'to' must be a finite number".to_string()).into());
    }
    let by_v = match lookup("by", 2) {
        Some(by) => first_real(heap, by).map_err(RSignal::from)?,
        None => match length_out {
            // GNU exactly: length.out interpolates the inclusive endpoints,
            // the step derived so the final point lands on `to`.
            Some(n) if n > 1 => (to_v - from_v) / (n - 1) as f64,
            Some(_) => 1.0,
            None => {
                if to_v < from_v {
                    -1.0
                } else {
                    1.0
                }
            }
        },
    };
    let interpolation = length_out.is_some() && lookup("by", 2).is_none();
    if by_v == 0.0 && !interpolation && to_v != from_v {
        return Err(EvalError::Condition("invalid '(to - from)/by'".to_string()).into());
    }
    let mut out: Vec<f64> = Vec::new();
    if let Some(n) = length_out.filter(|_| lookup("by", 2).is_none()) {
        out.reserve_exact(n);
        // GNU seq.default keeps both endpoints verbatim. When the span
        // overflows, divide the endpoints before taking their difference.
        if n > 0 {
            out.push(from_v);
        }
        if n > 2 {
            if by_v.is_finite() {
                out.extend((1..n - 1).map(|i| from_v + i as f64 * by_v));
            } else {
                let first = from_v / 4.0;
                let step = (to_v / 4.0 - first) / (n - 1) as f64;
                out.extend((1..n - 1).map(|i| (first + i as f64 * step) * 4.0));
            }
        }
        if n > 1 {
            out.push(to_v);
        }
    } else {
        // GNU seq.default's by-stepping arrangement: the number of steps is
        // derived once from the endpoint distance, then every point is
        // computed by multiplication rather than cumulative addition. This
        // avoids the drift that made seq(0, 1, by=.1)[11] differ from 1.
        let del = to_v - from_v;
        let finite_del = del.is_finite();
        let n = if by_v == 0.0 && del == 0.0 {
            0.0
        } else if finite_del {
            del / by_v
        } else {
            to_v / by_v - from_v / by_v
        };
        if !n.is_finite() {
            return Err(EvalError::Condition("invalid '(to - from)/by'".to_string()).into());
        }
        if n < 0.0 {
            return Err(EvalError::Condition("wrong sign in 'by' argument".to_string()).into());
        }
        if n > i32::MAX as f64 {
            return Err(EvalError::Condition("'by' argument is much too small".to_string()).into());
        }
        if finite_del && del.abs() / to_v.abs().max(from_v.abs()) < 100.0 * f64::EPSILON {
            out.push(from_v);
        } else {
            let steps = (n + 1e-10).floor() as usize;
            heap.check_allocation(steps + 1, size_of::<f64>())?;
            if steps + 1 > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<f64>() {
                return Err(EvalError::TypeError("allocation is too large").into());
            }
            out.reserve_exact(steps + 1);
            for i in 0..=steps {
                let scaled = i as f64;
                let x = if finite_del {
                    from_v + scaled * by_v
                } else {
                    (from_v / 4.0 + scaled * (by_v / 4.0)) * 4.0
                };
                out.push(if by_v > 0.0 { x.min(to_v) } else { x.max(to_v) });
            }
        }
    }
    // seq.default concatenates short endpoints. Longer interpolations
    // use integer cumsum only with an integer count and exact step.
    let whole = if interpolation {
        from_opt.is_some_and(is_logint)
            && ((out.len() > 2 && from_v == to_v)
                || (to_opt.is_some_and(is_logint)
                    && (out.len() <= 2 || (length_out_is_int && in_i32(by_v)))))
    } else {
        in_i32(from_v) && in_i32(by_v) && out.iter().all(|v| in_i32(*v))
    };
    if whole {
        let ints: Vec<i32> = out.iter().map(|v| *v as i32).collect();
        return Ok(heap.alloc(RObject::Integer(ints)));
    }
    Ok(heap.alloc(RObject::Real(out)))
}
