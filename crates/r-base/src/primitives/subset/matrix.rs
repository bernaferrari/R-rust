use super::super::*;
use super::call::is_missing_arg_in_env;
use super::extract::finish_factor_extraction;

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
        if is_missing_arg_in_env(heap, interner, first, caller_env) {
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
    // GNU's exclusion rule exactly: negative subscripts select the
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
        if is_missing_arg_in_env(heap, interner, raw_index, caller_env) {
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
        // dimnames follow the retained shape exactly as GNU's margin rules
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
