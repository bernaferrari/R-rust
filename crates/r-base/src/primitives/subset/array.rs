use super::super::*;

/// GNU's integer array-margin subscript rules: zeroes drop, all-negative
/// selections complement, positive out-of-range is an error (unlike the
/// stretching one-dimensional vector path), and NA may never mix with
/// negatives.
pub(super) fn array_integer_positions(
    values: &[i32],
    extent: usize,
) -> Result<Vec<usize>, RSignal> {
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

struct ArrayMarginContext<'a> {
    object: ValueId,
    margin: usize,
    extent: usize,
    dimnames_present: bool,
    margin_names: Option<&'a [String]>,
}

/// Evaluate one array-margin subscript into zero-based positions, with
/// `usize::MAX` carrying the NA-element sentinel exactly as the vector
/// extraction code already arranges.
fn array_margin_positions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    ctx: &ArrayMarginContext<'_>,
    raw: ValueId,
    caller_env: ValueId,
) -> Result<Vec<usize>, RSignal> {
    let ArrayMarginContext {
        object,
        margin,
        extent,
        dimnames_present,
        margin_names,
    } = *ctx;
    if raw == ValueId::MISSING {
        return Ok((0..extent).collect());
    }
    let evaluated = eval(heap, interner, raw, caller_env)?;
    let evaluated = force_if_promise(heap, interner, evaluated)?;
    let evaluated = materialize_operand(heap, evaluated)?;
    if evaluated == ValueId::NIL || matches!(heap.object(evaluated), Some(RObject::Nil)) {
        return Ok(Vec::new());
    }
    match heap.object(evaluated).cloned() {
        Some(RObject::Integer(values)) => {
            if let Some(&maximum) = values.iter().max()
                && maximum > 0
                && maximum as usize > extent
            {
                return Err(subassign::array_bounds_error(
                    heap,
                    interner,
                    object,
                    margin,
                    RObject::Real(vec![f64::from(maximum)]),
                    caller_env,
                ));
            }
            array_integer_positions(&values, extent)
        }
        Some(RObject::Real(values)) => {
            // Check numeric upper bound before integer truncation so out-of-bounds
            // reports the exact offending maximum in `subscriptOutOfBoundsError`.
            let max_pos = values
                .iter()
                .copied()
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(f64::trunc)
                .fold(0.0f64, f64::max);
            if max_pos > extent as f64 {
                return Err(subassign::array_bounds_error(
                    heap,
                    interner,
                    object,
                    margin,
                    RObject::Real(vec![max_pos]),
                    caller_env,
                ));
            }
            // GNU coerces the real margin to integer before the integer
            // path — truncation toward zero, non-finite values NA.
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
        Some(RObject::Logical(values)) => array_logical_positions(&values, extent),
        Some(RObject::String(values)) => {
            if !dimnames_present {
                return Err(
                    EvalError::Condition("no 'dimnames' attribute for array".to_string()).into(),
                );
            }
            let names = margin_names.unwrap_or(&[]);
            let mut positions = Vec::with_capacity(values.len());
            for value in values {
                let text = interner.string_text(value).to_string();
                if text == "\0NA" || text.is_empty() {
                    return Err(subassign::array_bounds_error(
                        heap,
                        interner,
                        object,
                        margin,
                        RObject::String(vec![value]),
                        caller_env,
                    ));
                }
                match names
                    .iter()
                    .position(|name| !name.is_empty() && name == &text)
                {
                    Some(position) => positions.push(position),
                    None => {
                        return Err(subassign::array_bounds_error(
                            heap,
                            interner,
                            object,
                            margin,
                            RObject::String(vec![value]),
                            caller_env,
                        ));
                    }
                }
            }
            Ok(positions)
        }
        _ => Err(EvalError::Condition("invalid subscript type".to_string()).into()),
    }
}

pub(super) fn dim_vector_usize(heap: &Heap, dim: ValueId) -> Vec<usize> {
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

pub(super) fn dimnames_vector_parts(heap: &Heap, dimnames: ValueId) -> Vec<ValueId> {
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
/// retained index maps original margin positions; `None` means the
/// undropped vector copies the attribute object unchanged.
pub(super) fn copy_dim_vector_names(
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

/// GNU's DropDims rules over the freshly constructed array subset. The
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

// With an omitted row subscript each selected column is already a
// contiguous slice. Copy it directly and leave dimnames and drop handling
// to the normal array path. Missing columns and ALTREP use extract_elements.
fn whole_columns(
    heap: &Heap,
    object: ValueId,
    dims: &[usize],
    columns: &[usize],
    len: usize,
) -> Option<RObject> {
    let &[rows, width] = dims else { return None };
    if columns.iter().any(|&i| i >= width) {
        return None;
    }
    fn gather<T: Copy>(values: &[T], rows: usize, columns: &[usize], len: usize) -> Option<Vec<T>> {
        let mut out = Vec::with_capacity(len);
        for &col in columns {
            let start = col.checked_mul(rows)?;
            out.extend_from_slice(values.get(start..start.checked_add(rows)?)?);
        }
        Some(out)
    }
    Some(match heap.object(object)? {
        RObject::Real(x) => RObject::Real(gather(x, rows, columns, len)?),
        RObject::Integer(x) => RObject::Integer(gather(x, rows, columns, len)?),
        RObject::Logical(x) => RObject::Logical(gather(x, rows, columns, len)?),
        _ => return None,
    })
}

/// N-dimensional array subsetting exactly as GNU's ArraySubset shape:
/// per-margin integer/logical/character subscripts resolve independently,
/// extraction walks column-major, the full selected dim array is built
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
        // A missing subscript selects the whole margin without looking up
        // labels. In particular, don't allocate a String per matrix row.
        let names = if *raw == ValueId::MISSING {
            None
        } else {
            strings_of_part(heap, interner, part)
        };
        let ctx = ArrayMarginContext {
            object,
            margin,
            extent: *extent,
            dimnames_present: source_dimnames != ValueId::NIL,
            margin_names: names.as_deref(),
        };
        selections.push(array_margin_positions(
            heap, interner, &ctx, *raw, caller_env,
        )?);
    }

    let result_len = selections
        .iter()
        .try_fold(1usize, |acc, selection| acc.checked_mul(selection.len()))
        .ok_or(EvalError::Condition("allocation is too large".to_string()))
        .map_err(RSignal::from)?;
    let extracted = if subscripts.len() == 2
        && subscripts[0] == ValueId::MISSING
        && let Some(values) = whole_columns(heap, object, &dims, &selections[1], result_len)
    {
        heap.alloc(values)
    } else {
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
        extract_elements(heap, interner, object, &positions).map_err(RSignal::from)?
    };

    // Ordinary row and column slices already have their final vector
    // storage. With no labels to carry, attaching dimensions and immediately
    // removing them in DropDims would copy the payload several times.
    if drop
        && source_dimnames == ValueId::NIL
        && selections.len() == 2
        && selections.iter().any(|margin| margin.len() == 1)
    {
        return Ok(extracted);
    }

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

/// Multi-subscript entry point: data.frames retain their column-list
/// extraction semantics while true arrays route through GNU's dimensional
/// machinery. Dimensionless objects reject exactly as GNU's default path.
pub(super) fn multi_subscript_subset(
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
