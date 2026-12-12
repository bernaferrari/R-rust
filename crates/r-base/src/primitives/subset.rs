use super::*;

/// `x[i]` — subsetting with GNU indexing semantics for the atomic vector
/// types in the migration slice. Positive integer indices are 1-based;
/// out-of-range positive indices and NA indices yield NA elements.
/// Negative indices exclude. Logical indices recycle across the vector.
/// Zero indices drop out. Real indices truncate toward zero, exactly GNU.
/// The pre-forced promise caches the object's single evaluation so the
/// dispatch probe, method invocation and fallback extraction never
/// re-evaluate it.
pub(super) fn prepare_first_operand(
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

/// The `[` argument lattice after GNU's control-argument extraction:
/// the object cell, the dimensional subscripts with the first tagged
/// `drop` argument removed, and the drop flag NA-ing back to TRUE exactly
/// as ExtractDropArg arranges.
struct PreparedSubsetCall {
    subscripts: Vec<ValueId>,
    drop: bool,
    drop_supplied: bool,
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

pub(super) fn is_missing_arg(heap: &Heap, interner: &SymbolInterner, id: ValueId) -> bool {
    id == ValueId::MISSING
        || matches!(
            heap.object(id),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
        )
}

fn prepare_subset_call(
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
    for position in 0..100_000 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        let tag_is_drop = matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "drop");
        if position == 0 {
            object = car;
        } else if tag_is_drop && !drop_seen {
            drop_seen = true;
            if !is_missing_arg(heap, interner, car) {
                let value = eval(heap, interner, car, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                drop = subset_drop_truth(heap, interner, value);
            }
        } else {
            subscripts.push(if is_missing_arg(heap, interner, car) {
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
fn index_source(heap: &mut Heap, source: ValueId) -> EvalResult {
    if matches!(heap.object(source), Some(RObject::Altrep(provider)) if provider.compact_integer_sequence().is_some())
    {
        Ok(source)
    } else {
        materialize_operand(heap, source)
    }
}

fn compact_subset(heap: &mut Heap, source: ValueId, index: ValueId) -> EvalResult {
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

pub fn subset_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    dispatch: bool,
) -> EvalResult {
    // GNU's internal genericity exactly — classed objects dispatch their
    // `[.class` method before any subscript evaluation, the object itself
    // pre-forced once so dispatch, method invocation and fallback share the
    // same cached evaluation.
    let (prepared_source, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    if dispatch
        && let Some(result) =
            s4::dispatch_primitive(heap, interner, SUBSET, prepared_source, args, caller_env)?
    {
        return Ok(result);
    }
    if heap.is_dots(prepared_source) {
        return Err(EvalError::TypeError("object of type '...' is not subsettable").into());
    }
    let raw_count = raw_args(heap, args).len();
    if dispatch
        && raw_count >= 2
        && let Some(dispatched) =
            extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[.")?
    {
        return Ok(dispatched);
    }

    // .subset bypasses the data.frame method and indexes the underlying
    // list. Unknown columns are NULL with NA names, which the method uses
    // to diagnose the original call or to drop a single column.
    let prepared_source =
        if !dispatch && data_frame_shape(heap, interner, prepared_source).is_some() {
            copy_with_attrib(heap, interner, prepared_source, "class", ValueId::NIL)?
        } else {
            prepared_source
        };
    let prepared_source = roots.protect(
        if heap
            .get(prepared_source)
            .is_some_and(|slot| slot.attrib == ValueId::NIL)
        {
            index_source(heap, prepared_source)?
        } else {
            materialize_operand(heap, prepared_source)?
        },
    );
    let prepared = prepare_subset_call(heap, interner, args, caller_env)?;
    if prepared.subscripts.len() >= 2 {
        return multi_subscript_subset(
            heap,
            interner,
            prepared_source,
            &prepared.subscripts,
            prepared.drop,
            caller_env,
        );
    }

    // Zero or one subscript is GNU's vector path. A missing subscript
    // duplicates the object; otherwise the linear extraction lattice
    // handles positional, negative, logical, character and matrix-index
    // forms exactly as VectorSubset arranges.
    let mut result = match prepared.subscripts.first().copied() {
        None | Some(ValueId::MISSING) => prepared_source,
        Some(raw_index) => {
            let index = eval(heap, interner, raw_index, caller_env)?;
            let index = force_if_promise(heap, interner, index)?;
            let index = materialize_operand(heap, index)?;
            if matches!(heap.object(prepared_source), Some(RObject::Altrep(_))) {
                compact_subset(heap, prepared_source, index)?
            } else {
                subset_impl(heap, interner, prepared_source, index)?
            }
        }
    };

    // One-dimensional arrays are the lone vector-path shape exception:
    // multi-element results (and every drop=FALSE result) reinstate their
    // dim and dimnames, with the extracted vector names moving back into
    // the sole dimnames margin exactly as GNU's do_subset_dflt arranges.
    if let Some(source_dim) = get_attrib(heap, interner, prepared_source, "dim")
        && dim_vector_usize(heap, source_dim).len() == 1
    {
        let result_len = vector_length(heap, result).unwrap_or(0);
        if !prepared.drop || result_len > 1 {
            // GNU's getAttrib(x, R_NamesSymbol) treats a one-dimensional
            // array's first dimnames entry as its names vector even though
            // no literal names attribute exists in the chain.
            let extracted_names = get_attrib(heap, interner, result, "names")
                .or_else(|| {
                    let dimnames = get_attrib(heap, interner, result, "dimnames")?;
                    dimnames_vector_parts(heap, dimnames)
                        .first()
                        .copied()
                        .filter(|part| *part != ValueId::NIL)
                })
                .unwrap_or(ValueId::NIL);
            let mut new_dim = heap.alloc(RObject::Integer(vec![result_len as i32]));
            new_dim = copy_dim_vector_names(heap, interner, source_dim, new_dim, None)?;
            result =
                copy_with_attrib(heap, interner, result, "dim", new_dim).map_err(RSignal::from)?;
            if let Some(source_dimnames) = get_attrib(heap, interner, prepared_source, "dimnames") {
                let source_parts = dimnames_vector_parts(heap, source_dimnames);
                if !source_parts.is_empty() {
                    let mut parts = source_parts.clone();
                    parts[0] = extracted_names;
                    let mut new_dimnames = heap.alloc(RObject::List(parts));
                    if let Some(names) = get_attrib(heap, interner, source_dimnames, "names") {
                        new_dimnames =
                            copy_with_attrib(heap, interner, new_dimnames, "names", names)
                                .map_err(RSignal::from)?;
                    }
                    result = copy_with_attrib(heap, interner, result, "dimnames", new_dimnames)
                        .map_err(RSignal::from)?;
                    result = copy_with_attrib(heap, interner, result, "names", ValueId::NIL)
                        .map_err(RSignal::from)?;
                }
            }
        }
    }

    // GNU's default vector subset transfers only names and srcrefs; class
    // does not ride ordinary extraction. The migration slice still owns the
    // factor method's native fallback (GNU keeps it in the `[.factor`
    // closure): contrasts, levels and class ride that subset, and an explicit
    // drop=TRUE re-factors away unused levels.
    if result != ValueId::NIL && is_factor(heap, interner, prepared_source) {
        result = finish_factor_extraction(heap, interner, prepared_source, result)?;
        if prepared.drop_supplied
            && prepared.drop
            && get_attrib(heap, interner, prepared_source, "dim").is_none()
        {
            return droplevels_impl(heap, interner, result);
        }
    }
    Ok(result)
}

/// GNU's integer array-margin subscript lattice: zeroes drop, all-negative
/// selections complement, positive out-of-range is an error (unlike the
/// stretching one-dimensional vector path), and NA may never mix with
/// negatives.
fn array_integer_positions(values: &[i32], extent: usize) -> Result<Vec<usize>, RSignal> {
    let mut has_na = false;
    let mut has_negative = false;
    let mut max_positive = 0i32;
    for &value in values {
        if value == r_core::object::NA_INTEGER {
            has_na = true;
        } else if value < 0 {
            has_negative = true;
        } else if value > max_positive {
            max_positive = value;
        }
    }
    if max_positive as usize > extent {
        return Err(EvalError::TypeError("subscript out of bounds").into());
    }
    if has_negative {
        if max_positive != 0 || has_na {
            return Err(EvalError::Condition(
                "only 0's may be mixed with negative subscripts".to_string(),
            )
            .into());
        }
        let mut excluded = vec![false; extent];
        for &value in values {
            if value < 0 && value != r_core::object::NA_INTEGER {
                let position = (-value - 1) as usize;
                if position < extent {
                    excluded[position] = true;
                }
            }
        }
        return Ok((0..extent)
            .filter(|position| !excluded[*position])
            .collect());
    }
    Ok(values
        .iter()
        .filter_map(|&value| {
            if value == 0 {
                None
            } else if value == r_core::object::NA_INTEGER {
                Some(usize::MAX)
            } else {
                Some((value - 1) as usize)
            }
        })
        .collect())
}

/// Logical array margins recycle to the extent but never stretch it —
/// GNU's `(subscript) logical subscript too long` boundary exactly.
fn array_logical_positions(values: &[i32], extent: usize) -> Result<Vec<usize>, RSignal> {
    if values.len() > extent {
        return Err(
            EvalError::Condition("(subscript) logical subscript too long".to_string()).into(),
        );
    }
    if values.is_empty() {
        return Ok(Vec::new());
    }
    let mut positions = Vec::new();
    for index in 0..extent {
        let flag = values[index % values.len()];
        if flag == r_core::object::NA_INTEGER {
            positions.push(usize::MAX);
        } else if flag != 0 {
            positions.push(index);
        }
    }
    Ok(positions)
}

/// Evaluate one array-margin subscript into zero-based positions, with
/// `usize::MAX` carrying the NA-element sentinel exactly as the vector
/// extraction lattice already arranges.
fn array_margin_positions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: ValueId,
    extent: usize,
    dimnames_present: bool,
    margin_names: Option<&[String]>,
    caller_env: ValueId,
) -> Result<Vec<usize>, RSignal> {
    if raw == ValueId::MISSING {
        return Ok((0..extent).collect());
    }
    let evaluated = eval(heap, interner, raw, caller_env)?;
    let evaluated = force_if_promise(heap, interner, evaluated)?;
    let evaluated = materialize_operand(heap, evaluated)?;
    if evaluated == ValueId::NIL || matches!(heap.object(evaluated), Some(RObject::Nil)) {
        return Ok(Vec::new());
    }
    match heap.object(evaluated) {
        Some(RObject::Integer(values)) => array_integer_positions(values, extent),
        Some(RObject::Real(values)) => {
            // GNU coerces the real margin to integer before the integer
            // lattice — truncation toward zero, non-finite values NA.
            let ints: Vec<i32> = values
                .iter()
                .map(|value| {
                    if !value.is_finite() || *value > i32::MAX as f64 || *value < i32::MIN as f64 {
                        r_core::object::NA_INTEGER
                    } else {
                        value.trunc() as i32
                    }
                })
                .collect();
            array_integer_positions(&ints, extent)
        }
        Some(RObject::Logical(values)) => array_logical_positions(values, extent),
        Some(RObject::String(values)) => {
            if !dimnames_present {
                return Err(
                    EvalError::Condition("no 'dimnames' attribute for array".to_string()).into(),
                );
            }
            let names = margin_names.unwrap_or(&[]);
            let mut positions = Vec::with_capacity(values.len());
            for value in values {
                let text = interner.string_text(*value).to_string();
                if text == "\0NA" || text.is_empty() {
                    return Err(EvalError::TypeError("subscript out of bounds").into());
                }
                match names
                    .iter()
                    .position(|name| !name.is_empty() && name == &text)
                {
                    Some(position) => positions.push(position),
                    None => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            }
            Ok(positions)
        }
        _ => Err(EvalError::Condition("invalid subscript type".to_string()).into()),
    }
}

fn dim_vector_usize(heap: &Heap, dim: ValueId) -> Vec<usize> {
    match heap.object(dim) {
        Some(RObject::Integer(values)) => values
            .iter()
            .map(|value| (*value).max(0) as usize)
            .collect(),
        Some(RObject::Real(values)) => values
            .iter()
            .map(|value| (*value as i64).max(0) as usize)
            .collect(),
        _ => Vec::new(),
    }
}

fn dimnames_vector_parts(heap: &Heap, dimnames: ValueId) -> Vec<ValueId> {
    if dimnames == ValueId::NIL {
        return Vec::new();
    }
    match heap.object(dimnames) {
        Some(RObject::List(parts)) => parts.clone(),
        _ => Vec::new(),
    }
}

fn strings_of_part(heap: &Heap, interner: &SymbolInterner, part: ValueId) -> Option<Vec<String>> {
    if part == ValueId::NIL {
        return None;
    }
    match heap.object(part) {
        Some(RObject::String(_)) => Some(string_vec(heap, interner, part)),
        _ => None,
    }
}

/// Carry the names attribute of a dim vector across reconstruction. The
/// retained lattice indexes original margin positions; `None` means the
/// undropped vector copies the attribute object unchanged.
fn copy_dim_vector_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source_dim: ValueId,
    target_dim: ValueId,
    retained: Option<&[usize]>,
) -> Result<ValueId, RSignal> {
    let Some(names) = get_attrib(heap, interner, source_dim, "names") else {
        return Ok(target_dim);
    };
    let names = match retained {
        None => names,
        Some(indices) => {
            let source = string_vec(heap, interner, names);
            let selected: Vec<r_core::intern::InternedStr> = indices
                .iter()
                .map(|index| {
                    interner.intern_string(source.get(*index).map(String::as_str).unwrap_or("\0NA"))
                })
                .collect();
            heap.alloc(RObject::String(selected))
        }
    };
    copy_with_attrib(heap, interner, target_dim, "names", names).map_err(RSignal::from)
}

/// Subset every margin of an array dimnames list, preserving the list's
/// own names exactly as GNU's ArraySubset attribute transfer arranges.
fn subset_array_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source_dimnames: ValueId,
    selections: &[Vec<usize>],
) -> Result<Option<ValueId>, RSignal> {
    if source_dimnames == ValueId::NIL {
        return Ok(None);
    }
    let source_parts = dimnames_vector_parts(heap, source_dimnames);
    if source_parts.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::with_capacity(selections.len());
    for (margin, positions) in selections.iter().enumerate() {
        let source_part = source_parts.get(margin).copied().unwrap_or(ValueId::NIL);
        let part = if positions.is_empty() || source_part == ValueId::NIL {
            ValueId::NIL
        } else {
            extract_elements(heap, interner, source_part, positions).map_err(RSignal::from)?
        };
        parts.push(part);
    }
    let list = heap.alloc(RObject::List(parts));
    if let Some(names) = get_attrib(heap, interner, source_dimnames, "names") {
        let named =
            copy_with_attrib(heap, interner, list, "names", names).map_err(RSignal::from)?;
        return Ok(Some(named));
    }
    Ok(Some(list))
}

fn dimnames_part(heap: &Heap, dimnames: ValueId, margin: usize) -> ValueId {
    dimnames_vector_parts(heap, dimnames)
        .get(margin)
        .copied()
        .unwrap_or(ValueId::NIL)
}

/// GNU's DropDims lattice over the freshly constructed array subset. The
/// `dimnames` argument is the already-subsetted dimnames list; retained
/// lower-dimensional arrays keep only non-unit margins, while vector
/// results receive the unambiguous retained margin names as `names`.
fn drop_array_dims(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    source_dim: ValueId,
    dims: &[usize],
    dimnames: ValueId,
) -> EvalResult {
    let retained: Vec<usize> = dims
        .iter()
        .enumerate()
        .filter_map(|(index, extent)| (*extent != 1).then_some(index))
        .collect();
    if retained.len() == dims.len() {
        return Ok(result);
    }
    if retained.len() <= 1 {
        let mut newnames = ValueId::NIL;
        if dimnames != ValueId::NIL {
            let result_len = vector_length(heap, result).unwrap_or(0);
            if result_len != 1 {
                if let Some(margin) = retained
                    .first()
                    .copied()
                    .or_else(|| dims.iter().position(|extent| *extent != 1))
                {
                    newnames = dimnames_part(heap, dimnames, margin);
                }
            } else {
                let parts = dimnames_vector_parts(heap, dimnames);
                let non_null: Vec<usize> = (0..dims.len())
                    .filter(|margin| {
                        parts.get(*margin).copied().unwrap_or(ValueId::NIL) != ValueId::NIL
                    })
                    .collect();
                if non_null.len() == 1 {
                    newnames = parts[non_null[0]];
                }
            }
        }
        let mut out =
            copy_with_attrib(heap, interner, result, "dim", ValueId::NIL).map_err(RSignal::from)?;
        out = copy_with_attrib(heap, interner, out, "dimnames", ValueId::NIL)
            .map_err(RSignal::from)?;
        out = copy_with_attrib(heap, interner, out, "names", newnames).map_err(RSignal::from)?;
        return Ok(out);
    }

    let new_dim_values: Vec<i32> = retained.iter().map(|index| dims[*index] as i32).collect();
    let mut new_dim = heap.alloc(RObject::Integer(new_dim_values));
    new_dim = copy_dim_vector_names(heap, interner, source_dim, new_dim, Some(&retained))?;
    let mut out = copy_with_attrib(heap, interner, result, "dimnames", ValueId::NIL)
        .map_err(RSignal::from)?;
    out = copy_with_attrib(heap, interner, out, "dim", new_dim).map_err(RSignal::from)?;

    if dimnames != ValueId::NIL {
        let parts = dimnames_vector_parts(heap, dimnames);
        let have_names = retained
            .iter()
            .any(|margin| parts.get(*margin).copied().unwrap_or(ValueId::NIL) != ValueId::NIL);
        if have_names {
            let new_parts: Vec<ValueId> = retained
                .iter()
                .map(|margin| parts.get(*margin).copied().unwrap_or(ValueId::NIL))
                .collect();
            let mut new_dimnames = heap.alloc(RObject::List(new_parts));
            if let Some(names) = get_attrib(heap, interner, dimnames, "names") {
                let source_names = string_vec(heap, interner, names);
                let selected: Vec<r_core::intern::InternedStr> = retained
                    .iter()
                    .map(|index| {
                        interner.intern_string(
                            source_names
                                .get(*index)
                                .map(String::as_str)
                                .unwrap_or("\0NA"),
                        )
                    })
                    .collect();
                let selected_names = heap.alloc(RObject::String(selected));
                new_dimnames =
                    copy_with_attrib(heap, interner, new_dimnames, "names", selected_names)
                        .map_err(RSignal::from)?;
            }
            out = copy_with_attrib(heap, interner, out, "dimnames", new_dimnames)
                .map_err(RSignal::from)?;
        }
    }
    Ok(out)
}

/// N-dimensional array subsetting exactly as GNU's ArraySubset shape:
/// per-margin integer/logical/character subscripts resolve independently,
/// extraction walks column-major, the full selected dim lattice is built
/// first, and DropDims runs only afterwards when `drop` is true.
fn array_subset_nd(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    subscripts: &[ValueId],
    drop: bool,
    caller_env: ValueId,
) -> EvalResult {
    let Some(source_dim) = get_attrib(heap, interner, object, "dim") else {
        return Err(EvalError::Condition("incorrect number of dimensions".to_string()).into());
    };
    let dims = dim_vector_usize(heap, source_dim);
    if dims.len() != subscripts.len() {
        return Err(EvalError::Condition("incorrect number of dimensions".to_string()).into());
    }
    let source_dimnames = get_attrib(heap, interner, object, "dimnames").unwrap_or(ValueId::NIL);
    let dimnames_parts = dimnames_vector_parts(heap, source_dimnames);
    let mut selections: Vec<Vec<usize>> = Vec::with_capacity(dims.len());
    for (margin, (raw, extent)) in subscripts.iter().zip(dims.iter()).enumerate() {
        let part = dimnames_parts.get(margin).copied().unwrap_or(ValueId::NIL);
        let names = strings_of_part(heap, interner, part);
        selections.push(array_margin_positions(
            heap,
            interner,
            *raw,
            *extent,
            source_dimnames != ValueId::NIL,
            names.as_deref(),
            caller_env,
        )?);
    }

    let result_len = selections
        .iter()
        .try_fold(1usize, |acc, selection| acc.checked_mul(selection.len()))
        .ok_or(EvalError::Condition("allocation is too large".to_string()))
        .map_err(RSignal::from)?;
    let mut positions = Vec::with_capacity(result_len);
    for flat in 0..result_len {
        let mut remainder = flat;
        let mut linear = 0usize;
        let mut stride = 1usize;
        let mut missing = false;
        for (margin, selection) in selections.iter().enumerate() {
            let len = selection.len();
            let width = len.max(1);
            let digit = remainder % width;
            remainder /= width;
            let position = selection.get(digit).copied().unwrap_or(usize::MAX);
            if position == usize::MAX || position >= dims[margin] {
                missing = true;
            } else {
                linear += position * stride;
            }
            stride = stride.saturating_mul(dims[margin]);
        }
        positions.push(if missing { usize::MAX } else { linear });
    }
    let extracted = extract_elements(heap, interner, object, &positions).map_err(RSignal::from)?;

    let dim_values: Vec<i32> = selections
        .iter()
        .map(|selection| selection.len() as i32)
        .collect();
    let mut new_dim = heap.alloc(RObject::Integer(dim_values));
    new_dim = copy_dim_vector_names(heap, interner, source_dim, new_dim, None)?;
    let mut result =
        copy_with_attrib(heap, interner, extracted, "dim", new_dim).map_err(RSignal::from)?;
    let mut subset_dimnames = ValueId::NIL;
    if let Some(dimnames) = subset_array_dimnames(heap, interner, source_dimnames, &selections)? {
        subset_dimnames = dimnames;
        result = copy_with_attrib(heap, interner, result, "dimnames", dimnames)
            .map_err(RSignal::from)?;
    }
    let result_dims: Vec<usize> = selections.iter().map(Vec::len).collect();
    if drop {
        return drop_array_dims(
            heap,
            interner,
            result,
            source_dim,
            &result_dims,
            subset_dimnames,
        );
    }
    Ok(result)
}

/// Multi-subscript entry lattice: data.frames retain their column-list
/// extraction semantics while true arrays route through GNU's dimensional
/// machinery. Dimensionless objects reject exactly as GNU's default path.
fn multi_subscript_subset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    subscripts: &[ValueId],
    drop: bool,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's NULL leniency exactly — subscripting the null object answers
    // NULL whatever the margins, the dimensional validation never applying.
    // The subscript expressions themselves still force strictly
    // left-to-right exactly as do_subset arranges, their errors and side
    // effects landing before the null result: NULL[stop("boom"), ] errors
    // rather than answering NULL.
    if object == ValueId::NIL || matches!(heap.object(object), Some(RObject::Nil)) {
        for subscript in subscripts {
            if *subscript != ValueId::MISSING {
                let evaluated = eval(heap, interner, *subscript, caller_env)?;
                force_if_promise(heap, interner, evaluated)?;
            }
        }
        return Ok(ValueId::NIL);
    }
    if data_frame_shape(heap, interner, object).is_some() {
        if subscripts.len() != 2 {
            return Err(EvalError::Condition("incorrect number of dimensions".to_string()).into());
        }
        let mut raw = vec![object, subscripts[0], subscripts[1]];
        if !drop {
            let false_value = heap.alloc(RObject::Logical(vec![0]));
            raw.push(false_value);
        }
        return data_frame_matrix_subset(heap, interner, object, raw, caller_env);
    }
    array_subset_nd(heap, interner, object, subscripts, drop, caller_env)
}

// A missing row produces NA values. An undefined column instead rejects
// the entire selection, for both x[j] and x[i, j].
fn frame_columns(
    heap: &Heap,
    interner: &SymbolInterner,
    index: ValueId,
    ncol: usize,
    names: &[String],
) -> Result<Vec<usize>, RSignal> {
    let numeric = |values: &[i32]| -> Result<Vec<usize>, RSignal> {
        if values
            .iter()
            .any(|&v| v < 0 && v != r_core::object::NA_INTEGER)
            && values
                .iter()
                .any(|&v| v > 0 || v == r_core::object::NA_INTEGER)
        {
            return Err(EvalError::Condition(
                "only 0's may be mixed with negative subscripts".into(),
            )
            .into());
        }
        if values.iter().any(|&v| v > 0 && v as usize > ncol) {
            return Err(EvalError::Condition("undefined columns selected".into()).into());
        }
        array_integer_positions(values, ncol)
    };
    let positions: Vec<usize> = match heap.object(index) {
        Some(RObject::Nil) => Vec::new(),
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| {
                let text = interner.string_text(*v);
                names
                    .iter()
                    .position(|n| !text.is_empty() && text != "\0NA" && n == text)
                    .unwrap_or(usize::MAX)
            })
            .collect(),
        Some(RObject::Integer(values)) => numeric(values)?,
        Some(RObject::Real(values)) => {
            let indices: Vec<_> = values
                .iter()
                .map(|&v| {
                    if !v.is_finite() {
                        r_core::object::NA_INTEGER
                    } else {
                        v.max(-f64::from(i32::MAX)) as i32
                    }
                })
                .collect();
            numeric(&indices)?
        }
        Some(RObject::Logical(values)) if values.is_empty() => Vec::new(),
        Some(RObject::Logical(values)) => (0..ncol.max(values.len()))
            .filter_map(|i| match values[i % values.len()] {
                0 => None,
                r_core::object::NA_INTEGER => Some(usize::MAX),
                _ => Some(i),
            })
            .collect(),
        _ if index == ValueId::NIL => Vec::new(),
        _ => return Err(EvalError::TypeError("unsupported subscript type").into()),
    };
    if positions.iter().any(|&p| p >= ncol) {
        return Err(EvalError::Condition("undefined columns selected".into()).into());
    }
    Ok(positions)
}

/// Matrix two-index subsetting: `x[i, j]` where either index may be the
/// missing sentinel meaning the whole extent. Column-major linearization —
/// element (r, c) lives at c*nrow + r zero-based, GNU exactly. Result keeps
/// matrix shape when both extents exceed one; otherwise drops to a vector,
/// GNU's default drop semantics shape.
/// `[.data.frame` exactly as GNU: rows select within every column,
/// columns select across the frame, character column indexes match the
/// names, and the result drops to a plain vector exactly when a single
/// column survives and drop is not FALSE. Row subsets never drop.
pub fn data_frame_matrix_subset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    raw: Vec<ValueId>,
    caller_env: ValueId,
) -> EvalResult {
    let (nrow, ncol) = data_frame_shape(heap, interner, object).unwrap_or((0, 0));
    let col_names: Vec<String> = get_attrib(heap, interner, object, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    // Index resolution shared with the matrix path — numeric positions
    // 1-based, logicals recycle, the missing sentinel spans the extent.
    // Character vectors match column names exactly as GNU.
    let resolve = |heap: &mut Heap,
                   interner: &mut SymbolInterner,
                   raw_index: ValueId,
                   extent: usize,
                   names: &[String]|
     -> Result<(Vec<usize>, bool), RSignal> {
        if is_missing_arg(heap, interner, raw_index) {
            return Ok(((0..extent).collect(), false));
        }
        let evaluated = eval(heap, interner, raw_index, caller_env)?;
        let evaluated = force_if_promise(heap, interner, evaluated)?;
        match heap.object(evaluated) {
            Some(RObject::Integer(values)) => Ok((
                values
                    .iter()
                    .filter(|&&value| value != 0)
                    .map(|v| {
                        if *v == r_core::object::NA_INTEGER {
                            usize::MAX
                        } else if *v < 0 {
                            // Negative indexes carry a tag disjoint from the NA
                            // sentinel so all-NA selection remains positive-style
                            // insertion rather than collapsing into index -1.
                            NEGATIVE_SUBSCRIPT_TAG | ((-*v - 1) as usize)
                        } else {
                            (*v - 1) as usize
                        }
                    })
                    .collect(),
                false,
            )),
            Some(RObject::Real(values)) => Ok((
                values
                    .iter()
                    .filter(|&&value| value.is_nan() || value.trunc() != 0.0)
                    .map(|v| {
                        if v.is_nan() {
                            usize::MAX
                        } else if *v < 0.0 {
                            let iv = *v as i32;
                            NEGATIVE_SUBSCRIPT_TAG | ((-iv - 1) as usize)
                        } else {
                            (*v as i32 - 1) as usize
                        }
                    })
                    .collect(),
                false,
            )),
            Some(RObject::Logical(values)) if values.is_empty() => Ok((Vec::new(), false)),
            Some(RObject::Logical(values)) => {
                let mut positions = Vec::new();
                for i in 0..extent {
                    let flag = values[i % values.len()];
                    if flag == r_core::object::NA_INTEGER {
                        positions.push(usize::MAX);
                    } else if flag != 0 {
                        positions.push(i);
                    }
                }
                Ok((positions, false))
            }
            Some(RObject::String(values)) => Ok((
                values
                    .iter()
                    .map(|v| {
                        let text = interner.string_text(*v).to_string();
                        names.iter().position(|n| n == &text).unwrap_or(usize::MAX)
                    })
                    .collect(),
                true,
            )),
            _ => Err(EvalError::TypeError("unsupported subscript type").into()),
        }
    };
    // Negative-index complement exactly as GNU: tagged negative selections
    // invert to their complement over the extent. usize::MAX remains the
    // missing-position sentinel rather than reading as negative one.
    const NEGATIVE_SUBSCRIPT_TAG: usize = 1usize << (usize::BITS - 1);
    let is_negative_subscript = |v: usize| v != usize::MAX && (v & NEGATIVE_SUBSCRIPT_TAG) != 0;
    let complement = |positions: Vec<usize>, extent: usize| -> Vec<usize> {
        if positions.iter().any(|v| is_negative_subscript(*v)) {
            let excluded: std::collections::HashSet<usize> = positions
                .iter()
                .filter(|v| is_negative_subscript(**v))
                .map(|v| *v & !NEGATIVE_SUBSCRIPT_TAG)
                .collect();
            (0..extent).filter(|i| !excluded.contains(i)).collect()
        } else {
            positions
        }
    };
    // Character row indexing matches the row names exactly as GNU —
    // integer row names reading their decimal forms.
    let row_name_texts: Vec<String> = match get_attrib(heap, interner, object, "row.names") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(entries)) => entries
                .iter()
                .map(|e| interner.string_text(*e).to_string())
                .collect(),
            Some(RObject::Integer(entries)) if is_compact_row_names(entries) => {
                (1..=nrow).map(|row| row.to_string()).collect()
            }
            Some(RObject::Integer(entries)) => entries.iter().map(|e| e.to_string()).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let row_subscript_missing = is_missing_arg(heap, interner, raw[1]);
    let (rows_raw, _) = resolve(heap, interner, raw[1], nrow, &row_name_texts)?;
    let rows = complement(rows_raw, nrow);
    let cols = if is_missing_arg(heap, interner, raw[2]) {
        (0..ncol).collect()
    } else {
        let index = eval(heap, interner, raw[2], caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        frame_columns(heap, interner, index, ncol, &col_names).map_err(|err| {
            dispatch::attribute_native_method_error(heap, interner, "[", "data.frame", err)
        })?
    };
    // drop semantics: an explicit third margin argument drop=FALSE keeps
    // the frame exactly as GNU.
    let drop = match raw.get(3) {
        Some(expr) if !is_missing_arg(heap, interner, *expr) => {
            let evaluated = eval(heap, interner, *expr, caller_env)?;
            let evaluated = force_if_promise(heap, interner, evaluated)?;
            !matches!(heap.object(evaluated), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(1) == 0)
        }
        _ => true,
    };
    let columns_src: Vec<ValueId> = match heap.object(object) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    // Extraction per column: gather the selected rows, NA positions as NA.
    // GNU's attribute preservation exactly — the column's class and levels
    // ride the extraction unchanged, names subsetting along the rows.
    let mut extract_column = |heap: &mut Heap, source: ValueId, rows: &[usize]| -> EvalResult {
        let matrix_column = get_attrib(heap, interner, source, "dim")
            .is_some_and(|dim| vector_length(heap, dim) == Some(2));
        if matrix_column {
            let index = heap.alloc(RObject::Integer(
                rows.iter()
                    .map(|&row| {
                        if row >= nrow {
                            r_core::object::NA_INTEGER
                        } else {
                            (row + 1) as i32
                        }
                    })
                    .collect(),
            ));
            let keep_shape = heap.alloc(RObject::Logical(vec![0]));
            let mut result = matrix_subset(
                heap,
                interner,
                vec![source, index, ValueId::MISSING, keep_shape],
                caller_env,
            )?;
            for name in ["class", "levels"] {
                if let Some(attr) = get_attrib(heap, interner, source, name) {
                    result = copy_with_attrib(heap, interner, result, name, attr)?;
                }
            }
            return Ok(result);
        }
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        let base = match heap.object(source).cloned() {
            Some(RObject::Real(vals)) => heap.alloc(RObject::Real(
                rows.iter()
                    .map(|r| {
                        if *r == usize::MAX || *r >= vals.len() {
                            na_real
                        } else {
                            vals[*r]
                        }
                    })
                    .collect(),
            )),
            Some(RObject::Integer(vals)) => heap.alloc(RObject::Integer(
                rows.iter()
                    .map(|r| {
                        if *r == usize::MAX || *r >= vals.len() {
                            r_core::object::NA_INTEGER
                        } else {
                            vals[*r]
                        }
                    })
                    .collect(),
            )),
            Some(RObject::Logical(vals)) => heap.alloc(RObject::Logical(
                rows.iter()
                    .map(|r| {
                        if *r == usize::MAX || *r >= vals.len() {
                            r_core::object::NA_INTEGER
                        } else {
                            vals[*r]
                        }
                    })
                    .collect(),
            )),
            Some(RObject::String(vals)) => {
                let na_str = interner_na_string(heap, interner);
                heap.alloc(RObject::String(
                    rows.iter()
                        .map(|r| {
                            if *r == usize::MAX || *r >= vals.len() {
                                na_str
                            } else {
                                vals[*r]
                            }
                        })
                        .collect(),
                ))
            }
            Some(RObject::List(items)) => heap.alloc(RObject::List(
                rows.iter()
                    .map(|&index| items.get(index).copied().unwrap_or(ValueId::NIL))
                    .collect(),
            )),
            _ => heap.alloc(RObject::List(Vec::new())),
        };
        // The attribute chain rides exactly as GNU — class/levels/every
        // non-names attribute copy unchanged, names subset by row.
        let attrib = heap
            .get(source)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let mut chain: Vec<(String, ValueId)> = Vec::new();
        let mut acursor = attrib;
        for _ in 0..10_000 {
            if acursor == ValueId::NIL {
                break;
            }
            match heap.object(acursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                        chain.push((interner.symbol_name(*name).to_string(), *car));
                    }
                    acursor = *cdr;
                }
                _ => break,
            }
        }
        let mut out = base;
        for (aname, avalue) in chain {
            if aname == "names" {
                let source_names = string_vec(heap, interner, avalue);
                if !source_names.is_empty() {
                    let selected: Vec<r_core::intern::InternedStr> = rows
                        .iter()
                        .map(|r| {
                            let text = source_names.get(*r).cloned().unwrap_or_default();
                            interner.intern_string(&text)
                        })
                        .collect();
                    let names_obj = heap.alloc(RObject::String(selected));
                    out = copy_with_attrib(heap, interner, out, "names", names_obj).unwrap_or(out);
                }
                continue;
            }
            out = copy_with_attrib(heap, interner, out, &aname, avalue).unwrap_or(out);
        }
        Ok(out)
    };
    if cols.len() == 1 && drop && cols[0] != usize::MAX && cols[0] < columns_src.len() {
        // Single surviving column drops to the plain vector exactly as GNU.
        let source = columns_src[cols[0]];
        return extract_column(heap, source, &rows);
    }
    let mut columns: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for col in cols.iter() {
        if *col == usize::MAX || *col >= columns_src.len() {
            continue;
        }
        columns.push(extract_column(heap, columns_src[*col], &rows)?);
        names.push(col_names.get(*col).cloned().unwrap_or_default());
    }
    let mut frame = build_data_frame(heap, interner, columns, make_unique_names(&names))?;
    let mut source_attributes = heap.get(object).map_or(ValueId::NIL, |slot| slot.attrib);
    while let Some((value, next, tag)) = pairlist_parts(heap, source_attributes) {
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let name = interner.symbol_name(*name).to_owned();
            if name == "class"
                || (is_missing_arg(heap, interner, raw[2])
                    && !matches!(name.as_str(), "names" | "row.names"))
            {
                frame = copy_with_attrib(heap, interner, frame, &name, value)?;
            }
        }
        source_attributes = next;
    }
    // Row names subset along exactly as GNU: the source row names carry
    // forward by the selected positions, fresh numbering only when the
    // source lacked explicit names.
    if let Some(source_rn) = get_attrib(heap, interner, object, "row.names") {
        match heap.object(source_rn) {
            // GNU's automatic integer row names subset as integer labels:
            // selecting rows 1 and 3 carries row.names 1 and 3 forward
            // rather than renumbering the extraction 1 and 2. A missing
            // row forces the character lattice with the literal label
            // "NA" exactly as GNU's row-name materialization arranges.
            Some(RObject::Integer(entries)) if !entries.is_empty() => {
                let compact = is_compact_row_names(entries);
                let selected: Vec<i32> = rows
                    .iter()
                    .map(|r| {
                        if *r == usize::MAX {
                            r_core::object::NA_INTEGER
                        } else if compact {
                            (*r + 1) as i32
                        } else {
                            entries
                                .get(*r)
                                .copied()
                                .unwrap_or(r_core::object::NA_INTEGER)
                        }
                    })
                    .collect();
                let rn_obj = if selected.contains(&r_core::object::NA_INTEGER) {
                    let raw: Vec<String> = selected
                        .iter()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                "NA".to_string()
                            } else {
                                v.to_string()
                            }
                        })
                        .collect();
                    let unique = make_unique_names(&raw);
                    let texts: Vec<_> = unique
                        .iter()
                        .map(|text| interner.intern_string(text))
                        .collect();
                    heap.alloc(RObject::String(texts))
                } else if compact
                    && rows.len() == nrow
                    && rows
                        .iter()
                        .enumerate()
                        .all(|(position, row)| *row == position)
                {
                    // GNU keeps the compact two-element representation when
                    // the extraction spans every row in order. A missing row
                    // subscript preserves the source's negative automatic
                    // sign; an explicit all-row selection becomes the positive
                    // compact form .row_names_info reports as materialized.
                    let count = nrow as i32;
                    let signed = if row_subscript_missing { -count } else { count };
                    heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER, signed]))
                } else {
                    heap.alloc(RObject::Integer(selected))
                };
                return copy_with_attrib(heap, interner, frame, "row.names", rn_obj)
                    .map_err(RSignal::from);
            }
            _ => {
                let source_names = string_vec(heap, interner, source_rn);
                if !source_names.is_empty() {
                    let raw: Vec<String> = rows
                        .iter()
                        .map(|r| {
                            if *r == usize::MAX {
                                // A missing row materializes the literal label
                                // "NA" rather than NA_character_; make.unique
                                // then disambiguates it from a genuine source
                                // row already carrying that label.
                                "NA".to_string()
                            } else {
                                source_names
                                    .get(*r)
                                    .cloned()
                                    .unwrap_or_else(|| (r + 1).to_string())
                            }
                        })
                        .collect();
                    let raw = if rows.contains(&usize::MAX) {
                        make_unique_names(&raw)
                    } else {
                        raw
                    };
                    let selected: Vec<r_core::intern::InternedStr> = raw
                        .iter()
                        .map(|text| interner.intern_string(text))
                        .collect();
                    let rn_obj = heap.alloc(RObject::String(selected));
                    return copy_with_attrib(heap, interner, frame, "row.names", rn_obj)
                        .map_err(RSignal::from);
                }
            }
        }
    }
    Ok(frame)
}

fn is_compact_row_names(names: &[i32]) -> bool {
    matches!(names, [first, _count] if *first == r_core::object::NA_INTEGER)
}

/// GNU make.unique for row names materialized through NA selection:
/// duplicates number from one in order of occurrence, avoiding both the
/// already emitted names and the original vector exactly as make.unique.
fn make_unique_names(names: &[String]) -> Vec<String> {
    // The fixed dot separator makes suffixes unambiguous: generated
    // labels with different bases cannot collide. Remember the next
    // suffix per base and reserve every original, including later labels.
    let mut next = std::collections::HashMap::new();
    for name in names {
        next.insert(name.as_str(), 0usize);
    }
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let mut index = next[name.as_str()];
        if index == 0 {
            out.push(name.clone());
            index = 1;
        } else {
            loop {
                let candidate = format!("{name}.{index}");
                index += 1;
                if !next.contains_key(candidate.as_str()) {
                    out.push(candidate);
                    break;
                }
            }
        }
        next.insert(name.as_str(), index);
    }
    out
}

/// The NA-string sentinel for character extraction — interned once per
/// use exactly as the object model represents NA_character_.
pub fn interner_na_string(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> r_core::intern::InternedStr {
    let _ = heap;
    // The NUL-prefixed sentinel is the codebase's NA_character_
    // representation exactly as GNU's NA_STRING — plain "NA" would be
    // indistinguishable from the literal string.
    interner.intern_string("\0NA")
}

pub fn matrix_subset(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: Vec<ValueId>,
    caller_env: ValueId,
) -> EvalResult {
    let object = eval(heap, interner, raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    // GNU's NULL leniency exactly — subscripting the null object answers
    // NULL whatever the margins.
    if object == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    // data.frames carry no dim attribute — their matrix indexing routes
    // through the column-list shape exactly as GNU's `[.data.frame`.
    if data_frame_shape(heap, interner, object).is_some() {
        return data_frame_matrix_subset(heap, interner, object, raw, caller_env);
    }
    // GNU's `[.factor` leniency exactly: a dimensionless factor treats the
    // extra margins loosely — the first subscript subsets the codes as a
    // vector and the factor attributes carry forward intact.
    if is_factor(heap, interner, object) && get_attrib(heap, interner, object, "dim").is_none() {
        // GNU's drop arrangement exactly — a drop = TRUE trailing argument
        // re-factors the extraction, unused levels vanishing exactly as
        // [.factor arranges.
        let mut drop_levels = false;
        for extra in raw.iter().skip(2) {
            if let Some(RObject::Logical(v)) = heap.object(*extra)
                && v.first().copied().unwrap_or(0) != 0
            {
                drop_levels = true;
            }
        }
        let first = raw.get(1).copied().unwrap_or(ValueId::MISSING);
        if is_missing_arg(heap, interner, first) {
            if drop_levels {
                return droplevels_impl(heap, interner, object);
            }
            return Ok(object);
        }
        let index = eval(heap, interner, first, caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        let bare = match heap.object(object) {
            Some(RObject::Integer(vals)) => heap.alloc(RObject::Integer(vals.clone())),
            _ => object,
        };
        let subsetted = subset_impl(heap, interner, bare, index)?;
        let result = finish_factor_extraction(heap, interner, object, subsetted)?;
        if drop_levels {
            return droplevels_impl(heap, interner, result);
        }
        return Ok(result);
    }
    let dims = match get_attrib(heap, interner, object, "dim") {
        Some(dim) => match heap.object(dim) {
            Some(RObject::Integer(dims)) if dims.len() >= 2 => (dims[0] as usize, dims[1] as usize),
            _ => return Err(EvalError::TypeError("matrix subscript requires dim").into()),
        },
        None => return Err(EvalError::TypeError("matrix subscript requires dim").into()),
    };
    let (nrow, ncol) = dims;
    // GNU's exclusion lattice exactly: negative subscripts select the
    // complement — every position except the absolute values exactly as
    // the vector arrangement arranges.
    let resolve_signed = |values: Vec<i64>, extent: usize| -> Vec<usize> {
        let any_neg = values
            .iter()
            .any(|&v| v < 0 && v != r_core::object::NA_INTEGER as i64);
        if any_neg {
            let mut excluded = vec![false; extent];
            for &v in &values {
                if v < 0 && v != r_core::object::NA_INTEGER as i64 {
                    let pos = (-v - 1) as usize;
                    if pos < extent {
                        excluded[pos] = true;
                    }
                }
            }
            return (0..extent).filter(|&i| !excluded[i]).collect();
        }
        values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER as i64 {
                    usize::MAX
                } else {
                    (v - 1) as usize
                }
            })
            .collect()
    };
    let resolve_index =
        move |heap: &Heap, evaluated: ValueId, extent: usize| -> Result<Vec<usize>, RSignal> {
            match heap.object(evaluated) {
                Some(RObject::Integer(values)) => Ok(resolve_signed(
                    values.iter().map(|&v| v as i64).collect(),
                    extent,
                )),
                Some(RObject::Real(values)) => Ok(resolve_signed(
                    values
                        .iter()
                        .map(|v| {
                            if v.is_nan() {
                                r_core::object::NA_INTEGER as i64
                            } else {
                                *v as i64
                            }
                        })
                        .collect(),
                    extent,
                )),
                Some(RObject::Logical(values)) => {
                    let mut positions = Vec::new();
                    for i in 0..if values.is_empty() { 0 } else { extent } {
                        let flag = values[i % values.len()];
                        if flag == r_core::object::NA_INTEGER {
                            positions.push(usize::MAX);
                        } else if flag != 0 {
                            positions.push(i);
                        }
                    }
                    Ok(positions)
                }
                _ => Err(EvalError::TypeError("unsupported matrix index").into()),
            }
        };
    // GNU's character indexing exactly: dimnames along the margin answer
    // string positions, unmatched strings indexing NA exactly as the
    // positional reading arranges.
    let margin_names: Vec<Vec<String>> = (0..2)
        .map(|margin| {
            get_attrib(heap, interner, object, "dimnames")
                .and_then(|dn| match heap.object(dn) {
                    Some(RObject::List(parts)) => parts.get(margin).copied(),
                    _ => None,
                })
                .map(|id| string_vec(heap, interner, id))
                .unwrap_or_default()
        })
        .collect();
    let char_positions = |heap: &Heap,
                          interner: &SymbolInterner,
                          value: ValueId,
                          margin: usize|
     -> Option<Vec<usize>> {
        if let Some(RObject::String(values)) = heap.object(value) {
            let names = &margin_names[margin];
            if names.is_empty() {
                return Some(Vec::new());
            }
            let positions: Vec<usize> = values
                .iter()
                .map(|v| {
                    let text = interner.string_text(*v).to_string();
                    names.iter().position(|n| *n == text).unwrap_or(usize::MAX)
                })
                .collect();
            return Some(positions);
        }
        None
    };
    let eval_index = |heap: &mut Heap,
                      interner: &mut SymbolInterner,
                      raw_index: ValueId|
     -> Result<Option<ValueId>, RSignal> {
        if is_missing_arg(heap, interner, raw_index) {
            return Ok(None);
        }
        let evaluated = eval(heap, interner, raw_index, caller_env)?;
        Ok(Some(force_if_promise(heap, interner, evaluated)?))
    };
    let row_value = eval_index(heap, interner, raw[1])?;
    let col_value = eval_index(heap, interner, raw[2])?;
    let rows = match row_value {
        None => (0..nrow).collect(),
        Some(v) => match char_positions(heap, interner, v, 0) {
            Some(positions) => positions,
            None => resolve_index(heap, v, nrow)?,
        },
    };
    let cols = match col_value {
        None => (0..ncol).collect(),
        Some(v) => match char_positions(heap, interner, v, 1) {
            Some(positions) => positions,
            None => resolve_index(heap, v, ncol)?,
        },
    };
    // Linear positions column-major: iterate columns outermost so the
    // result fills column-by-column exactly as GNU's storage order.
    let na = usize::MAX;
    let mut positions = Vec::with_capacity(rows.len() * cols.len());
    for col in &cols {
        for row in &rows {
            if *row == na || *col == na || *row >= nrow || *col >= ncol {
                positions.push(na);
            } else {
                positions.push(col * nrow + row);
            }
        }
    }
    let extracted = extract_elements(heap, interner, object, &positions).map_err(RSignal::from)?;
    // GNU's drop argument exactly: drop = FALSE preserves the matrix shape
    // regardless of unit extents, the default dropping discarding them.
    let drop_arg = if raw.len() >= 4 {
        let dv = eval(heap, interner, raw[3], caller_env)?;
        let dv = force_if_promise(heap, interner, dv)?;
        !matches!(heap.object(dv), Some(RObject::Logical(v)) if v.first().copied().unwrap_or(1) == 0)
    } else {
        true
    };
    // Shape discipline: both extents multi-length keeps a dim attribute of
    // the selected shape; single-length margins drop to a vector unless
    // drop = FALSE pins the matrix shape exactly as GNU arranges.
    if !drop_arg || (rows.len() > 1 && cols.len() > 1) {
        let dims_vec = heap.alloc(RObject::Integer(vec![rows.len() as i32, cols.len() as i32]));
        let shaped =
            copy_with_attrib(heap, interner, extracted, "dim", dims_vec).map_err(RSignal::from)?;
        // dimnames follow the retained shape exactly as GNU's margin lattice
        // — the selected positions indexing the margin names exactly as
        // the extraction arranges, out-of-range positions answering NA.
        if !margin_names.iter().all(|m| m.is_empty()) {
            let dn_parts: Vec<ValueId> = (0..2)
                .map(|margin| {
                    let names = &margin_names[margin];
                    let positions = if margin == 0 { &rows } else { &cols };
                    if !names.is_empty() {
                        let interned: Vec<r_core::intern::InternedStr> = positions
                            .iter()
                            .map(|&pos| {
                                if pos == usize::MAX || pos >= names.len() {
                                    interner.intern_string("\0NA")
                                } else {
                                    interner.intern_string(&names[pos])
                                }
                            })
                            .collect();
                        heap.alloc(RObject::String(interned))
                    } else {
                        ValueId::NIL
                    }
                })
                .collect();
            let dn_obj = heap.alloc(RObject::List(dn_parts));
            return copy_with_attrib(heap, interner, shaped, "dimnames", dn_obj)
                .map_err(RSignal::from);
        }
        return Ok(shaped);
    }
    // GNU's dropped-margin names exactly: extraction dropping one margin
    // to a vector carries the retained margin's dimnames as names —
    // m[, j] answering the row names, m[i, ] the column names.
    let retained_margin = if cols.len() == 1 && rows.len() > 1 {
        Some(0usize)
    } else if rows.len() == 1 && cols.len() > 1 {
        Some(1usize)
    } else {
        None
    };
    if let Some(margin) = retained_margin {
        let names = margin_names.get(margin).cloned().unwrap_or_default();
        let positions = if margin == 0 { &rows } else { &cols };
        if !names.is_empty() {
            let interned: Vec<r_core::intern::InternedStr> = positions
                .iter()
                .map(|&pos| {
                    if pos == usize::MAX || pos >= names.len() {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(&names[pos])
                    }
                })
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            return copy_with_attrib(heap, interner, extracted, "names", names_obj)
                .map_err(RSignal::from);
        }
    }
    Ok(extracted)
}

/// Diagonal extent parsing exactly as diag.c's asInteger validation
/// arranges — NA, non-finite and oversized values rejected before the
/// negative check.
pub(super) fn parse_diag_dim(heap: &Heap, v: ValueId, label: &str) -> Result<usize, RSignal> {
    let raw = match heap.object(v) {
        Some(RObject::Real(vv)) if !vv.is_empty() => vv[0],
        Some(RObject::Integer(vv)) if !vv.is_empty() => vv[0] as f64,
        _ => f64::NAN,
    };
    if !raw.is_finite() || raw > i32::MAX as f64 {
        return Err(
            EvalError::Condition(format!("invalid '{label}' value (too large or NA)")).into(),
        );
    }
    if raw < 0.0 {
        return Err(EvalError::Condition(format!("invalid '{label}' value (< 0)")).into());
    }
    Ok(raw as usize)
}

/// Subsetting core operating on already-evaluated operands — shared by the
/// primitive and by the real-index truncation recursion.
pub fn subset_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    index: ValueId,
) -> EvalResult {
    // GNU's NULL indexing yields NULL exactly — x[] on the empty object
    // answers the empty object regardless of the index.
    if matches!(heap.object(source), Some(RObject::Nil)) || source == ValueId::NIL {
        return Ok(ValueId::NIL);
    }

    enum Selection {
        /// Explicit 0-based positions; usize::MAX encodes an NA element.
        Positions(Vec<usize>),
        /// Positions to exclude (0-based, no duplicates required).
        Excluding(Vec<usize>),
    }
    // GNU's matrix-index coordinate subsetting exactly: an index matrix
    // whose column count matches the array's dimensionality treats each
    // row as coordinates — numeric entries stride column-major, character
    // entries matching the dimnames per margin, NA propagating in either
    // form, unmatched characters raising the subscript error.
    // GNU's coordinate discipline exactly — the matrix-index reading is
    // numeric or character only; a logical matrix is the linear logical
    // mask over elements exactly as the logical lattice arranges.
    let index_is_coord_type = matches!(
        heap.object(index),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::String(_))
    );
    if index_is_coord_type
        && let Some(idim) = get_attrib(heap, interner, index, "dim")
        && let Some(sdim) = get_attrib(heap, interner, source, "dim")
    {
        let index_dims: Vec<usize> = match heap.object(idim) {
            Some(RObject::Integer(v)) => v.iter().map(|x| (*x).max(0) as usize).collect(),
            _ => Vec::new(),
        };
        let source_dims: Vec<usize> = match heap.object(sdim) {
            Some(RObject::Integer(v)) => v.iter().map(|x| (*x).max(0) as usize).collect(),
            _ => Vec::new(),
        };
        if index_dims.len() == 2 && !source_dims.is_empty() && index_dims[1] == source_dims.len() {
            let nrows = index_dims[0];
            let ncols = index_dims[1];
            let strides: Vec<usize> = {
                let mut st = Vec::with_capacity(source_dims.len());
                let mut acc = 1usize;
                for d in &source_dims {
                    st.push(acc);
                    acc *= d;
                }
                st
            };
            // Dimnames per margin for character resolution.
            let dimnames_parts: Vec<Vec<String>> =
                match get_attrib(heap, interner, source, "dimnames") {
                    Some(dn) => match heap.object(dn) {
                        Some(RObject::List(parts)) => parts
                            .iter()
                            .map(|part| match heap.object(*part) {
                                Some(RObject::String(entries)) => entries
                                    .iter()
                                    .map(|e| interner.string_text(*e).to_string())
                                    .collect(),
                                _ => Vec::new(),
                            })
                            .collect(),
                        _ => Vec::new(),
                    },
                    None => Vec::new(),
                };
            let is_char = matches!(heap.object(index), Some(RObject::String(_)));
            let mut positions: Vec<usize> = Vec::with_capacity(nrows);
            for r in 0..nrows {
                let mut linear: usize = 0;
                let mut row_na = false;
                for k in 0..ncols {
                    let cell_flat = k * nrows + r;
                    if is_char {
                        let text = match heap.object(index) {
                            Some(RObject::String(vals)) => vals
                                .get(cell_flat)
                                .map(|v| interner.string_text(*v).to_string())
                                .unwrap_or_default(),
                            _ => String::new(),
                        };
                        if text == "\0NA" {
                            row_na = true;
                            break;
                        }
                        let names = dimnames_parts.get(k).cloned().unwrap_or_default();
                        if names.is_empty() {
                            return Err(EvalError::TypeError("subscript out of bounds").into());
                        }
                        match names.iter().position(|n| *n == text && !n.is_empty()) {
                            Some(pos) => linear += pos * strides[k],
                            // NA dimnames never match exactly as GNU.
                            None => {
                                return Err(EvalError::TypeError("subscript out of bounds").into());
                            }
                        }
                    } else {
                        let raw = match heap.object(index) {
                            Some(RObject::Integer(vals)) => {
                                vals.get(cell_flat).copied().map(|v| v as i64)
                            }
                            Some(RObject::Real(vals)) => vals
                                .get(cell_flat)
                                .copied()
                                .map(|v| if v.is_nan() { i64::MIN } else { v as i64 }),
                            _ => None,
                        };
                        match raw {
                            Some(v) if v == i64::MIN || v == r_core::object::NA_INTEGER as i64 => {
                                row_na = true;
                                break;
                            }
                            Some(v) if v >= 1 => {
                                let coord = (v - 1) as usize;
                                if coord >= source_dims[k] {
                                    return Err(
                                        EvalError::TypeError("subscript out of bounds").into()
                                    );
                                }
                                linear += coord * strides[k];
                            }
                            _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
                        }
                    }
                }
                positions.push(if row_na { usize::MAX } else { linear });
            }
            return extract_elements(heap, interner, source, &positions).map_err(RSignal::from);
        }
    }
    // GNU's `[.data.frame` matrix escape exactly — a matrix single index
    // never selects columns but coerces the frame through as.matrix and
    // indexes the result ("desperate measures"). The logical full-size
    // lattice arranges positions column-major with NA reading NA exactly
    // as matrix logical extraction, the flattened payload folding to the
    // frame's common type exactly as as.matrix.data.frame arranges.
    if let Some((df_nrow, df_ncol)) = data_frame_shape(heap, interner, source)
        && let Some(index_dim) = get_attrib(heap, interner, index, "dim")
        && dim_vector_usize(heap, index_dim).len() == 2
    {
        let idims = dim_vector_usize(heap, index_dim);
        let frame_list: Vec<ValueId> = match heap.object(source) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        // GNU's as.matrix type lattice exactly — any character or factor
        // column lifts the frame to character; otherwise numeric columns
        // fold to real whenever any is real.
        let any_character = frame_list.iter().any(|col| {
            matches!(heap.object(*col), Some(RObject::String(_)))
                || class_contains(heap, interner, *col, "factor")
        });
        let na_i = r_core::object::NA_INTEGER;
        let na_str = interner.intern_string("\0NA");
        if let Some(RObject::Logical(mask)) = heap.object(index).cloned()
            && idims[0] == df_nrow
            && idims[1] == df_ncol
        {
            // Column-major flattening: cell (r, c) rides column c's
            // payload at row r exactly as matrix arrangement.
            let mut positions: Vec<(usize, usize)> = Vec::new();
            for (cell, &m) in mask.iter().enumerate() {
                if m != 0 {
                    positions.push((cell, m as usize));
                }
            }
            if any_character {
                let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
                for (cell, m) in positions {
                    if m == na_i as usize {
                        out.push(na_str);
                        continue;
                    }
                    let col = cell / df_nrow.max(1);
                    let row = cell % df_nrow.max(1);
                    let text = match frame_list.get(col) {
                        Some(c) => {
                            let texts = string_vec(heap, interner, *c);
                            texts
                                .get(row)
                                .map(|t| interner.intern_string(t))
                                .unwrap_or(na_str)
                        }
                        None => na_str,
                    };
                    out.push(text);
                }
                return Ok(heap.alloc(RObject::String(out)));
            }
            let mut out: Vec<f64> = Vec::new();
            for (cell, m) in positions {
                if m == na_i as usize {
                    out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                    continue;
                }
                let col = cell / df_nrow.max(1);
                let row = cell % df_nrow.max(1);
                let v = match frame_list.get(col).map(|c| heap.object(*c).cloned()) {
                    Some(Some(RObject::Real(vals))) => vals
                        .get(row)
                        .copied()
                        .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS)),
                    Some(Some(RObject::Integer(vals))) | Some(Some(RObject::Logical(vals))) => {
                        match vals.get(row).copied() {
                            Some(x) if x == na_i => f64::from_bits(r_core::object::NA_REAL_BITS),
                            Some(x) => x as f64,
                            None => f64::from_bits(r_core::object::NA_REAL_BITS),
                        }
                    }
                    _ => f64::from_bits(r_core::object::NA_REAL_BITS),
                };
                out.push(v);
            }
            return Ok(heap.alloc(RObject::Real(out)));
        }
    }
    // data.frame single-index subsetting selects COLUMNS, not elements —
    // the frame structure rebuilds over the selection exactly as GNU.
    if let Some((_, ncol)) = data_frame_shape(heap, interner, source) {
        let names_id = get_attrib(heap, interner, source, "names");
        let col_names: Vec<String> = match names_id {
            Some(id) => string_vec(heap, interner, id),
            None => Vec::new(),
        };
        let positions = frame_columns(heap, interner, index, ncol, &col_names).map_err(|err| {
            dispatch::attribute_native_method_error(heap, interner, "[", "data.frame", err)
        })?;
        let columns = match heap.object(source) {
            Some(RObject::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        let selected: Vec<ValueId> = positions
            .iter()
            .filter_map(|p| columns.get(*p).copied())
            .collect();
        let selected_names: Vec<String> = positions
            .iter()
            .filter_map(|p| col_names.get(*p).cloned())
            .collect();
        let frame = build_data_frame(heap, interner, selected, make_unique_names(&selected_names))?;
        // Single-margin column selection preserves the source row names
        // verbatim exactly as `[.data.frame`: no row extraction occurs, so
        // compact versus materialized integer representation rides through
        // unchanged rather than being rebuilt.
        if let Some(row_names) = get_attrib(heap, interner, source, "row.names") {
            return copy_with_attrib(heap, interner, frame, "row.names", row_names)
                .map_err(RSignal::from);
        }
        return Ok(frame);
    }
    // Language objects index through their pairlist decomposition exactly
    // as GNU: the call becomes a generic vector whose names are the call's
    // node tags, vector subsetting runs on that form, and the selected
    // elements become a language object again. The first selected element
    // is therefore the new call head even when it was originally an
    // argument — the slightly odd `10(scal = 3)` shape GNU exposes for
    // `match.call()[c("Asym", "scal")]`.
    if matches!(heap.object(source), Some(RObject::Language { .. })) {
        let elements = language_elements(heap, source);
        let mut tag_texts: Vec<String> = Vec::with_capacity(elements.len());
        if let Some(RObject::Language { cdr, tag, .. }) = heap.object(source).cloned() {
            let head_name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            };
            tag_texts.push(head_name);
            let mut cursor = cdr;
            for _ in 0..100_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                match heap.object(cursor) {
                    Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                        let text = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_string()
                            }
                            _ => String::new(),
                        };
                        tag_texts.push(text);
                        cursor = *next;
                    }
                    _ => break,
                }
            }
        }
        let list_form = heap.alloc(RObject::List(elements));
        let list_form = if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            copy_with_attrib(heap, interner, list_form, "names", names_obj)
                .map_err(RSignal::from)?
        } else {
            list_form
        };
        let selected = subset_impl(heap, interner, list_form, index)?;
        return language_from_subset_list(heap, interner, selected).map_err(RSignal::from);
    }
    // Pairlists subset as generic vectors exactly as GNU: `[` answers a
    // list of the selected cars, the node tags becoming the names lattice.
    // (`[[` has the separate pairlist extraction path below.)
    if matches!(heap.object(source), Some(RObject::Pairlist { .. })) {
        let mut elements = Vec::new();
        let mut tag_texts = Vec::new();
        let mut cursor = source;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
                break;
            };
            elements.push(car);
            tag_texts.push(match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            cursor = cdr;
        }
        let list_form = heap.alloc(RObject::List(elements));
        let list_form = if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            copy_with_attrib(heap, interner, list_form, "names", names_obj)
                .map_err(RSignal::from)?
        } else {
            list_form
        };
        return subset_impl(heap, interner, list_form, index);
    }
    let source_length = vector_length(heap, source)
        .ok_or(EvalError::TypeError("subscript requires a vector"))
        .map_err(RSignal::from)?;
    let selection = match heap.object(index) {
        Some(RObject::Nil) => Selection::Positions(Vec::new()),
        _ if index == ValueId::NIL => Selection::Positions(Vec::new()),
        Some(RObject::Integer(values)) => {
            if values
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                if values
                    .iter()
                    .any(|&v| v > 0 || v == r_core::object::NA_INTEGER)
                {
                    return Err(EvalError::Condition(
                        "only 0's may be mixed with negative subscripts".to_string(),
                    )
                    .into());
                }
                Selection::Excluding(
                    values
                        .iter()
                        .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                        .map(|v| (-*v - 1) as usize)
                        .collect(),
                )
            } else {
                Selection::Positions(
                    values
                        .iter()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                usize::MAX
                            } else if *v == 0 {
                                usize::MAX - 1 // drop marker, filtered below
                            } else {
                                (*v - 1) as usize
                            }
                        })
                        .collect(),
                )
            }
        }
        Some(RObject::Real(values)) => {
            // Truncation must preserve NA — Rust's `as` saturates NaN to 0,
            // which would silently drop positions GNU keeps as NA.
            let truncs: Vec<i32> = values
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *v as i32
                    }
                })
                .collect();
            let truncated = heap.alloc(RObject::Integer(truncs));
            return subset_impl(heap, interner, source, truncated);
        }
        Some(RObject::Logical(values)) => {
            // GNU: a logical index longer than the vector extends the
            // selection — out-of-range TRUE positions yield NA elements.
            // A zero-length logical index selects nothing (GNU's
            // logicalSubscript with nmax 0), never recycling an empty mask.
            let mut positions = Vec::new();
            let extent = if values.is_empty() {
                0
            } else {
                source_length.max(values.len())
            };
            for i in 0..extent {
                let flag = values[i % values.len().max(1)];
                if flag == r_core::object::NA_INTEGER {
                    positions.push(usize::MAX);
                } else if flag != 0 {
                    positions.push(i);
                }
            }
            Selection::Positions(positions)
        }
        Some(RObject::String(values)) => {
            // Named access: exact matching against the source's names,
            // unmatched positions yield NA exactly as GNU. Partial matching
            // is `[[`'s business, not `[`'s.
            let source_names = get_attrib(heap, interner, source, "names").or_else(|| {
                let dim = get_attrib(heap, interner, source, "dim")?;
                if dim_vector_usize(heap, dim).len() != 1 {
                    return None;
                }
                let dimnames = get_attrib(heap, interner, source, "dimnames")?;
                dimnames_vector_parts(heap, dimnames)
                    .first()
                    .copied()
                    .filter(|part| *part != ValueId::NIL)
            });
            let positions: Vec<usize> = match source_names {
                Some(names_id) => {
                    let names_vec: Vec<String> = match heap.object(names_id) {
                        Some(RObject::String(entries)) => entries
                            .iter()
                            .map(|entry| interner.string_text(*entry).to_string())
                            .collect(),
                        _ => Vec::new(),
                    };
                    values
                        .iter()
                        .map(|wanted| {
                            let wanted_text = interner.string_text(*wanted);
                            match names_vec
                                .iter()
                                .position(|n| !n.is_empty() && n != "\0NA" && n == wanted_text)
                            {
                                Some(position) => position,
                                None => usize::MAX,
                            }
                        })
                        .collect()
                }
                None => values.iter().map(|_| usize::MAX).collect(),
            };
            Selection::Positions(positions)
        }
        _ => return Err(EvalError::TypeError("unsupported subscript type").into()),
    };

    // Materialize the final 0-based position list.
    let positions: Vec<usize> = match selection {
        Selection::Positions(list) => list
            .into_iter()
            .filter(|p| *p != usize::MAX - 1) // drop zero-index markers
            .collect(),
        Selection::Excluding(excluded) => (0..source_length)
            .filter(|i| !excluded.contains(i))
            .collect(),
    };

    let extracted = extract_elements(heap, interner, source, &positions).map_err(RSignal::from)?;
    // GNU fidelity: `[` carries the names of selected elements across —
    // positional and named subsetting alike. One-dimensional arrays read
    // their sole dimnames margin as the vector names exactly as VectorSubset
    // arranges. Out-of-range and NA positions take the NA-string sentinel
    // the bridge round-trips.
    let names_id = get_attrib(heap, interner, source, "names").or_else(|| {
        let dim = get_attrib(heap, interner, source, "dim")?;
        if dim_vector_usize(heap, dim).len() != 1 {
            return None;
        }
        let dimnames = get_attrib(heap, interner, source, "dimnames")?;
        dimnames_vector_parts(heap, dimnames)
            .first()
            .copied()
            .filter(|part| *part != ValueId::NIL)
    });
    if let Some(names_id) = names_id {
        let source_names: Vec<r_core::intern::InternedStr> = match heap.object(names_id) {
            Some(RObject::String(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        if !source_names.is_empty() {
            let na_text = interner.intern_string("\0NA");
            let selected: Vec<r_core::intern::InternedStr> = positions
                .iter()
                .map(|p| {
                    if *p == usize::MAX || *p >= source_names.len() {
                        na_text
                    } else {
                        source_names[*p]
                    }
                })
                .collect();
            let names_vec = heap.alloc(RObject::String(selected));
            return copy_with_attrib(heap, interner, extracted, "names", names_vec)
                .map_err(RSignal::from);
        }
    }
    Ok(extracted)
}

/// Rebuild the language object GNU produces after subsetting the generic
/// vector form of a call. Tags are the selected names with missing names
/// canonicalized to untagged nodes; a zero-length selection is NULL because
/// GNU's `allocLang(0)` has no head node at all.
pub(super) fn language_from_subset_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    selected: ValueId,
) -> Result<ValueId, EvalError> {
    let Some(RObject::List(items)) = heap.object(selected).cloned() else {
        return Err(EvalError::TypeError(
            "language subset requires a list result",
        ));
    };
    if items.is_empty() {
        return Ok(ValueId::NIL);
    }
    let selected_names: Vec<String> = match get_attrib(heap, interner, selected, "names") {
        Some(names_id) => match heap.object(names_id) {
            Some(RObject::String(entries)) => entries
                .iter()
                .map(|entry| interner.string_text(*entry).to_string())
                .collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let tag_at = |heap: &mut Heap, interner: &mut SymbolInterner, position: usize| {
        let name = selected_names.get(position).map_or("", String::as_str);
        if name.is_empty() || name == "\0NA" {
            ValueId::NIL
        } else {
            let symbol = interner.intern_symbol(name);
            heap.alloc(RObject::Symbol {
                name: symbol,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            })
        }
    };
    let mut chain = ValueId::NIL;
    for position in (1..items.len()).rev() {
        let tag = tag_at(heap, interner, position);
        chain = heap.alloc(RObject::Pairlist {
            car: items[position],
            cdr: chain,
            tag,
        });
    }
    let head_tag = tag_at(heap, interner, 0);
    Ok(heap.alloc(RObject::Language {
        car: items[0],
        cdr: chain,
        tag: head_tag,
    }))
}

/// Extract positions from an atomic vector into a fresh vector of the same
/// type; usize::MAX positions yield the type's NA element.
pub fn extract_elements(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    positions: &[usize],
) -> Result<ValueId, EvalError> {
    macro_rules! extract {
        ($variant:ident, $na:expr) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    let out: Vec<_> = positions
                        .iter()
                        .map(|p| {
                            if *p == usize::MAX || *p >= values.len() {
                                $na
                            } else {
                                values[*p]
                            }
                        })
                        .collect();
                    return Ok(heap.alloc(RObject::$variant(out)));
                }
                _ => {}
            }
        };
    }
    extract!(Logical, r_core::object::NA_INTEGER);
    extract!(Integer, r_core::object::NA_INTEGER);
    extract!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    extract!(Raw, 0u8);
    // Complex positions out of range carry NA in both components exactly
    // as GNU's missing complex element arranges.
    if let Some(RObject::Complex(values)) = heap.object(source) {
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let out: Vec<r_core::object::RComplex> = positions
            .iter()
            .map(|p| {
                if *p == usize::MAX || *p >= values.len() {
                    r_core::object::RComplex { r: na, i: na }
                } else {
                    values[*p]
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Complex(out)));
    }
    match heap.object(source) {
        Some(RObject::String(values)) => {
            // GNU's NA_character_ sentinel is independent of the source
            // vector's first element — including when the source is empty.
            let na_text = interner.intern_string("\0NA");
            let out: Vec<_> = positions
                .iter()
                .map(|p| {
                    if *p == usize::MAX || *p >= values.len() {
                        na_text
                    } else {
                        values[*p]
                    }
                })
                .collect();
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::List(values)) => {
            // GNU's `[` extraction for generic vectors keeps the selected
            // width exactly: NA and out-of-range positions are NULL
            // elements rather than errors or dropped positions.
            let out: Vec<_> = positions
                .iter()
                .map(|p| {
                    if *p == usize::MAX || *p >= values.len() {
                        ValueId::NIL
                    } else {
                        values[*p]
                    }
                })
                .collect();
            Ok(heap.alloc(RObject::List(out)))
        }
        Some(RObject::Expression(values)) => {
            // Expression subscripting mirrors list positional semantics,
            // the result staying an expression exactly as GNU.
            let out: Vec<_> = positions
                .iter()
                .filter(|p| **p != usize::MAX && **p < values.len())
                .map(|p| values[*p])
                .collect();
            Ok(heap.alloc(RObject::Expression(out)))
        }
        _ => Err(EvalError::TypeError("subscript requires a vector")),
    }
}

/// GNU `[[` control-argument preparation: the first tagged `exact` and
/// `drop` arguments leave the subscript chain exactly as ExtractExactArg
/// and ExtractDropArg arrange. Every remaining argument is evaluated in
/// call order, with missing actuals preserved so the index lattice can
/// raise GNU's missing-subscript error rather than the generic empty-
/// argument diagnostic.
struct PreparedExtractCall {
    subscripts: Vec<ValueId>,
    pok: i32,
}

fn extract_tag_name<'a>(
    heap: &Heap,
    interner: &'a SymbolInterner,
    tag: ValueId,
) -> Option<&'a str> {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name)),
        _ => None,
    }
}

fn eval_extract_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    let value = eval(heap, interner, expr, caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    materialize_operand(heap, value)
}

/// GNU's internal asLogical scalar read for the `exact` control: logical,
/// integer, real, complex, raw and the T/F/TRUE/FALSE spellings answer a
/// truth value; empty, invalid, missing and unsupported input is NA, which
/// `[[` interprets as partial matching with warnings.
fn exact_as_logical(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    if value == ValueId::MISSING {
        return r_core::object::NA_INTEGER;
    }
    match heap.object(value) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Real(values)) => values
            .first()
            .map(|value| {
                if value.is_nan() {
                    r_core::object::NA_INTEGER
                } else if *value == 0.0 {
                    0
                } else {
                    1
                }
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Complex(values)) => values
            .first()
            .map(|value| {
                if value.r.is_nan() || value.i.is_nan() {
                    r_core::object::NA_INTEGER
                } else if value.r == 0.0 && value.i == 0.0 {
                    0
                } else {
                    1
                }
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Raw(values)) => values
            .first()
            .map(|value| if *value == 0 { 0 } else { 1 })
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::String(values)) => values
            .first()
            .map(|value| match interner.string_text(*value) {
                "TRUE" | "True" | "true" | "T" => 1,
                "FALSE" | "False" | "false" | "F" => 0,
                _ => r_core::object::NA_INTEGER,
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        _ => r_core::object::NA_INTEGER,
    }
}

fn prepare_extract_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<PreparedExtractCall, RSignal> {
    let mut subscripts = Vec::new();
    let mut exact = 1i32;
    let mut exact_seen = false;
    let mut drop_seen = false;
    let mut cursor = args;
    for position in 0..100_000 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        if position > 0 {
            let tag_name = extract_tag_name(heap, interner, tag);
            if tag_name == Some("exact") && !exact_seen {
                exact_seen = true;
                if is_missing_arg(heap, interner, car) {
                    exact = r_core::object::NA_INTEGER;
                } else {
                    let value = eval_extract_operand(heap, interner, car, caller_env)?;
                    // A literal NULL exact control is the absent control in
                    // GNU's ExtractExactArg lattice, restoring the default.
                    exact = if value == ValueId::NIL
                        || matches!(heap.object(value), Some(RObject::Nil))
                    {
                        1
                    } else {
                        exact_as_logical(heap, interner, value)
                    };
                }
            } else if tag_name == Some("drop") && !drop_seen {
                drop_seen = true;
                if !is_missing_arg(heap, interner, car) {
                    // `[[` accepts and evaluates drop, although extraction of
                    // exactly one element never uses the flag. Evaluation is
                    // still observable, so keep it in the argument lattice.
                    let _ = eval_extract_operand(heap, interner, car, caller_env)?;
                }
            } else if is_missing_arg(heap, interner, car) {
                subscripts.push(ValueId::MISSING);
            } else {
                subscripts.push(eval_extract_operand(heap, interner, car, caller_env)?);
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let pok = if exact == r_core::object::NA_INTEGER {
        -1
    } else if exact == 0 {
        1
    } else {
        0
    };
    Ok(PreparedExtractCall { subscripts, pok })
}

pub(super) fn extraction_type_name(object: Option<&RObject>) -> &'static str {
    match object {
        Some(RObject::Nil) | None => "NULL",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::Primitive(_)) => "builtin",
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::External(_)) => "externalptr",
        _ => "unknown",
    }
}

fn pairlist_cell_count(heap: &Heap, mut value: ValueId) -> usize {
    let mut count = 0usize;
    for _ in 0..100_000 {
        if value == ValueId::NIL {
            break;
        }
        match heap.object(value) {
            Some(RObject::Pairlist { cdr, .. }) => {
                count += 1;
                value = *cdr;
            }
            _ => break,
        }
    }
    count
}

/// Length of the object in the shape GNU's LENGTH macro exposes to the
/// subscript validator. Non-vector invalid subscripts still have length one,
/// so their type error wins over the zero-length validator.
fn subscript_object_length(heap: &Heap, value: ValueId) -> usize {
    if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil)) {
        return 0;
    }
    if let Some(length) = vector_length(heap, value) {
        return length;
    }
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        return pairlist_cell_count(heap, value);
    }
    1
}

fn extraction_length(heap: &Heap, value: ValueId) -> usize {
    if let Some(length) = vector_length(heap, value) {
        return length;
    }
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        return pairlist_cell_count(heap, value);
    }
    0
}

fn extraction_names(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    // Pairlist and call names live on the cell tags (GNU's getAttrib
    // synthesizes them from TAG), not in a names attribute.
    if matches!(
        heap.object(value),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        let mut names = Vec::new();
        let mut cursor = value;
        while let Some(RObject::Pairlist { tag, cdr, .. } | RObject::Language { tag, cdr, .. }) =
            heap.object(cursor)
        {
            names.push(match heap.object(*tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            cursor = *cdr;
        }
        if names.iter().any(|n| !n.is_empty()) {
            return names;
        }
    }
    get_attrib(heap, interner, value, "names")
        .map(|names| string_vec(heap, interner, names))
        .unwrap_or_default()
}

fn is_na_string_text(text: &str) -> bool {
    text == "\0NA"
}

fn invalid_negative_or_less_real(value: f64) -> RSignal {
    let message = if value <= -1.0 {
        "invalid negative subscript in get1index <real>"
    } else {
        "attempt to select less than one element in get1index <real>"
    };
    EvalError::TypeError(message).into()
}

/// GNU integerOneIndex exactly, including the length-two negative-index
/// exception that lets x[[-1]] or x[[-2]] select the one surviving element.
fn integer_one_index(index: i32, len: usize) -> Result<i64, RSignal> {
    if index > 0 {
        return Ok(i64::from(index) - 1);
    }
    if index == 0 || len < 2 {
        return Err(EvalError::TypeError(
            "attempt to select less than one element in integerOneIndex",
        )
        .into());
    }
    if len == 2 && index > -3 {
        return Ok(i64::from(2 + index));
    }
    Err(EvalError::TypeError("attempt to select more than one element in integerOneIndex").into())
}

/// GNU get1index for the `[[` lattice. The return is zero-based; negative
/// values are the no-match/ambiguous-match sentinels the caller interprets
/// according to the extracted object's type.
#[allow(clippy::too_many_arguments)]
fn gnu_get1index(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    subscript: ValueId,
    names: &[String],
    len: usize,
    pok: i32,
    recursive_position: Option<usize>,
    caller_env: ValueId,
) -> Result<i64, RSignal> {
    if subscript == ValueId::MISSING {
        return Err(EvalError::Condition("missing subscript".to_string()).into());
    }
    let subscript_len = subscript_object_length(heap, subscript);
    let position = match recursive_position {
        Some(position) => {
            if position >= subscript_len {
                return Err(EvalError::Condition(
                    "internal error in use of recursive indexing".to_string(),
                )
                .into());
            }
            position
        }
        None => {
            if subscript_len > 1 {
                return Err(EvalError::TypeError(
                    "attempt to select more than one element in get1index",
                )
                .into());
            }
            if subscript_len == 0 {
                return Err(EvalError::TypeError(
                    "attempt to select less than one element in get1index",
                )
                .into());
            }
            0
        }
    };

    match heap.object(subscript).cloned() {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            let index = values
                .get(position)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER);
            if index == r_core::object::NA_INTEGER {
                Ok(-1)
            } else {
                integer_one_index(index, len)
            }
        }
        Some(RObject::Real(values)) => {
            let value = values.get(position).copied().unwrap_or(f64::NAN);
            if value.is_nan() {
                return Ok(-1);
            }
            if value >= 1.0 {
                if value.is_finite() {
                    return Ok((value - 1.0) as i64);
                }
                return Ok(-1);
            }
            if value > -1.0 || len < 2 {
                return Err(invalid_negative_or_less_real(value));
            }
            if len == 2 && value > -3.0 {
                // GNU truncates the real before adding the length-two bias.
                return Ok(2 + value as i64);
            }
            Err(invalid_negative_or_less_real(value))
        }
        Some(RObject::String(values)) => {
            let Some(encoded) = values.get(position).copied() else {
                return Err(EvalError::Condition(
                    "internal error in use of recursive indexing".to_string(),
                )
                .into());
            };
            let key = interner.string_text(encoded).to_string();
            // NA matches nothing, and the empty string is documented as
            // "no name": neither can ever match, even when a malformed or
            // deliberately empty name exists on the object.
            if is_na_string_text(&key) || key.is_empty() {
                return Ok(-1);
            }
            let mut index = -1i64;
            for (i, name) in names.iter().enumerate() {
                if !is_na_string_text(name) && name == &key {
                    index = i as i64;
                    break;
                }
            }
            if pok != 0 && index < 0 {
                for (i, name) in names.iter().enumerate() {
                    if is_na_string_text(name) || !name.starts_with(&key) {
                        continue;
                    }
                    if index == -1 {
                        index = i as i64;
                        if pok == -1 {
                            let warning = format!("partial match of '{}' to '{}'", key, name);
                            signal_warning(heap, interner, &warning, caller_env)?;
                        }
                    } else {
                        index = -2;
                        if pok == -1 {
                            let warning =
                                format!("further partial match of '{}' to '{}'", key, name);
                            signal_warning(heap, interner, &warning, caller_env)?;
                        }
                        break;
                    }
                }
            }
            Ok(index)
        }
        Some(RObject::Symbol { name, .. }) => {
            let key = interner.symbol_name(name).to_string();
            for (i, candidate) in names.iter().enumerate() {
                if !is_na_string_text(candidate) && candidate == &key {
                    return Ok(i as i64);
                }
            }
            Ok(-1)
        }
        object => Err(EvalError::Condition(format!(
            "invalid subscript type '{}'",
            extraction_type_name(object.as_ref())
        ))
        .into()),
    }
}

fn is_recursive_extract_container(heap: &Heap, value: ValueId) -> bool {
    matches!(
        heap.object(value),
        Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
    )
}

fn is_vector_index_container(heap: &Heap, value: ValueId) -> bool {
    matches!(
        heap.object(value),
        Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
    )
}

pub(super) fn extract_element_at(heap: &mut Heap, source: ValueId, position: usize) -> EvalResult {
    if let Some(&RObject::Language { car, cdr, .. }) = heap.object(source) {
        if position == 0 {
            return Ok(car);
        }
        let mut cursor = cdr;
        for _ in 1..position {
            match heap.object(cursor) {
                Some(RObject::Pairlist { cdr: next, .. }) => cursor = *next,
                _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
            }
        }
        return match heap.object(cursor) {
            Some(RObject::Pairlist { car, .. }) => Ok(*car),
            _ => Err(EvalError::TypeError("subscript out of bounds").into()),
        };
    }
    macro_rules! extract_scalar {
        ($variant:ident) => {
            match heap.object(source) {
                Some(RObject::$variant(values)) => {
                    if position >= values.len() {
                        return Err(EvalError::TypeError("subscript out of bounds").into());
                    }
                    return Ok(heap.alloc(RObject::$variant(vec![values[position]])));
                }
                _ => {}
            }
        };
    }
    if let Some(RObject::Altrep(provider)) = heap.object(source) {
        let value = provider
            .elt_int(position)
            .ok_or(EvalError::TypeError("subscript out of bounds"))?;
        return Ok(heap.alloc(RObject::Integer(vec![value])));
    }
    extract_scalar!(Logical);
    extract_scalar!(Integer);
    extract_scalar!(Real);
    extract_scalar!(Raw);
    extract_scalar!(Complex);
    match heap.object(source) {
        Some(RObject::String(values)) => {
            if position >= values.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(heap.alloc(RObject::String(vec![values[position]])))
        }
        Some(RObject::Expression(items)) => {
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::List(items)) => {
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::Pairlist { .. }) => {
            let mut cursor = source;
            for _ in 0..position {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr: next, .. }) => cursor = *next,
                    _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, .. }) => Ok(*car),
                _ => Err(EvalError::TypeError("subscript out of bounds").into()),
            }
        }
        object => Err(EvalError::Condition(format!(
            "object of type '{}' is not subsettable",
            extraction_type_name(object)
        ))
        .into()),
    }
}

/// One non-recursive vector extraction level: resolve the scalar index,
/// apply the atomic-versus-recursive no-match rule, and unbox exactly one
/// element.
#[allow(clippy::too_many_arguments)]
fn extract_vector_level(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    subscript: ValueId,
    pok: i32,
    recursive_position: Option<usize>,
    caller_env: ValueId,
) -> EvalResult {
    let len = extraction_length(heap, source);
    let names = extraction_names(heap, interner, source);
    let offset = gnu_get1index(
        heap,
        interner,
        subscript,
        &names,
        len,
        pok,
        recursive_position,
        caller_env,
    )?;
    if offset < 0 || offset as usize >= len {
        if offset < 0 && is_recursive_extract_container(heap, source) {
            return Ok(ValueId::NIL);
        }
        return Err(EvalError::TypeError("subscript out of bounds").into());
    }
    extract_element_at(heap, source, offset as usize)
}

/// GNU's vectorIndex recursion: for a multi-element subscript, all but the
/// final element descend through recursive containers; only the final
/// position enjoys the ordinary atomic/list no-match lattice.
fn extract_vector_indexed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    subscript: ValueId,
    pok: i32,
    caller_env: ValueId,
) -> EvalResult {
    let index_len = subscript_object_length(heap, subscript);
    if index_len <= 1 {
        return extract_vector_level(heap, interner, source, subscript, pok, None, caller_env);
    }
    let mut current = source;
    for position in 0..index_len - 1 {
        if !is_vector_index_container(heap, current) {
            if position == 0 {
                return Err(EvalError::TypeError(
                    "attempt to select more than one element in vectorIndex",
                )
                .into());
            }
            return Err(EvalError::Condition(format!(
                "recursive indexing failed at level {}\n",
                position + 1
            ))
            .into());
        }
        let len = extraction_length(heap, current);
        let names = extraction_names(heap, interner, current);
        let offset = gnu_get1index(
            heap,
            interner,
            subscript,
            &names,
            len,
            pok,
            Some(position),
            caller_env,
        )?;
        if offset < 0 || offset as usize >= len {
            return Err(
                EvalError::Condition(format!("no such index at level {}\n", position + 1)).into(),
            );
        }
        current = extract_element_at(heap, current, offset as usize)?;
    }
    extract_vector_level(
        heap,
        interner,
        current,
        subscript,
        pok,
        Some(index_len - 1),
        caller_env,
    )
}

fn dimnames_margin_strings(
    heap: &Heap,
    interner: &SymbolInterner,
    dimnames: Option<ValueId>,
    margin: usize,
) -> Vec<String> {
    let Some(dimnames) = dimnames else {
        return Vec::new();
    };
    dimnames_vector_parts(heap, dimnames)
        .get(margin)
        .copied()
        .filter(|part| *part != ValueId::NIL)
        .map(|part| string_vec(heap, interner, part))
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn extract_array_indexed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    subscripts: &[ValueId],
    dims: &[usize],
    pok: i32,
    caller_env: ValueId,
) -> EvalResult {
    let dimnames = get_attrib(heap, interner, source, "dimnames");
    let mut positions = Vec::with_capacity(subscripts.len());
    for (margin, subscript) in subscripts.iter().enumerate() {
        let names = dimnames_margin_strings(heap, interner, dimnames, margin);
        let offset = gnu_get1index(
            heap,
            interner,
            *subscript,
            &names,
            dims[margin],
            pok,
            None,
            caller_env,
        )?;
        if offset < 0 || offset as usize >= dims[margin] {
            return Err(EvalError::TypeError("subscript out of bounds").into());
        }
        positions.push(offset as usize);
    }
    // Column-major linearization exactly as GNU's reverse accumulation.
    let mut offset = 0usize;
    for margin in (1..positions.len()).rev() {
        offset = (offset + positions[margin]) * dims[margin - 1];
    }
    offset += positions[0];
    extract_element_at(heap, source, offset)
}

/// Both `[.factor` and `[[.factor` restore contrasts, levels and class
/// after subsetting. Explicit drop = TRUE refactors the result afterward.
fn finish_factor_extraction(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    result: ValueId,
) -> Result<ValueId, RSignal> {
    if !class_contains(heap, interner, source, "factor") || result == ValueId::NIL {
        return Ok(result);
    }
    let mut result = result;
    for name in ["contrasts", "levels", "class"] {
        if let Some(value) = get_attrib(heap, interner, source, name)
            && get_attrib(heap, interner, result, name) != Some(value)
        {
            result =
                copy_with_attrib(heap, interner, result, name, value).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

pub fn extract_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    extract_primitive_with_dispatch(heap, interner, args, caller_env, true)
}

pub fn extract_primitive_with_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    dispatch: bool,
) -> EvalResult {
    // GNU's internal genericity exactly — classed objects dispatch their
    // `[[.class` method for `[[` while `.subset2` bypasses S3/S4 dispatch.
    let (prepared_source, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    if dispatch {
        if let Some(result) =
            s4::dispatch_primitive(heap, interner, EXTRACT, prepared_source, args, caller_env)?
        {
            return Ok(result);
        }
        let raw = raw_args(heap, args);
        if raw.len() >= 2
            && let Some(dispatched) =
                extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[[.")?
        {
            return Ok(dispatched);
        }
    }

    let prepared = prepare_extract_call(heap, interner, args, caller_env)?;
    if heap.is_dots(prepared_source) {
        return Err(EvalError::TypeError("object of type '...' is not subsettable").into());
    }
    let source = index_source(heap, prepared_source)?;
    let nsubs = prepared.subscripts.len();
    if nsubs == 0 {
        return Err(EvalError::Condition("no index specified".to_string()).into());
    }

    // GNU's NULL leniency exactly — except for a genuinely missing first
    // subscript, every subscript shape of NULL answers NULL before the
    // dimensionality lattice is consulted.
    if source == ValueId::NIL || matches!(heap.object(source), Some(RObject::Nil)) {
        if prepared.subscripts.first().copied() == Some(ValueId::MISSING) {
            return Err(EvalError::Condition("missing subscript".to_string()).into());
        }
        return Ok(ValueId::NIL);
    }

    let dims: Vec<usize> = match get_attrib(heap, interner, source, "dim") {
        Some(dim) => dim_vector_usize(heap, dim),
        None => Vec::new(),
    };
    if nsubs > 1 && nsubs != dims.len() {
        return Err(EvalError::TypeError("incorrect number of subscripts").into());
    }

    // GNU's environment extraction exactly — the exact binding answering
    // from the frame alone, no inherited lookup, a string singleton the
    // only valid subscript exactly as subscript.c arranges.
    if matches!(heap.object(source), Some(RObject::Environment { .. }))
        || source == ValueId::EMPTY_ENV
    {
        if nsubs != 1 {
            return Err(
                EvalError::TypeError("wrong arguments for subsetting an environment").into(),
            );
        }
        let key = match heap.object(prepared.subscripts[0]) {
            Some(RObject::String(values)) if values.len() == 1 => {
                interner.string_text(values[0]).to_string()
            }
            _ => {
                return Err(
                    EvalError::TypeError("wrong arguments for subsetting an environment").into(),
                );
            }
        };
        if key.is_empty() {
            return Err(EvalError::Condition(
                "attempt to use zero-length variable name".to_string(),
            )
            .into());
        }
        if source == ValueId::EMPTY_ENV {
            return Ok(ValueId::NIL);
        }
        let sym = interner.intern_symbol(&key);
        return match r_core::env::lookup_in_frame(heap, source, sym) {
            Some(binding) => environment::extracted_binding(heap, interner, binding, caller_env),
            None => Ok(ValueId::NIL),
        };
    }

    let subsettable = matches!(
        heap.object(source),
        Some(RObject::Logical(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Real(_))
            | Some(RObject::Complex(_))
            | Some(RObject::String(_))
            | Some(RObject::Raw(_))
            | Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Language { .. })
            | Some(RObject::Altrep(_))
    );
    if !subsettable {
        return Err(EvalError::Condition(format!(
            "object of type '{}' is not subsettable",
            extraction_type_name(heap.object(source))
        ))
        .into());
    }

    let result = if nsubs == 1 {
        extract_vector_indexed(
            heap,
            interner,
            source,
            prepared.subscripts[0],
            prepared.pok,
            caller_env,
        )?
    } else {
        extract_array_indexed(
            heap,
            interner,
            source,
            &prepared.subscripts,
            &dims,
            prepared.pok,
            caller_env,
        )?
    };
    finish_factor_extraction(heap, interner, source, result)
}

/// Extract elements at positions into a fresh same-type vector.
pub fn extract_positions(
    heap: &mut Heap,
    interner: &SymbolInterner,
    source: ValueId,
    positions: &[usize],
) -> Result<ValueId, RSignal> {
    let object = heap
        .object(source)
        .cloned()
        .ok_or(EvalError::TypeError("aggregate input missing"))?;
    let out = match object {
        RObject::Real(values) => RObject::Real(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::Integer(values) => RObject::Integer(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::Logical(values) => RObject::Logical(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::String(values) => RObject::String(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::Raw(values) => RObject::Raw(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::Complex(values) => RObject::Complex(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        RObject::List(values) => RObject::List(
            positions
                .iter()
                .filter_map(|i| values.get(*i).copied())
                .collect(),
        ),
        _ => return Err(EvalError::TypeError("aggregate input type").into()),
    };
    let _ = interner;
    Ok(heap.alloc(out))
}

/// Extract elements at positions from an atomic vector or list, preserving
/// type and the slice of names exactly as `[` subsetting would.
pub fn subset_positions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    positions: &[usize],
    names_attr: Option<ValueId>,
) -> Result<ValueId, EvalError> {
    let out = match heap.object(x) {
        Some(RObject::Real(vals)) => {
            heap.alloc(RObject::Real(positions.iter().map(|&i| vals[i]).collect()))
        }
        Some(RObject::Integer(vals)) => heap.alloc(RObject::Integer(
            positions.iter().map(|&i| vals[i]).collect(),
        )),
        Some(RObject::Logical(vals)) => heap.alloc(RObject::Logical(
            positions.iter().map(|&i| vals[i]).collect(),
        )),
        Some(RObject::String(vals)) => heap.alloc(RObject::String(
            positions.iter().map(|&i| vals[i]).collect(),
        )),
        Some(RObject::Complex(vals)) => heap.alloc(RObject::Complex(
            positions.iter().map(|&i| vals[i]).collect(),
        )),
        Some(RObject::Raw(vals)) => {
            heap.alloc(RObject::Raw(positions.iter().map(|&i| vals[i]).collect()))
        }
        Some(RObject::List(vals)) => {
            heap.alloc(RObject::List(positions.iter().map(|&i| vals[i]).collect()))
        }
        _ => return Err(EvalError::TypeError("split requires a vector")),
    };
    let mut result = if let Some(names_id) = names_attr
        && let Some(RObject::String(names)) = heap.object(names_id)
    {
        let sliced: Vec<_> = positions.iter().map(|&i| names[i]).collect();
        let sliced_obj = heap.alloc(RObject::String(sliced));
        copy_with_attrib(heap, interner, out, "names", sliced_obj)?
    } else {
        out
    };
    // GNU's class lattice exactly — split groups riding the class and
    // levels of the source exactly as the subsetting arrangement arranges.
    let attrib = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    let mut acursor = attrib;
    for _ in 0..10_000 {
        if acursor == ValueId::NIL {
            break;
        }
        let parts = match heap.object(acursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        match parts {
            Some((car, cdr, tag)) => {
                let aname = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                if let Some(aname) = aname
                    && !matches!(aname.as_str(), "names" | "dim" | "dimnames")
                {
                    result = copy_with_attrib(heap, interner, result, &aname, car)?;
                }
                acursor = cdr;
            }
            None => break,
        }
    }
    Ok(result)
}

/// GNU's coordinate-matrix resolution shared by subsetting and
/// replacement exactly: an index matrix whose column count matches the
/// array's dimensionality treats each row as coordinates — numeric
/// entries striding column-major, character entries matching dimnames
/// per margin, NA propagating, unmatched characters the subscript error.
/// Answers None when the index is not a coordinate matrix for the source.
pub fn coordinate_positions(
    heap: &Heap,
    interner: &SymbolInterner,
    source: ValueId,
    index: ValueId,
) -> Result<Option<Vec<usize>>, RSignal> {
    // GNU's coordinate discipline exactly — numeric or character index
    // matrices only; logical matrices read as the linear element mask.
    if !matches!(
        heap.object(index),
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) | Some(RObject::String(_))
    ) {
        return Ok(None);
    }
    let (idim, sdim) = match (
        get_attrib(heap, interner, index, "dim"),
        get_attrib(heap, interner, source, "dim"),
    ) {
        (Some(a), Some(b)) => (a, b),
        _ => return Ok(None),
    };
    let index_dims: Vec<usize> = match heap.object(idim) {
        Some(RObject::Integer(v)) => v.iter().map(|x| (*x).max(0) as usize).collect(),
        _ => return Ok(None),
    };
    let source_dims: Vec<usize> = match heap.object(sdim) {
        Some(RObject::Integer(v)) => v.iter().map(|x| (*x).max(0) as usize).collect(),
        _ => return Ok(None),
    };
    if index_dims.len() != 2 || source_dims.is_empty() || index_dims[1] != source_dims.len() {
        return Ok(None);
    }
    let nrows = index_dims[0];
    let ncols = index_dims[1];
    let strides: Vec<usize> = {
        let mut st = Vec::with_capacity(source_dims.len());
        let mut acc = 1usize;
        for d in &source_dims {
            st.push(acc);
            acc *= d;
        }
        st
    };
    let dimnames_parts: Vec<Vec<String>> = match get_attrib(heap, interner, source, "dimnames") {
        Some(dn) => match heap.object(dn) {
            Some(RObject::List(parts)) => parts
                .iter()
                .map(|part| match heap.object(*part) {
                    Some(RObject::String(entries)) => entries
                        .iter()
                        .map(|e| interner.string_text(*e).to_string())
                        .collect(),
                    _ => Vec::new(),
                })
                .collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let is_char = matches!(heap.object(index), Some(RObject::String(_)));
    let mut positions: Vec<usize> = Vec::with_capacity(nrows);
    for r in 0..nrows {
        let mut linear: usize = 0;
        let mut row_na = false;
        for k in 0..ncols {
            let cell_flat = k * nrows + r;
            if is_char {
                let text = match heap.object(index) {
                    Some(RObject::String(vals)) => vals
                        .get(cell_flat)
                        .map(|v| interner.string_text(*v).to_string())
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                if text == "\0NA" {
                    row_na = true;
                    break;
                }
                let names = dimnames_parts.get(k).cloned().unwrap_or_default();
                if names.is_empty() {
                    return Err(EvalError::TypeError("subscript out of bounds").into());
                }
                match names.iter().position(|n| *n == text && !n.is_empty()) {
                    Some(pos) => linear += pos * strides[k],
                    None => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            } else {
                let raw = match heap.object(index) {
                    Some(RObject::Integer(vals)) => vals.get(cell_flat).copied().map(|v| v as i64),
                    Some(RObject::Real(vals)) => vals
                        .get(cell_flat)
                        .copied()
                        .map(|v| if v.is_nan() { i64::MIN } else { v as i64 }),
                    _ => None,
                };
                match raw {
                    Some(v) if v == i64::MIN || v == r_core::object::NA_INTEGER as i64 => {
                        row_na = true;
                        break;
                    }
                    Some(v) if v >= 1 => {
                        let coord = (v - 1) as usize;
                        if coord >= source_dims[k] {
                            return Err(EvalError::TypeError("subscript out of bounds").into());
                        }
                        linear += coord * strides[k];
                    }
                    _ => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            }
        }
        positions.push(if row_na { usize::MAX } else { linear });
    }
    Ok(Some(positions))
}

#[cfg(test)]
mod unique_name_tests {
    #[test]
    fn future_labels_are_reserved_across_duplicate_runs() {
        let input = ["a", "a", "a.1", "a", "a.1", "a.2", "a", "a.1.1"];
        assert_eq!(
            super::make_unique_names(&input.map(str::to_owned)),
            ["a", "a.3", "a.1", "a.4", "a.1.2", "a.2", "a.5", "a.1.1"]
        );
    }
}
