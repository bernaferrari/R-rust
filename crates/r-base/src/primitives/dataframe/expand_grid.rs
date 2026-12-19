use super::*;

/// GNU format(x) for the numeric vectors expand.grid pastes into
/// out.attrs dimnames — one vector-wide fixed/scientific decision and one
/// left-padded width exactly as format.default's trim=FALSE lattice.
fn expand_grid_numeric_texts(reals: &[f64]) -> Vec<String> {
    if reals.is_empty() {
        return Vec::new();
    }
    let (width, decimals, exp_mode, _, _) = format_real_vector_params(reals, 7, 0, 0);
    let scientific = exp_mode != 0;
    let na_bits = r_core::object::NA_REAL_BITS;
    let texts: Vec<String> = reals
        .iter()
        .map(|&v| {
            if v.to_bits() == na_bits {
                "NA".to_string()
            } else if v.is_nan() {
                "NaN".to_string()
            } else if v.is_infinite() {
                if v > 0.0 {
                    "Inf".to_string()
                } else {
                    "-Inf".to_string()
                }
            } else if scientific {
                r_core::print::encode_real(v, 0, decimals, exp_mode)
            } else {
                format!("{:.*}", decimals, v)
            }
        })
        .collect();
    let width = width.max(texts.iter().map(|t| t.chars().count()).max().unwrap_or(0));
    texts
        .iter()
        .map(|t| {
            format!(
                "{}{}",
                " ".repeat(width.saturating_sub(t.chars().count())),
                t
            )
        })
        .collect()
}

/// The labels paste0(name=, x) sees inside GNU expand.grid: factors paste
/// through their level labels, numeric input through vector-wide format(),
/// and character/logical input through their ordinary character coercion.
fn expand_grid_labels(heap: &Heap, interner: &SymbolInterner, input: ValueId) -> Vec<String> {
    if let Some(levels_id) = get_attrib(heap, interner, input, "levels")
        && let Some(RObject::Integer(codes)) = heap.object(input)
    {
        let levels = string_vec(heap, interner, levels_id);
        return codes
            .iter()
            .map(|&code| {
                if code == r_core::object::NA_INTEGER {
                    "NA".to_string()
                } else {
                    levels.get((code - 1) as usize).cloned().unwrap_or_default()
                }
            })
            .collect();
    }
    match heap.object(input) {
        Some(RObject::Real(values)) => expand_grid_numeric_texts(values),
        Some(RObject::Integer(values)) => {
            let reals: Vec<f64> = values
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect();
            expand_grid_numeric_texts(&reals)
        }
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| {
                let text = interner.string_text(*v);
                if text == "\0NA" {
                    "NA".to_string()
                } else {
                    text.to_string()
                }
            })
            .collect(),
        Some(RObject::Logical(values)) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// expand.grid(...) — GNU's argumentwise combination exactly: control
/// arguments stay controls, a lone list supplies the input vectors, the
/// first input varies fastest, character inputs factor in first-seen level
/// order when stringsAsFactors is true, and out.attrs carries the named
/// input extents plus formatted name=value labels.
pub fn expand_grid_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut keep_out_attrs = true;
    let mut strings_as_factors = true;
    let mut supplied: Vec<(ValueId, String)> = Vec::new();
    let mut chain = args;
    let mut seen = std::collections::HashSet::new();
    while chain != ValueId::NIL && seen.insert(chain) {
        let (car, cdr, tag) = match heap.object(chain) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let tag_text = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match tag_text.as_str() {
            "KEEP.OUT.ATTRS" => keep_out_attrs = logical_scalar(heap, value),
            "stringsAsFactors" => strings_as_factors = logical_scalar(heap, value),
            _ => supplied.push((value, tag_text)),
        }
        chain = cdr;
    }

    // GNU's lone-list expansion exactly: expand.grid(list(a=..., b=...))
    // reads the list elements as the variates and their names as tags.
    if supplied.len() == 1
        && let Some(RObject::List(items)) = heap.object(supplied[0].0).cloned()
    {
        let names = get_attrib(heap, interner, supplied[0].0, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        supplied = items
            .iter()
            .enumerate()
            .map(|(i, item)| (*item, names.get(i).cloned().unwrap_or_default()))
            .collect();
    }

    let mut inputs: Vec<ValueId> = Vec::new();
    let mut tags: Vec<String> = Vec::new();
    for (value, tag) in supplied {
        // Character variates factor in first-seen order exactly as
        // factor(x, levels=unique(x)); sorting levels is not GNU's order.
        let value = if strings_as_factors
            && matches!(heap.object(value), Some(RObject::String(_)))
            && get_attrib(heap, interner, value, "class").is_none()
        {
            if let Some(RObject::String(vals)) = heap.object(value) {
                let texts: Vec<String> = vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect();
                let mut levels: Vec<String> = Vec::new();
                for text in &texts {
                    if text != "\0NA" && !levels.iter().any(|level| level == text) {
                        levels.push(text.clone());
                    }
                }
                let codes: Vec<i32> = texts
                    .iter()
                    .map(|t| {
                        if t == "\0NA" {
                            r_core::object::NA_INTEGER
                        } else {
                            levels
                                .iter()
                                .position(|l| l == t)
                                .map(|p| p as i32 + 1)
                                .unwrap_or(r_core::object::NA_INTEGER)
                        }
                    })
                    .collect();
                let fobj = heap.alloc(RObject::Integer(codes));
                let lv = heap.alloc(RObject::String(
                    levels.iter().map(|l| interner.intern_string(l)).collect(),
                ));
                let fobj = copy_with_attrib(heap, interner, fobj, "levels", lv).unwrap_or(fobj);
                let cl = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
                copy_with_attrib(heap, interner, fobj, "class", cl).unwrap_or(fobj)
            } else {
                value
            }
        } else {
            value
        };
        inputs.push(value);
        tags.push(tag);
    }

    if inputs.is_empty() {
        return build_data_frame(heap, interner, Vec::new(), Vec::new());
    }

    let lengths: Vec<usize> = inputs
        .iter()
        .map(|input| vector_length(heap, *input).unwrap_or(0))
        .collect();
    let total: usize = lengths.iter().product();
    let mut columns: Vec<ValueId> = Vec::new();
    let mut before = 1usize;
    for (position, input) in inputs.iter().enumerate() {
        let len = lengths[position];
        let indices: Vec<usize> = if len == 0 || total == 0 {
            Vec::new()
        } else {
            let after = total / (before * len);
            let mut indices = Vec::with_capacity(total);
            for _tile in 0..after {
                for element in 0..len {
                    for _rep in 0..before {
                        indices.push(element);
                    }
                }
            }
            indices
        };
        let mut col_value =
            extract_elements(heap, interner, *input, &indices).unwrap_or_else(|_| {
                match heap.object(*input) {
                    Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
                    Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
                    Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
                    Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
                    _ => heap.alloc(RObject::List(Vec::new())),
                }
            });
        // The factor surface survives the replication exactly as GNU's
        // factor subsetting arranges; names and dimensions do not ride.
        for attr_name in ["levels", "class"] {
            if let Some(attr_value) = get_attrib(heap, interner, *input, attr_name) {
                col_value = copy_with_attrib(heap, interner, col_value, attr_name, attr_value)
                    .unwrap_or(col_value);
            }
        }
        columns.push(col_value);
        before *= len.max(1);
    }

    let names: Vec<String> = tags
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if t.is_empty() {
                format!("Var{}", i + 1)
            } else {
                t.clone()
            }
        })
        .collect();
    // GNU's NULL-variate lattice exactly: NULL[FALSE] is NULL and the
    // data.frame assembly drops it — zero rows still govern the product
    // through the length computation above, but no column survives.
    let keep: Vec<usize> = inputs
        .iter()
        .enumerate()
        .filter_map(|(position, input)| (*input != ValueId::NIL).then_some(position))
        .collect();
    let columns: Vec<ValueId> = keep.iter().map(|&position| columns[position]).collect();
    let names: Vec<String> = keep
        .iter()
        .map(|&position| names[position].clone())
        .collect();
    let frame = build_data_frame(heap, interner, columns, names.clone())?;

    if !keep_out_attrs {
        return Ok(frame);
    }
    // GNU appends out.attrs before structure() adds class and row.names.
    // Rebuild that visible ordering by attaching it to the bare column
    // list and then copying the frame's class/row.names surface across.
    let dim_obj = heap.alloc(RObject::Integer(
        lengths.iter().map(|v| *v as i32).collect(),
    ));
    let dim_names = heap.alloc(RObject::String(
        names.iter().map(|n| interner.intern_string(n)).collect(),
    ));
    let dim_obj = copy_with_attrib(heap, interner, dim_obj, "names", dim_names).unwrap_or(dim_obj);
    let dimname_entries: Vec<ValueId> = inputs
        .iter()
        .zip(names.iter())
        .map(|(input, name)| {
            let labels = expand_grid_labels(heap, interner, *input);
            let entries: Vec<r_core::intern::InternedStr> = labels
                .iter()
                .map(|label| interner.intern_string(&format!("{name}={label}")))
                .collect();
            heap.alloc(RObject::String(entries))
        })
        .collect();
    let dimnames_obj = heap.alloc(RObject::List(dimname_entries));
    let dimnames_names = heap.alloc(RObject::String(
        names.iter().map(|n| interner.intern_string(n)).collect(),
    ));
    let dimnames_obj = copy_with_attrib(heap, interner, dimnames_obj, "names", dimnames_names)
        .unwrap_or(dimnames_obj);
    let out_attrs = heap.alloc(RObject::List(vec![dim_obj, dimnames_obj]));
    let oa_names = heap.alloc(RObject::String(vec![
        interner.intern_string("dim"),
        interner.intern_string("dimnames"),
    ]));
    let out_attrs =
        copy_with_attrib(heap, interner, out_attrs, "names", oa_names).unwrap_or(out_attrs);
    let with_attrs =
        copy_with_attrib(heap, interner, frame, "out.attrs", out_attrs).map_err(RSignal::from)?;
    reorder_attributes(
        heap,
        interner,
        with_attrs,
        &["names", "out.attrs", "class", "row.names"],
    )
    .map_err(RSignal::from)
}
