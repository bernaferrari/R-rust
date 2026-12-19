use super::super::*;
use super::array::array_integer_positions;
use super::call::{is_missing_arg, is_missing_arg_in_env};

// A missing row produces NA values. An undefined column instead rejects
// the entire selection, for both x[j] and x[i, j].
pub(super) fn frame_columns(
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
        if is_missing_arg_in_env(heap, interner, raw_index, caller_env) {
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
    let row_subscript_missing = is_missing_arg_in_env(heap, interner, raw[1], caller_env);
    let (rows_raw, _) = resolve(heap, interner, raw[1], nrow, &row_name_texts)?;
    let rows = complement(rows_raw, nrow);
    let cols = if is_missing_arg_in_env(heap, interner, raw[2], caller_env) {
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
        let mut seen = std::collections::HashSet::new();
        while acursor != ValueId::NIL && seen.insert(acursor) {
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
                || (is_missing_arg_in_env(heap, interner, raw[2], caller_env)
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
            // row forces the character type with the literal label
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
pub(in crate::primitives) fn make_unique_names(names: &[String]) -> Vec<String> {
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
