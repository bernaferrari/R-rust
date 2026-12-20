use super::super::*;

/// Extract positions from an atomic vector into a fresh vector of the same
/// type; usize::MAX positions yield the type's NA element.
pub fn extract_elements(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    positions: &[usize],
) -> Result<ValueId, EvalError> {
    if let Some(RObject::Altrep(provider)) = heap.object(source) {
        let len = provider.len();
        match provider.logical_type() {
            r_core::object::AltrepLogicalType::Integer => {
                let mut out = Vec::with_capacity(positions.len());
                for &p in positions {
                    if p == usize::MAX || p >= len {
                        out.push(r_core::object::NA_INTEGER);
                    } else {
                        out.push(
                            provider
                                .elt_int(p)
                                .ok_or(EvalError::TypeError("invalid ALTREP representation"))?,
                        );
                    }
                }
                return Ok(heap.alloc(RObject::Integer(out)));
            }
            r_core::object::AltrepLogicalType::Logical => {
                let mut out = Vec::with_capacity(positions.len());
                for &p in positions {
                    if p == usize::MAX || p >= len {
                        out.push(r_core::object::NA_INTEGER);
                    } else {
                        out.push(
                            provider
                                .elt_int(p)
                                .ok_or(EvalError::TypeError("invalid ALTREP representation"))?,
                        );
                    }
                }
                return Ok(heap.alloc(RObject::Logical(out)));
            }
            r_core::object::AltrepLogicalType::Real => {
                let na = f64::from_bits(r_core::object::NA_REAL_BITS);
                let mut out = Vec::with_capacity(positions.len());
                for &p in positions {
                    if p == usize::MAX || p >= len {
                        out.push(na);
                    } else {
                        out.push(
                            provider
                                .elt_real(p)
                                .ok_or(EvalError::TypeError("invalid ALTREP representation"))?,
                        );
                    }
                }
                return Ok(heap.alloc(RObject::Real(out)));
            }
            _ => {
                let source = match materialize_operand(heap, source) {
                    Ok(id) => id,
                    Err(RSignal::Error(err)) => return Err(*err),
                    Err(_) => {
                        return Err(EvalError::TypeError("invalid ALTREP representation"));
                    }
                };
                return extract_elements(heap, interner, source, positions);
            }
        }
    }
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
                .map(|&p| values.get(p).copied().unwrap_or(ValueId::NIL))
                .collect();
            Ok(heap.alloc(RObject::Expression(out)))
        }
        _ => Err(EvalError::TypeError("subscript requires a vector")),
    }
}

/// Extract elements at positions into a fresh same-type vector.
pub fn extract_positions(
    heap: &mut Heap,
    interner: &SymbolInterner,
    source: ValueId,
    positions: &[usize],
) -> Result<ValueId, RSignal> {
    let source = materialize_operand(heap, source)?;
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
    // GNU's class rules exactly — split groups riding the class and
    // levels of the source exactly as the subsetting arrangement arranges.
    let attrib = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    let mut acursor = attrib;
    let mut seen = std::collections::HashSet::new();
    while acursor != ValueId::NIL && seen.insert(acursor) {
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
    // GNU strmat2intmat rejects missing dimnames before reading even
    // a zero-row index. A missing margin inside a dimnames list is
    // different: non-NA entries there fail ordinary bounds checking.
    let labels = if let Some(RObject::String(values)) = heap.object(index) {
        let Some(RObject::List(parts)) =
            get_attrib(heap, interner, source, "dimnames").and_then(|names| heap.object(names))
        else {
            return Err(EvalError::Condition("no 'dimnames' attribute for array".into()).into());
        };
        Some((values, parts))
    } else {
        None
    };
    let mut strides = Vec::with_capacity(ncols);
    let mut stride = 1usize;
    for &d in &source_dims {
        strides.push(stride);
        stride = stride
            .checked_mul(d)
            .ok_or(EvalError::TypeError("invalid dimensions"))?;
    }
    heap.check_allocation(nrows, size_of::<usize>())?;
    let mut positions: Vec<usize> = Vec::with_capacity(nrows);
    for r in 0..nrows {
        let mut linear: usize = 0;
        let mut row_na = false;
        let mut row_skip = false;
        for k in 0..ncols {
            let cell_flat = k * nrows + r;
            if let Some((values, parts)) = labels {
                let text = values
                    .get(cell_flat)
                    .map(|v| interner.string_text(*v))
                    .unwrap_or_default();
                if text == "\0NA" {
                    row_na = true;
                    break;
                }
                let Some(RObject::String(names)) = parts.get(k).and_then(|part| heap.object(*part))
                else {
                    return Err(EvalError::TypeError("subscript out of bounds").into());
                };
                let pos = names
                    .iter()
                    .position(|name| !text.is_empty() && interner.string_text(*name) == text)
                    .filter(|pos| *pos < source_dims[k])
                    .ok_or(EvalError::TypeError("subscript out of bounds"))?;
                linear += pos * strides[k];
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
                    Some(0) => {
                        row_skip = true;
                        break;
                    }
                    Some(v) if v < 0 => {
                        return Err(EvalError::TypeError(
                            "negative values are not allowed in a matrix subscript",
                        )
                        .into());
                    }
                    Some(v) => {
                        let coord = (v - 1) as usize;
                        if coord >= source_dims[k] {
                            return Err(EvalError::TypeError("subscript out of bounds").into());
                        }
                        linear += coord * strides[k];
                    }
                    None => return Err(EvalError::TypeError("subscript out of bounds").into()),
                }
            }
        }
        if !row_skip {
            positions.push(if row_na { usize::MAX } else { linear });
        }
    }
    Ok(Some(positions))
}
