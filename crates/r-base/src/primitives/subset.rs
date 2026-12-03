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
            if car != ValueId::MISSING {
                let value = eval(heap, interner, car, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                drop = subset_drop_truth(heap, interner, value);
            }
        } else {
            subscripts.push(car);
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
    for (index, cls) in classes.iter().enumerate() {
        let name = format!("{prefix}{cls}");
        let sym = interner.intern_symbol(&name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
            let method = binding.value;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                // GNU's primitive-method dispatch exactly: `[` and `[[`
                // are internal generics, so the selected method runs with
                // the same dispatch state UseMethod would have pushed —
                // the generic's own name, not the `[.` method-lookup
                // prefix, and the class suffixes still available to a
                // nested NextMethod walk.
                let generic = prefix.strip_suffix('.').unwrap_or(prefix).to_string();
                let remaining = classes[index + 1..].to_vec();
                heap.eval.s3_dispatch.push((generic, source, remaining));
                // The original argument chain rides the method call
                // exactly as GNU arranges — the object pre-forced, the
                // subscripts lazy with their tags untouched.
                let head = heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                });
                let call = heap.alloc(RObject::Language {
                    car: head,
                    cdr: args,
                    tag: ValueId::NIL,
                });
                let result = eval(heap, interner, call, caller_env);
                heap.eval.s3_dispatch.pop();
                return Ok(Some(force_if_promise(heap, interner, result?)?));
            }
        }
    }
    Ok(None)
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
    if dispatch
        && let Some(result) =
            s4::dispatch_primitive(heap, interner, SUBSET, prepared_source, args, caller_env)?
    {
        return Ok(result);
    }
    let raw_count = raw_args(heap, args).len();
    if raw_count >= 2
        && let Some(dispatched) =
            extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[.")?
    {
        return Ok(dispatched);
    }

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
            subset_impl(heap, interner, prepared_source, index)?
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

    // The migration slice still owns factor extraction natively (GNU keeps
    // it in the `[.factor` closure): levels and class ride the subset, and
    // an explicit drop=TRUE re-factors away unused levels.
    let histogram_without_method = get_attrib(heap, interner, prepared_source, "class")
        .is_some_and(|class| string_vec(heap, interner, class).iter().any(|name| name == "histogram"));
    if result != ValueId::NIL
        && get_attrib(heap, interner, prepared_source, "class").is_some()
        && !histogram_without_method
    {
        if let Some(levels) = get_attrib(heap, interner, prepared_source, "levels")
            && get_attrib(heap, interner, result, "levels").is_none()
        {
            result = copy_with_attrib(heap, interner, result, "levels", levels)
                .map_err(RSignal::from)?;
        }
        if let Some(cls) = get_attrib(heap, interner, prepared_source, "class")
            && get_attrib(heap, interner, result, "class").is_none()
        {
            result =
                copy_with_attrib(heap, interner, result, "class", cls).map_err(RSignal::from)?;
        }
        if prepared.drop_supplied
            && prepared.drop
            && is_factor(heap, interner, prepared_source)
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
     -> Result<Vec<usize>, RSignal> {
        if raw_index == ValueId::MISSING {
            return Ok((0..extent).collect());
        }
        let evaluated = eval(heap, interner, raw_index, caller_env)?;
        let evaluated = force_if_promise(heap, interner, evaluated)?;
        match heap.object(evaluated) {
            Some(RObject::Integer(values)) => Ok(values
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
                .collect()),
            Some(RObject::Real(values)) => Ok(values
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
                .collect()),
            Some(RObject::Logical(values)) if values.is_empty() => Ok(Vec::new()),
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
                Ok(positions)
            }
            Some(RObject::String(values)) => Ok(values
                .iter()
                .map(|v| {
                    let text = interner.string_text(*v).to_string();
                    names.iter().position(|n| n == &text).unwrap_or(usize::MAX)
                })
                .collect()),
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
    let rows_raw = resolve(heap, interner, raw[1], nrow, &row_name_texts)?;
    let rows = complement(rows_raw, nrow);
    let cols_raw = resolve(heap, interner, raw[2], ncol, &col_names)?;
    let cols = complement(cols_raw, ncol);
    // drop semantics: an explicit third margin argument drop=FALSE keeps
    // the frame exactly as GNU.
    let drop = match raw.get(3) {
        Some(expr) if *expr != ValueId::MISSING => {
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
    let mut frame = build_data_frame(heap, interner, columns, names)?;
    let mut source_attributes = heap.get(object).map_or(ValueId::NIL, |slot| slot.attrib);
    while let Some((value, next, tag)) = pairlist_parts(heap, source_attributes) {
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let name = interner.symbol_name(*name).to_owned();
            if name == "class"
                || (raw[2] == ValueId::MISSING && !matches!(name.as_str(), "names" | "row.names"))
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
                    let texts: Vec<_> = selected
                        .iter()
                        .map(|v| {
                            if *v == r_core::object::NA_INTEGER {
                                interner.intern_string("NA")
                            } else {
                                interner.intern_string(&v.to_string())
                            }
                        })
                        .collect();
                    heap.alloc(RObject::String(texts))
                } else {
                    heap.alloc(RObject::Integer(selected))
                };
                return copy_with_attrib(heap, interner, frame, "row.names", rn_obj)
                    .map_err(RSignal::from);
            }
            _ => {
                let source_names = string_vec(heap, interner, source_rn);
                if !source_names.is_empty() {
                    let selected: Vec<r_core::intern::InternedStr> = rows
                        .iter()
                        .map(|r| {
                            let text = if *r == usize::MAX {
                                "\0NA".to_string()
                            } else {
                                source_names
                                    .get(*r)
                                    .cloned()
                                    .unwrap_or_else(|| (r + 1).to_string())
                            };
                            interner.intern_string(&text)
                        })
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
    matches!(names, [first, count] if *first == r_core::object::NA_INTEGER && *count != 0)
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
        if first == ValueId::MISSING {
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
        let mut result = subsetted;
        if let Some(levels) = get_attrib(heap, interner, object, "levels") {
            result = copy_with_attrib(heap, interner, result, "levels", levels)
                .map_err(RSignal::from)?;
        }
        if let Some(class) = get_attrib(heap, interner, object, "class") {
            result =
                copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from)?;
        }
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
                    for i in 0..extent {
                        let flag = values[i % values.len().max(1)];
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
        if raw_index == ValueId::MISSING {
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
    // data.frame single-index subsetting selects COLUMNS, not elements —
    // the frame structure rebuilds over the selection exactly as GNU.
    if let Some((_, ncol)) = data_frame_shape(heap, interner, source) {
        let names_id = get_attrib(heap, interner, source, "names");
        let col_names: Vec<String> = match names_id {
            Some(id) => string_vec(heap, interner, id),
            None => Vec::new(),
        };
        let positions: Vec<usize> = match heap.object(index) {
            Some(RObject::String(values)) => values
                .iter()
                .filter_map(|v| {
                    let text = interner.string_text(*v).to_string();
                    col_names.iter().position(|n| *n == text)
                })
                .collect(),
            Some(RObject::Real(values)) => values
                .iter()
                .filter(|v| !v.is_nan() && **v >= 1.0)
                .map(|v| (*v as usize) - 1)
                .filter(|p| *p < ncol)
                .collect(),
            Some(RObject::Integer(values)) => values
                .iter()
                .filter(|v| **v >= 1 && **v != r_core::object::NA_INTEGER)
                .map(|v| (*v as usize) - 1)
                .filter(|p| *p < ncol)
                .collect(),
            _ => Vec::new(),
        };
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
        return build_data_frame(heap, interner, selected, selected_names);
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
    let source_length = vector_length(heap, source)
        .ok_or(EvalError::TypeError("subscript requires a vector"))
        .map_err(RSignal::from)?;
    let selection = match heap.object(index) {
        Some(RObject::Integer(values)) => {
            if values
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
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
            let mut positions = Vec::new();
            let extent = source_length.max(values.len());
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
            let source_names = get_attrib(heap, interner, source, "names");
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
fn language_from_subset_list(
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

pub fn extract_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — classed objects dispatch their
    // `[[.class` method exactly as the `[` lattice arranges.
    let (prepared_source, args) = prepare_first_operand(heap, interner, args, caller_env)?;
    let raw = raw_args(heap, args);
    if raw.len() >= 2
        && let Some(dispatched) =
            extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[[.")?
    {
        return Ok(dispatched);
    }
    // GNU's factor drop arrangement exactly — extraction with drop = TRUE
    // on a factor re-factors the result, unused levels vanishing exactly
    // as [.factor arranges.
    {
        let rawv = raw_args(heap, args);
        if rawv.len() >= 2 {
            let mut drop_flag = false;
            let mut index_slots = 0usize;
            {
                let mut cursor = args;
                let mut position = 0usize;
                for _ in 0..16 {
                    if cursor == ValueId::NIL {
                        break;
                    }
                    let parts = match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
                        _ => None,
                    };
                    match parts {
                        Some((car, cdr, tag)) => {
                            position += 1;
                            let tag_name = match heap.object(tag) {
                                Some(RObject::Symbol { name, .. }) => {
                                    Some(interner.symbol_name(*name).to_string())
                                }
                                _ => None,
                            };
                            if tag_name.as_deref() == Some("drop") {
                                let evaluated = eval(heap, interner, car, caller_env)?;
                                let evaluated = force_if_promise(heap, interner, evaluated)?;
                                drop_flag = matches!(heap.object(evaluated), Some(RObject::Logical(v)) if v.first().copied().unwrap_or(0) != 0);
                            } else if position == 2 {
                                index_slots += 1;
                            }
                            cursor = cdr;
                        }
                        _ => break,
                    }
                }
            }
            if drop_flag && index_slots == 1 {
                let object = eval(heap, interner, rawv[0], caller_env)?;
                let object = force_if_promise(heap, interner, object)?;
                let is_factor = class_contains(heap, interner, object, "factor");
                if is_factor {
                    return droplevels_impl(heap, interner, object);
                }
            }
        }
    }
    // GNU's multi-index extraction exactly: additional subscripts count
    // the array dimensions, the linear position computing column-major
    // through the dim strides.
    let raw_count = raw_args(heap, args).len();
    if raw_count > 2 {
        let all_operands = eval_args(heap, interner, args, caller_env, raw_count)?;
        let dims: Vec<usize> = match get_attrib(heap, interner, all_operands[0], "dim") {
            Some(d) => match heap.object(d) {
                Some(RObject::Integer(v)) => v.iter().map(|x| (*x).max(0) as usize).collect(),
                Some(RObject::Real(v)) => v.iter().map(|x| (*x as i64).max(0) as usize).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        if dims.len() >= raw_count - 1 {
            let indices: Vec<i64> = all_operands[1..]
                .iter()
                .map(|op| match heap.object(*op) {
                    Some(RObject::Real(v)) if !v.is_empty() => v[0] as i64,
                    Some(RObject::Integer(v)) if !v.is_empty() => v[0] as i64,
                    _ => 0,
                })
                .collect();
            let mut linear: i64 = 0;
            let mut stride: i64 = 1;
            for (k, idx) in indices.iter().enumerate() {
                linear += (idx - 1) * stride;
                stride *= dims.get(k).copied().unwrap_or(0) as i64;
            }
            let one = heap.alloc(RObject::Integer(vec![(linear + 1) as i32]));
            let inner = heap.alloc(RObject::Pairlist {
                car: one,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let pair = heap.alloc(RObject::Pairlist {
                car: all_operands[0],
                cdr: inner,
                tag: ValueId::NIL,
            });
            return extract_primitive(heap, interner, pair, caller_env);
        }
    }
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's environment extraction exactly — the exact binding answering
    // from the frame alone, no inherited lookup, a string singleton the
    // only valid subscript exactly as subscript.c arranges.
    if matches!(heap.object(operands[0]), Some(RObject::Environment { .. }))
        || operands[0] == ValueId::EMPTY_ENV
    {
        let key = match heap.object(operands[1]) {
            Some(RObject::String(v)) if v.len() == 1 => interner.string_text(v[0]).to_string(),
            _ => {
                return Err(
                    EvalError::TypeError("wrong arguments for subsetting an environment").into(),
                );
            }
        };
        if operands[0] == ValueId::EMPTY_ENV {
            return Ok(ValueId::NIL);
        }
        let sym = interner.intern_symbol(&key);
        return match r_core::env::lookup_in_frame(heap, operands[0], sym) {
            Some(binding) => read_binding(heap, interner, binding, caller_env),
            None => Ok(ValueId::NIL),
        };
    }
    // GNU's NULL extraction exactly — every subscript of NULL answering
    // NULL, no bounds lattice applying.
    if operands[0] == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    // GNU's recursive subscripting exactly — a multi-element index
    // descending elementwise exactly as subscript.c arranges, each
    // position extracting one level deeper exactly as x[[c(1,1)]].
    let recursion: Vec<i64> = match heap.object(operands[1]) {
        Some(RObject::Real(v)) if v.len() > 1 => v.iter().map(|x| *x as i64).collect(),
        Some(RObject::Integer(v)) if v.len() > 1 => v.iter().map(|x| *x as i64).collect(),
        _ => Vec::new(),
    };
    if recursion.len() > 1 {
        let mut current = operands[0];
        for position in recursion {
            let one = heap.alloc(RObject::Integer(vec![position as i32]));
            let inner = heap.alloc(RObject::Pairlist {
                car: one,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let pair = heap.alloc(RObject::Pairlist {
                car: current,
                cdr: inner,
                tag: ValueId::NIL,
            });
            current = extract_primitive(heap, interner, pair, caller_env)?;
        }
        return Ok(current);
    }
    // Character indices resolve through the names attribute exactly as
    // GNU's exact-name matching.
    let index_value = match heap.object(operands[1]) {
        Some(RObject::Real(v)) if !v.is_empty() => v[0] as i64,
        Some(RObject::Integer(v)) if !v.is_empty() => v[0] as i64,
        Some(RObject::String(_)) => {
            let key = string_operand(heap, interner, operands[1]).unwrap_or_default();
            let names: Vec<String> = match get_attrib(heap, interner, operands[0], "names") {
                Some(n) => string_vec(heap, interner, n),
                None => Vec::new(),
            };
            match names.iter().position(|n| n == &key) {
                Some(pos) => (pos + 1) as i64,
                // GNU's exact-name discipline: an absent key in a list
                // answers NULL — the is.null probe every defensive
                // extraction idiom keys on — while atomic vectors error
                // exactly as their stricter contract arranges.
                None if matches!(heap.object(operands[0]), Some(RObject::List(_))) => {
                    return Ok(ValueId::NIL);
                }
                None => return Err(EvalError::TypeError("subscript out of bounds").into()),
            }
        }
        _ => return Err(EvalError::TypeError("extraction index must be scalar numeric").into()),
    };
    if index_value < 1 {
        return Err(EvalError::TypeError("extraction requires positive indices").into());
    }
    let position = (index_value - 1) as usize;
    // Language extraction: position zero is the operator itself, further
    // positions walk the argument chain exactly as GNU's call indexing.
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(operands[0]).cloned() {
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
            match heap.object(operands[0]) {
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
    extract_scalar!(Logical);
    extract_scalar!(Integer);
    extract_scalar!(Real);
    extract_scalar!(Raw);
    extract_scalar!(Complex);
    match heap.object(operands[0]) {
        Some(RObject::String(values)) => {
            if position >= values.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(heap.alloc(RObject::String(vec![values[position]])))
        }
        Some(RObject::Expression(items)) => {
            // Expression extraction unboxes exactly as list extraction.
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::List(items)) => {
            // List extraction unboxes: the element itself, exactly GNU.
            if position >= items.len() {
                return Err(EvalError::TypeError("subscript out of bounds").into());
            }
            Ok(items[position])
        }
        Some(RObject::Pairlist { .. }) => {
            // Pairlist extraction walks the chain exactly as GNU — dots
            // pairlists read their cells positionally.
            let mut cursor = operands[0];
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
        _ => Err(EvalError::TypeError("extraction requires a vector").into()),
    }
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
