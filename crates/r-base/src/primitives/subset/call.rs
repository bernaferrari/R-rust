use super::super::*;

/// `x[i]` — subsetting with GNU indexing semantics for the atomic vector
/// types in the migration slice. Positive integer indices are 1-based;
/// out-of-range positive indices and NA indices yield NA elements.
/// Negative indices exclude. Logical indices recycle across the vector.
/// Zero indices drop out. Real indices truncate toward zero, exactly GNU.
/// The pre-forced promise caches the object's single evaluation so the
/// dispatch probe, method invocation and fallback extraction never
/// re-evaluate it.
pub(in crate::primitives) fn prepare_first_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(ValueId, ValueId), RSignal> {
    let Some((expr, cdr, tag)) = pairlist_parts(heap, args) else {
        return Err(EvalError::TypeError("missing object to subset").into());
    };
    let v = eval(heap, interner, expr, caller_env)?;
    let source = force_if_promise(heap, interner, v)?;
    let forced = heap.alloc(RObject::Promise {
        expr,
        env: caller_env,
        value: source,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr,
        tag,
    });
    Ok((source, args))
}

/// The `[` argument tuple after GNU's control-argument extraction:
/// the object cell, the dimensional subscripts with the first tagged
/// `drop` argument removed, and the drop flag NA-ing back to TRUE exactly
/// as ExtractDropArg arranges.
pub(super) struct PreparedSubsetCall {
    pub(super) subscripts: Vec<ValueId>,
    pub(super) drop: bool,
    pub(super) drop_supplied: bool,
}

fn subset_drop_truth(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(1) != 0,
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(1) != 0,
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(1.0) != 0.0,
        Some(RObject::String(values)) => {
            let text = values
                .first()
                .map(|v| interner.string_text(*v))
                .unwrap_or("");
            if text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("t") {
                true
            } else if text.eq_ignore_ascii_case("false") || text.eq_ignore_ascii_case("f") {
                false
            } else {
                // asLogical answers NA for other strings; ExtractDropArg
                // immediately coerces that NA back to TRUE.
                true
            }
        }
        _ => true,
    }
}

pub(in crate::primitives) fn is_missing_arg(
    heap: &Heap,
    interner: &SymbolInterner,
    id: ValueId,
) -> bool {
    id == ValueId::MISSING
        || matches!(
            heap.object(id),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
        )
}

/// Mirror GNU `evalListKeepMissing` / `R_isMissing`: a subscript expression
/// is missing if it is `R_MissingArg` syntactically or if it is a symbol
/// resolving (directly or through unforced promises) to a non-active binding
/// whose value is `R_MissingArg`.
pub(super) fn is_missing_arg_in_env(
    heap: &Heap,
    interner: &SymbolInterner,
    id: ValueId,
    caller_env: ValueId,
) -> bool {
    let mut expr = id;
    let mut env_id = caller_env;
    let mut seen = std::collections::HashSet::new();
    loop {
        if is_missing_arg(heap, interner, expr) {
            return true;
        }
        let Some(RObject::Symbol { name, .. }) = heap.object(expr) else {
            return false;
        };
        let sym = *name;
        if !seen.insert((env_id, sym)) {
            return false;
        }
        let Some((_, binding)) = r_core::env::lookup(heap, env_id, sym) else {
            return false;
        };
        if binding.active {
            return false;
        }
        let val = binding.value;
        if is_missing_arg(heap, interner, val) {
            return true;
        }
        if let Some(RObject::Promise {
            expr: pexpr,
            env: penv,
            value: ValueId::UNBOUND,
        }) = heap.object(val)
        {
            expr = *pexpr;
            env_id = *penv;
            continue;
        }
        return false;
    }
}

pub(super) fn prepare_subset_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<PreparedSubsetCall, RSignal> {
    let mut object = ValueId::MISSING;
    let mut subscripts = Vec::new();
    let mut drop = true;
    let mut drop_seen = false;
    let mut cursor = args;
    let mut is_first = true;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        let tag_is_drop = matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "drop");
        if is_first {
            object = car;
            is_first = false;
        } else if tag_is_drop && !drop_seen {
            drop_seen = true;
            if !is_missing_arg(heap, interner, car) {
                let value = eval(heap, interner, car, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                drop = subset_drop_truth(heap, interner, value);
            }
        } else {
            subscripts.push(if is_missing_arg_in_env(heap, interner, car, caller_env) {
                ValueId::MISSING
            } else {
                car
            });
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if object == ValueId::MISSING {
        return Err(EvalError::TypeError("missing object to subset").into());
    }
    let _ = object;
    Ok(PreparedSubsetCall {
        subscripts,
        drop,
        drop_supplied: drop_seen,
    })
}

pub fn extract_s3_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    args: ValueId,
    caller_env: ValueId,
    prefix: &str,
) -> Result<Option<ValueId>, RSignal> {
    let class_attr = match get_attrib(heap, interner, source, "class") {
        Some(v) => v,
        None => return Ok(None),
    };
    let classes = string_vec(heap, interner, class_attr);
    // GNU's primitive method lookup exactly — the internal generic's
    // methods table answers the registered-but-unexported methods the
    // caller-chain walk cannot reach, exactly as R_findMethod's fallback
    // arranges for `[` and `[[` on namespace-registered classes such as
    // stats' `[.terms`.
    for (index, cls) in classes.iter().enumerate() {
        let name = format!("{prefix}{cls}");
        let sym = interner.intern_symbol(&name);
        let selected = dispatch::resolve_s3_method(heap, interner, caller_env, sym)?;
        if let Some((method, _)) = selected
            && matches!(heap.object(method), Some(RObject::Closure { .. }))
        {
            // GNU's primitive-method dispatch exactly: `[` and `[[`
            // are internal generics, so the selected method runs with
            // the same dispatch state UseMethod would have pushed —
            // the generic's own name, not the `[.` method-lookup
            // prefix, and the class suffixes still available to a
            // nested NextMethod walk.
            let generic = prefix.strip_suffix('.').unwrap_or(prefix).to_string();
            let remaining = classes[index + 1..].to_vec();
            heap.eval.s3_dispatch.push((generic, source, remaining));
            let result =
                dispatch::apply_primitive_method(heap, interner, method, args, caller_env, sym);
            heap.eval.s3_dispatch.pop();
            return result.map(Some);
        }
    }
    Ok(None)
}

// Integer sequences support scalar reads. A dense copy would prevent
// extracting even a single element from a long vector.
pub(super) fn index_source(heap: &mut Heap, source: ValueId) -> EvalResult {
    if matches!(heap.object(source), Some(RObject::Altrep(provider)) if provider.compact_integer_sequence().is_some())
    {
        Ok(source)
    } else {
        materialize_operand(heap, source)
    }
}

pub(super) fn compact_subset(heap: &mut Heap, source: ValueId, index: ValueId) -> EvalResult {
    let Some(RObject::Altrep(provider)) = heap.object(source) else {
        return Err(EvalError::TypeError("invalid ALTREP representation").into());
    };
    let Some(seq) = provider.compact_integer_sequence() else {
        return Err(EvalError::TypeError("invalid ALTREP representation").into());
    };
    let n = provider.len();
    let take = |i: usize| provider.elt_int(i).unwrap_or(r_core::object::NA_INTEGER);
    let check = |size: usize| -> Result<(), EvalError> {
        heap.check_allocation(size, size_of::<i32>())?;
        if size > (1 << 30) / size_of::<i32>() {
            return Err(EvalError::TypeError("allocation is too large"));
        }
        Ok(())
    };
    let out = match heap.object(index) {
        _ if index == ValueId::NIL => Vec::new(),
        Some(RObject::Logical(flags)) => {
            if flags.is_empty() || flags.iter().all(|&f| f == 0) {
                Vec::new()
            } else if flags.len() <= n && flags.iter().all(|&f| f == 1) {
                return Ok(source);
            } else {
                let extent = n.max(flags.len());
                let count = (extent / flags.len()) * flags.iter().filter(|&&f| f != 0).count()
                    + flags[..extent % flags.len()]
                        .iter()
                        .filter(|&&f| f != 0)
                        .count();
                check(count)?;
                let mut out = Vec::with_capacity(count);
                for start in (0..extent).step_by(flags.len()) {
                    for (offset, &flag) in flags.iter().take(extent - start).enumerate() {
                        if flag != 0 {
                            out.push(if flag == 1 {
                                take(start + offset)
                            } else {
                                r_core::object::NA_INTEGER
                            });
                        }
                    }
                }
                out
            }
        }
        Some(RObject::String(names)) => {
            check(names.len())?;
            vec![r_core::object::NA_INTEGER; names.len()]
        }
        Some(RObject::Integer(_) | RObject::Real(_)) => {
            let count = vector_length(heap, index).unwrap_or(0);
            check(count)?;
            heap.check_allocation(count, size_of::<usize>())?;
            let mut positives = Vec::new();
            let mut excluded = Vec::new();
            let mut negative = false;
            for k in 0..count {
                let pos = match heap.object(index) {
                    Some(RObject::Integer(v)) if v[k] != r_core::object::NA_INTEGER => {
                        f64::from(v[k])
                    }
                    Some(RObject::Real(v)) => v[k].trunc(),
                    _ => f64::NAN,
                };
                if !pos.is_finite() {
                    positives.push(r_core::object::NA_INTEGER);
                } else if pos < 0.0 {
                    negative = true;
                    if -pos <= n as f64 {
                        excluded.push((-pos) as usize - 1);
                    }
                } else if pos > 0.0 {
                    positives.push(take(pos as usize - 1));
                }
            }
            if !negative {
                positives
            } else {
                if !positives.is_empty() {
                    return Err(EvalError::Condition(
                        "only 0's may be mixed with negative subscripts".into(),
                    )
                    .into());
                }
                excluded.sort_unstable();
                excluded.dedup();
                let len = n - excluded.len();
                let start = excluded
                    .iter()
                    .enumerate()
                    .take_while(|(i, p)| *i == **p)
                    .count();
                if excluded.get(start).is_none_or(|&p| p == start + len) && len > 0 {
                    let range = r_core::altrep::CompactSeq::new(len, take(start), seq.increment())
                        .ok_or(EvalError::TypeError("invalid ALTREP representation"))?;
                    return Ok(heap.alloc(RObject::Altrep(std::rc::Rc::new(range))));
                }
                check(len)?;
                let mut out = Vec::with_capacity(len);
                let mut from = 0;
                for until in excluded {
                    out.extend((from..until).map(take));
                    from = until + 1;
                }
                out.extend((from..n).map(take));
                out
            }
        }
        _ => return Err(EvalError::TypeError("unsupported subscript type").into()),
    };
    Ok(heap.alloc(RObject::Integer(out)))
}
