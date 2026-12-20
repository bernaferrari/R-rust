use super::super::*;
use super::array::{
    copy_dim_vector_names, dim_vector_usize, dimnames_vector_parts, multi_subscript_subset,
};
use super::call::{
    compact_subset, index_source, is_missing_arg, prepare_first_operand, prepare_subset_call,
};
use super::dataframe::{frame_columns, make_unique_names};
use super::extract::{extraction_type_name, finish_factor_extraction};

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
        && let Some(result) = s4::dispatch_primitive(
            heap,
            interner,
            PrimitiveId::SUBSET,
            prepared_source,
            args,
            caller_env,
        )?
    {
        return Ok(result);
    }
    if heap.is_dots(prepared_source) {
        return Err(EvalError::TypeError("object of type '...' is not subsettable").into());
    }
    let arguments = raw_args(heap, args);
    if dispatch
        && arguments.len() >= 2
        && let Some(dispatched) =
            extract_s3_dispatch(heap, interner, prepared_source, args, caller_env, "[.")?
    {
        return Ok(dispatched);
    }

    if matches!(
        heap.object(prepared_source),
        Some(
            RObject::Primitive(_)
                | RObject::Closure { .. }
                | RObject::Environment { .. }
                | RObject::Symbol { .. }
        )
    ) {
        // Default subsetting forces indices (including drop) before
        // rejecting the source, even for empty or multidimensional calls.
        let kind = extraction_type_name(heap.object(prepared_source));
        for expr in arguments.into_iter().skip(1) {
            if !is_missing_arg(heap, interner, expr) {
                let value = eval(heap, interner, expr, caller_env)?;
                force_if_promise(heap, interner, value)?;
            }
        }
        return Err(
            EvalError::Condition(format!("object of type '{kind}' is not subsettable")).into(),
        );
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
    // duplicates the object; otherwise the linear extraction path
    // handles positional, negative, logical, character and matrix-index
    // forms exactly as VectorSubset arranges.
    let mut result = match prepared.subscripts.first().copied() {
        None | Some(ValueId::MISSING) => prepared_source,
        Some(raw_index) => {
            let index = eval(heap, interner, raw_index, caller_env)?;
            let index = force_if_promise(heap, interner, index)?;
            // A unit-stride compact subscript describes a slice directly.
            // Avoid materializing both an integer vector and a position map.
            if let Some(RObject::Altrep(provider)) = heap.object(index)
                && let Some(seq) = provider.compact_integer_sequence()
                && seq.increment() == 1
                && let Some(first) = provider.elt_int(0)
                && first > 0
                && heap.get(index).is_some_and(|s| s.attrib == ValueId::NIL)
                && heap
                    .get(prepared_source)
                    .is_some_and(|s| s.attrib == ValueId::NIL)
                && let Some(RObject::Real(values)) = heap.object(prepared_source)
                && let Some(slice) = values
                    .get(first as usize - 1..)
                    .and_then(|s| s.get(..provider.len()))
            {
                heap.check_numerical_limits()?;
                heap.check_allocation(slice.len(), size_of::<f64>())?;
                return Ok(heap.alloc(RObject::Real(slice.to_vec())));
            }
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

/// Diagonal extent parsing exactly as diag.c's asInteger validation
/// arranges — NA, non-finite and oversized values rejected before the
/// negative check.
pub(in crate::primitives) fn parse_diag_dim(
    heap: &Heap,
    v: ValueId,
    label: &str,
) -> Result<usize, RSignal> {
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

    // Equal lengths need neither recycling nor a position map. Classed
    // or named vectors still go through attribute-aware extraction.
    if let Some(RObject::Logical(mask)) = heap.object(index)
        && let Some(RObject::Real(v)) = heap.object(source)
        && mask.len() == v.len()
        && heap
            .get(source)
            .is_some_and(|s| !s.flags.s4() && s.attrib == ValueId::NIL)
        && heap.get(index).is_some_and(|s| s.attrib == ValueId::NIL)
    {
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let values = super::compact_mask(
            heap,
            mask,
            |flag| flag != 0,
            |i, flag| {
                if flag == r_core::object::NA_INTEGER {
                    na
                } else {
                    v[i]
                }
            },
        )?;
        return Ok(heap.alloc(RObject::Real(values)));
    }

    // A complete logical selection preserves the values and names.
    // Skip the position map and the second gather for a names vector.
    if let Some(RObject::Logical(mask)) = heap.object(index)
        && let Some(RObject::Real(v)) = heap.object(source)
        && mask.len() == v.len()
        && mask.iter().all(|&keep| keep == 1)
        && let Some(slot) = heap.get(source)
        && !slot.flags.s4()
        && (slot.attrib == ValueId::NIL
            || (matches!(get_attrib(heap, interner, source, "names").and_then(|names| heap.object(names)),
                  Some(RObject::String(names)) if names.len() == mask.len())
                && r_core::attrib::has_attribute_count(heap, source, 1)))
    {
        heap.check_allocation(v.len(), size_of::<f64>())?;
        let selected = heap.alloc(RObject::Real(v.clone()));
        copy_shallow_attributes(heap, source, selected);
        return Ok(selected);
    }

    enum Selection {
        /// Explicit 0-based positions; usize::MAX encodes an NA element.
        Positions(Vec<usize>),
        /// Positions to exclude (0-based, no duplicates required).
        Excluding(Vec<usize>),
    }
    if let Some(positions) = coordinate_positions(heap, interner, source, index)? {
        let extracted =
            extract_elements(heap, interner, source, &positions).map_err(RSignal::from)?;
        // GNU's coordinate extraction on a 1D array carries dimnames[[1]]
        // onto the extracted vector (reg-tests-2.R:1624, PR#937).
        if let Some(dim) = get_attrib(heap, interner, source, "dim")
            && dim_vector_usize(heap, dim).len() == 1
            && let Some(dimnames) = get_attrib(heap, interner, source, "dimnames")
            && let Some(names_id) = dimnames_vector_parts(heap, dimnames)
                .first()
                .copied()
                .filter(|part| *part != ValueId::NIL)
            && let Some(RObject::String(source_names)) = heap.object(names_id).cloned()
            && !source_names.is_empty()
        {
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
        return Ok(extracted);
    }
    // GNU's `[.data.frame` matrix escape exactly — a matrix single index
    // never selects columns but coerces the frame through as.matrix and
    // indexes the result ("desperate measures"). The logical full-size
    // mask arranges positions column-major with NA reading NA exactly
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
        // GNU's as.matrix type rules exactly — any character or factor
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
            let mut seen = std::collections::HashSet::new();
            while cursor != ValueId::NIL && seen.insert(cursor) {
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
    // list of the selected cars, the node tags becoming the names vector.
    // (`[[` has the separate pairlist extraction path below.)
    if matches!(heap.object(source), Some(RObject::Pairlist { .. })) {
        let mut elements = Vec::new();
        let mut tag_texts = Vec::new();
        let mut cursor = source;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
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
    let index = materialize_operand(heap, index)?;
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
        Selection::Excluding(mut excluded) => {
            // Visit each retained run once, even with duplicate, unordered
            // or out-of-bounds exclusions. Named vectors still need positions.
            excluded.retain(|&i| i < source_length);
            if !excluded.is_sorted() {
                excluded.sort_unstable();
            }
            excluded.dedup();
            let len = source_length - excluded.len();
            let runs = excluded
                .iter()
                .copied()
                .chain([source_length])
                .scan(0, |start, end| {
                    let range = *start..end;
                    *start = end + 1;
                    Some(range)
                });
            if let Some(slot) = heap.get(source)
                && slot.attrib == ValueId::NIL
            {
                fn gather<T: Copy>(
                    values: &[T],
                    len: usize,
                    runs: impl Iterator<Item = std::ops::Range<usize>>,
                ) -> Vec<T> {
                    let mut out = Vec::with_capacity(len);
                    for run in runs {
                        out.extend_from_slice(&values[run]);
                    }
                    out
                }
                match &slot.body {
                    RObject::Real(values) => {
                        heap.check_allocation(len, size_of::<f64>())?;
                        return Ok(heap.alloc(RObject::Real(gather(values, len, runs))));
                    }
                    RObject::Integer(values) => {
                        heap.check_allocation(len, size_of::<i32>())?;
                        return Ok(heap.alloc(RObject::Integer(gather(values, len, runs))));
                    }
                    _ => {}
                }
            }
            heap.check_allocation(len, size_of::<usize>())?;
            let mut positions = Vec::with_capacity(len);
            positions.extend(runs.flatten());
            positions
        }
    };

    let mut extracted =
        extract_elements(heap, interner, source, &positions).map_err(RSignal::from)?;
    // GNU's ExtractSubset transfers `srcref` alongside list/expression subsets
    // (needed by `withAutoprint({ ... })`, PR#18572).
    if matches!(
        heap.object(source),
        Some(RObject::List(_) | RObject::Expression(_))
    ) && let Some(srcref_id) = get_attrib(heap, interner, source, "srcref")
        && let Some(RObject::List(srcrefs)) = heap.object(srcref_id).cloned()
    {
        let selected_srcrefs: Vec<ValueId> = positions
            .iter()
            .map(|p| {
                if *p == usize::MAX {
                    ValueId::NIL
                } else {
                    srcrefs.get(*p).copied().unwrap_or(ValueId::NIL)
                }
            })
            .collect();
        let srcref_vec = heap.alloc(RObject::List(selected_srcrefs));
        extracted = copy_with_attrib(heap, interner, extracted, "srcref", srcref_vec)
            .map_err(RSignal::from)?;
    }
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
pub(in crate::primitives) fn language_from_subset_list(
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
