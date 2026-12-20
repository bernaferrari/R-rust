use super::*;

/// split(x, f) — group elements by the factor or vector f. Group keys are
/// the sorted unique non-NA levels; elements carry their names exactly as
/// GNU; list input splits elementwise.
pub fn split_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "f", "drop", "sep", "lex.order"],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError("split requires x"))
        .map_err(RSignal::from)?;
    let f = bound[1]
        .ok_or(EvalError::TypeError("split requires f"))
        .map_err(RSignal::from)?;
    let xlen = vector_length(heap, x).unwrap_or(0);
    let nfac = vector_length(heap, f).unwrap_or(0);
    if nfac == 0 && xlen > 0 {
        return Err(EvalError::TypeError("group length is 0 but data length > 0").into());
    }
    if nfac > 0 && !xlen.is_multiple_of(nfac) {
        signal_warning(
            heap,
            interner,
            "data length is not a multiple of split variable",
            caller_env,
        )?;
    }

    let drop = bound[2].is_some_and(|value| logical_scalar(heap, value));
    let mut positions;
    let key_names = if is_factor(heap, interner, f)
        && let Some(levels) = get_attrib(heap, interner, f, "levels")
        && let (Some(RObject::Integer(codes)), Some(RObject::String(labels))) =
            (heap.object(f), heap.object(levels))
    {
        // Factors already encode the group as a one-based level position.
        // Buckets keep both the declared order and the input row order.
        positions = vec![Vec::new(); labels.len()];
        for (index, &code) in codes.iter().cycle().take(xlen).enumerate() {
            if code == r_core::object::NA_INTEGER {
                continue;
            }
            let Some(bucket) = usize::try_from(code)
                .ok()
                .and_then(|code| code.checked_sub(1))
                .and_then(|code| positions.get_mut(code))
            else {
                return Err(EvalError::TypeError("factor has bad level").into());
            };
            bucket.push(index);
        }
        let mut index = 0;
        let names = labels
            .iter()
            .copied()
            .filter(|_| {
                let keep = !drop || !positions[index].is_empty();
                index += 1;
                keep
            })
            .collect();
        if drop {
            positions.retain(|group| !group.is_empty());
        }
        names
    } else {
        let codes = strings_of_value(heap, interner, f)?;
        let mut groups = std::collections::HashMap::<String, Vec<usize>>::new();
        for (index, &code) in codes.iter().cycle().take(xlen).enumerate() {
            let text = interner.string_text(code);
            if text != "\0NA" {
                if let Some(group) = groups.get_mut(text) {
                    group.push(index);
                } else {
                    groups.insert(text.to_owned(), vec![index]);
                }
            }
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        if matches!(heap.object(f), Some(RObject::Real(_) | RObject::Integer(_))) {
            groups.sort_by(|(a, ai), (b, bi)| {
                a.parse::<f64>()
                    .unwrap_or(0.0)
                    .total_cmp(&b.parse::<f64>().unwrap_or(0.0))
                    .then_with(|| ai[0].cmp(&bi[0]))
            });
        } else {
            groups.sort_by(|(a, _), (b, _)| a.cmp(b));
        }
        let ordered = groups
            .into_iter()
            .map(|(key, indexes)| (interner.intern_string(&key), indexes));
        let result: (Vec<_>, Vec<_>) = ordered.unzip();
        positions = result.1;
        result.0
    };
    let names_attr = get_attrib(heap, interner, x, "names");
    let group_values: Vec<_> = positions
        .iter()
        .map(|group| subset_positions(heap, interner, x, group, names_attr))
        .collect::<Result<_, _>>()?;
    let result = heap.alloc(RObject::List(group_values));
    let names_obj = heap.alloc(RObject::String(key_names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// Reverse any vector or list elementwise exactly as GNU's rev — names
/// and attributes reverse with their elements.
pub fn reverse_value(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId) -> EvalResult {
    let names_rev = |heap: &mut Heap,
                     interner: &mut SymbolInterner,
                     result: ValueId,
                     source: ValueId|
     -> EvalResult {
        if let Some(names_id) = get_attrib(heap, interner, source, "names")
            && let Some(RObject::String(vals)) = heap.object(names_id)
        {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let names_obj = heap.alloc(RObject::String(reversed));
            return copy_with_attrib(heap, interner, result, "names", names_obj)
                .map_err(Into::into);
        }
        Ok(result)
    };
    match heap.object(value) {
        Some(RObject::List(items)) => {
            let reversed: Vec<ValueId> = items.iter().rev().copied().collect();
            let result = heap.alloc(RObject::List(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::String(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::String(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Integer(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Integer(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Real(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Real(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Logical(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Logical(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Raw(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Raw(reversed));
            names_rev(heap, interner, result, value)
        }
        Some(RObject::Complex(vals)) => {
            let reversed: Vec<_> = vals.iter().rev().copied().collect();
            let result = heap.alloc(RObject::Complex(reversed));
            names_rev(heap, interner, result, value)
        }
        _ => Ok(value),
    }
}

/// Names for apply iteration exactly as GNU: pairlist inputs carry their
/// node tags, vectors their names attribute.
pub fn iteration_names(heap: &Heap, interner: &SymbolInterner, x: ValueId) -> Vec<String> {
    iteration_names_impl(heap, interner, x, true)
}

/// GNU's exact rule: lapply never names by character values — the
/// USE.NAMES character arrangement belongs to sapply alone.
pub fn iteration_names_impl(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
    use_char_values: bool,
) -> Vec<String> {
    if matches!(heap.object(x), Some(RObject::Pairlist { .. })) {
        let mut out = Vec::new();
        let mut cursor = x;
        while let Some(RObject::Pairlist { cdr, tag, .. }) = heap.object(cursor) {
            let (cdr, tag) = (*cdr, *tag);
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => {
                    out.push(interner.symbol_name(*name).to_string());
                }
                _ => out.push(String::new()),
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        return out;
    }
    match get_attrib(heap, interner, x, "names") {
        Some(n) => string_vec(heap, interner, n),
        // GNU's USE.NAMES arrangement exactly — character inputs without
        // names contribute their own values as the iteration names.
        None => match heap.object(x) {
            Some(RObject::String(vals)) if use_char_values => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        },
    }
}

pub(in crate::primitives) fn head_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // First/last n elements (or rows/margins for matrices, arrays, and
    // data.frames) exactly as GNU's utils::head / utils::tail.
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "n", "keepnums", "addrownums"],
    )?;
    let x = match bound[0] {
        Some(v) => v,
        None => return Err(EvalError::TypeError("head/tail require an object").into()),
    };
    let n_vec: Vec<Option<i64>> = match bound[1] {
        Some(v) => match heap.object(v) {
            Some(RObject::Integer(vals)) => vals
                .iter()
                .map(|&k| {
                    if k == r_core::object::NA_INTEGER {
                        None
                    } else {
                        Some(k as i64)
                    }
                })
                .collect(),
            Some(RObject::Real(vals)) => vals
                .iter()
                .map(|&f| if f.is_nan() { None } else { Some(f as i64) })
                .collect(),
            _ => vec![Some(first_real(heap, v).map_err(RSignal::from)? as i64)],
        },
        None => vec![Some(6)],
    };
    let keepnums = match bound[2].or(bound[3]) {
        Some(v) => logical_scalar(heap, v),
        None => true,
    };
    let is_classed = get_attrib(heap, interner, x, "class").is_some();
    let is_df = class_contains(heap, interner, x, "data.frame");
    let dims: Option<Vec<i32>> =
        get_attrib(heap, interner, x, "dim").and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) if !v.is_empty() => Some(v.clone()),
            _ => None,
        });
    if let Some(dims) = dims
        && dims.len() >= 2
    {
        let mut sels: Vec<Option<Vec<i32>>> = Vec::with_capacity(dims.len());
        for (k, &di_i32) in dims.iter().enumerate() {
            let di = di_i32.max(0) as i64;
            if let Some(Some(ni)) = n_vec.get(k).copied() {
                let count = if ni < 0 {
                    (di + ni).max(0)
                } else {
                    ni.min(di).max(0)
                } as usize;
                let sel: Vec<i32> = if id == HEAD_FN {
                    (1..=count as i32).collect()
                } else {
                    let start = (di as usize).saturating_sub(count) + 1;
                    (start as i32..=di as i32).collect()
                };
                sels.push(Some(sel));
            } else {
                sels.push(None);
            }
        }
        // Build `x[sel_1, sel_2, ..., drop = FALSE]`
        let drop_sym = interner.intern_symbol("drop");
        let drop_tag = heap.alloc(RObject::Symbol {
            name: drop_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let drop_false = heap.alloc(RObject::Logical(vec![0]));
        let mut tail_args = heap.alloc(RObject::Pairlist {
            car: drop_false,
            cdr: ValueId::NIL,
            tag: drop_tag,
        });
        for sel in sels.iter().rev() {
            let idx_val = match sel {
                Some(indices) => heap.alloc(RObject::Integer(indices.clone())),
                None => ValueId::MISSING,
            };
            tail_args = heap.alloc(RObject::Pairlist {
                car: idx_val,
                cdr: tail_args,
                tag: ValueId::NIL,
            });
        }
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: tail_args,
            tag: ValueId::NIL,
        });
        let mut ans = call_primitive(heap, interner, SUBSET, sub_args, caller_env)?;
        if id == TAIL_FN && keepnums {
            let existing_dn: Vec<ValueId> = match get_attrib(heap, interner, ans, "dimnames") {
                Some(dn_id) => match heap.object(dn_id) {
                    Some(RObject::List(parts)) => parts.clone(),
                    _ => vec![ValueId::NIL; dims.len()],
                },
                None => vec![ValueId::NIL; dims.len()],
            };
            let mut new_dn = existing_dn;
            if new_dn.len() < dims.len() {
                new_dn.resize(dims.len(), ValueId::NIL);
            }
            let mut changed = false;
            for (k, sel) in sels.iter().enumerate() {
                if let Some(indices) = sel
                    && drop_value_is_null(heap, new_dn[k])
                {
                    let raw_labels: Vec<String> = match k {
                        0 => {
                            let raw: Vec<String> =
                                indices.iter().map(|i| format!("[{i},]")).collect();
                            let max_w = raw.iter().map(|s| s.len()).max().unwrap_or(0);
                            raw.into_iter().map(|s| format!("{s:>max_w$}")).collect()
                        }
                        1 => indices.iter().map(|i| format!("[,{i}]")).collect(),
                        _ => indices.iter().map(|i| i.to_string()).collect(),
                    };
                    let interned: Vec<_> = raw_labels
                        .iter()
                        .map(|s| interner.intern_string(s))
                        .collect();
                    new_dn[k] = heap.alloc(RObject::String(interned));
                    changed = true;
                }
            }
            if changed {
                let dn_obj = heap.alloc(RObject::List(new_dn));
                ans = copy_with_attrib(heap, interner, ans, "dimnames", dn_obj)
                    .map_err(RSignal::from)?;
            }
        }
        return Ok(ans);
    }
    if is_df {
        let nrow = match heap.object(x) {
            Some(RObject::List(cols)) if !cols.is_empty() => {
                vector_length(heap, cols[0]).unwrap_or(0) as i64
            }
            _ => get_attrib(heap, interner, x, "row.names")
                .and_then(|rn| vector_length(heap, rn))
                .unwrap_or(0) as i64,
        };
        let n = n_vec.first().copied().flatten().unwrap_or(6);
        let count = if n < 0 {
            (nrow + n).max(0)
        } else {
            n.min(nrow).max(0)
        } as usize;
        let sel: Vec<i32> = if id == HEAD_FN {
            (1..=count as i32).collect()
        } else {
            let start = (nrow as usize).saturating_sub(count) + 1;
            (start as i32..=nrow as i32).collect()
        };
        let drop_sym = interner.intern_symbol("drop");
        let drop_tag = heap.alloc(RObject::Symbol {
            name: drop_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let drop_false = heap.alloc(RObject::Logical(vec![0]));
        let drop_node = heap.alloc(RObject::Pairlist {
            car: drop_false,
            cdr: ValueId::NIL,
            tag: drop_tag,
        });
        let col_node = heap.alloc(RObject::Pairlist {
            car: ValueId::MISSING,
            cdr: drop_node,
            tag: ValueId::NIL,
        });
        let row_val = heap.alloc(RObject::Integer(sel));
        let row_node = heap.alloc(RObject::Pairlist {
            car: row_val,
            cdr: col_node,
            tag: ValueId::NIL,
        });
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: row_node,
            tag: ValueId::NIL,
        });
        return call_primitive(heap, interner, SUBSET, sub_args, caller_env);
    }
    let n = n_vec.first().copied().flatten().unwrap_or(6);
    let is_language_like = matches!(
        heap.object(x),
        Some(RObject::Language { .. } | RObject::Pairlist { .. } | RObject::Expression(_))
    );
    if is_classed || is_language_like {
        let x_prom = heap.alloc(RObject::Promise {
            expr: x,
            env: caller_env,
            value: x,
        });
        let len_arg = heap.alloc(RObject::Pairlist {
            car: x_prom,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let len_val = call_primitive(heap, interner, LENGTH, len_arg, caller_env)?;
        let len = first_real(heap, len_val).unwrap_or(0.0) as i64;
        let count = if n < 0 {
            (len + n).max(0)
        } else {
            n.min(len).max(0)
        } as usize;
        let indices: Vec<i32> = if id == HEAD_FN {
            (1..=count as i32).collect()
        } else {
            let start = (len as usize).saturating_sub(count) + 1;
            (start as i32..=len as i32).collect()
        };
        let idx_val = heap.alloc(RObject::Integer(indices));
        let idx_node = heap.alloc(RObject::Pairlist {
            car: idx_val,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let sub_args = heap.alloc(RObject::Pairlist {
            car: x_prom,
            cdr: idx_node,
            tag: ValueId::NIL,
        });
        return call_primitive(heap, interner, SUBSET, sub_args, caller_env);
    }
    slice_end(heap, interner, x, n, id == HEAD_FN)
}

/// Called inside the default methods, after S3 dispatch. Return NULL to
/// let R handle arrays, objects, unusual counts and their diagnostics.
pub(in crate::primitives) fn vector_end(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    // Do not materialize compact sequences to inspect their storage type.
    let args = r_core::prim::raw_args(heap, args);
    let &[input, count, side] = args.as_slice() else {
        return Err(EvalError::TypeError("invalid vector slice").into());
    };
    let x = roots.protect(eval(heap, interner, input, caller_env)?);
    let count = roots.protect(eval(heap, interner, count, caller_env)?);
    let side = roots.protect(eval(heap, interner, side, caller_env)?);
    vector_end_value(heap, interner, x, count, logical_scalar(heap, side))
}

pub(in crate::primitives) fn vector_end_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    count: ValueId,
    head: bool,
) -> EvalResult {
    let Some(slot) = heap.get(count) else {
        return Ok(ValueId::NIL);
    };
    if slot.attrib != ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    let n = match &slot.body {
        RObject::Integer(v) if v.len() == 1 && v[0] != r_core::object::NA_INTEGER => {
            i64::from(v[0])
        }
        RObject::Real(v) if v.len() == 1 && v[0].fract() == 0.0 => v[0] as i64,
        _ => return Ok(ValueId::NIL),
    };
    if !matches!(
        heap.object(x),
        Some(
            RObject::Real(_)
                | RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Raw(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::List(_)
        )
    ) || get_attrib(heap, interner, x, "dim").is_some()
        || get_attrib(heap, interner, x, "class").is_some()
        || get_attrib(heap, interner, x, "srcref").is_some()
    {
        return Ok(ValueId::NIL);
    }
    slice_end(heap, interner, x, n, head)
}

fn slice_end(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    n: i64,
    head: bool,
) -> EvalResult {
    let len = vector_length(heap, x).unwrap_or(0) as i64;
    let count = if n < 0 {
        (len + n).max(0)
    } else {
        n.min(len).max(0)
    } as usize;
    let start = if head { 0 } else { len as usize - count };
    let range = start..start + count;
    // Slice directly. Cloning the input here made even head(x, 1) linear
    // in the size of x. Keep names as interned strings, including NA.
    let roots = heap.eval.eval_roots.frame();
    let result = match heap.object(x) {
        Some(RObject::List(v)) => RObject::List(v[range.clone()].to_vec()),
        Some(RObject::Raw(v)) => RObject::Raw(v[range.clone()].to_vec()),
        Some(RObject::Logical(v)) => RObject::Logical(v[range.clone()].to_vec()),
        Some(RObject::Integer(v)) => RObject::Integer(v[range.clone()].to_vec()),
        Some(RObject::Real(v)) => RObject::Real(v[range.clone()].to_vec()),
        Some(RObject::Complex(v)) => RObject::Complex(v[range.clone()].to_vec()),
        Some(RObject::String(v)) => RObject::String(v[range.clone()].to_vec()),
        _ => {
            let x = materialize_operand(heap, x)?;
            return extract_positions(heap, interner, x, &range.collect::<Vec<_>>());
        }
    };
    let out = roots.protect(heap.alloc(result));
    if let Some(names) = get_attrib(heap, interner, x, "names")
        && let Some(RObject::String(names)) = heap.object(names)
        && !names.is_empty()
        && let Some(slice) = names.get(range)
    {
        let names_obj = heap.alloc(RObject::String(slice.to_vec()));
        arithmetic::install_attribute_in_place(heap, interner, out, "names", names_obj);
    }
    Ok(out)
}

fn drop_value_is_null(heap: &Heap, value: ValueId) -> bool {
    value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Nil))
}

fn drop_dimnames_parts(heap: &Heap, dimnames: ValueId) -> Vec<ValueId> {
    if drop_value_is_null(heap, dimnames) {
        return Vec::new();
    }
    match heap.object(dimnames) {
        Some(RObject::List(parts)) => parts.clone(),
        _ => Vec::new(),
    }
}

/// GNU's dimnames format is canonical before DropDims runs: zero-length
/// margin-name vectors are represented as NULL rather than as empty character
/// vectors. Treat both forms as absent here as well so malformed intermediate
/// objects cannot leak a zero-length names attribute that GNU never exposes.
fn drop_dimname_part_is_null(heap: &Heap, value: ValueId) -> bool {
    drop_value_is_null(heap, value) || vector_length(heap, value) == Some(0)
}

fn drop_selected_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source_names: ValueId,
    retained: &[usize],
) -> ValueId {
    let source = string_vec(heap, interner, source_names);
    let selected: Vec<r_core::intern::InternedStr> = retained
        .iter()
        .map(|index| {
            interner.intern_string(source.get(*index).map(String::as_str).unwrap_or("\0NA"))
        })
        .collect();
    heap.alloc(RObject::String(selected))
}

pub(in crate::primitives) fn drop_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU array.c DropDims exactly: dimensions of extent 1 vanish. Vector
    // results take names from the single non-unit margin; length-one results
    // are ambiguous and take names only when exactly one dimnames component is
    // non-NULL. Lower-dimensional arrays retain only non-unit margins, carry
    // dimnames only when at least one retained component is non-NULL, and
    // subset any names carried by the dim vector or dimnames list itself.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands[0];
    let dim_attr = match get_attrib(heap, interner, x, "dim") {
        Some(dim) => dim,
        None => return Ok(x),
    };
    let dims: Vec<i32> = match heap.object(dim_attr) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => return Ok(x),
    };
    let retained: Vec<usize> = (0..dims.len()).filter(|&index| dims[index] != 1).collect();
    if retained.len() == dims.len() {
        return Ok(x);
    }

    let dimnames = get_attrib(heap, interner, x, "dimnames").unwrap_or(ValueId::NIL);
    let dimnames_parts = drop_dimnames_parts(heap, dimnames);
    let dimnames_part =
        |margin: usize| -> ValueId { dimnames_parts.get(margin).copied().unwrap_or(ValueId::NIL) };

    // Strip dim first, then reattach the reduced shape. Clearing names below
    // is deliberate even when no replacement names survive: DropDims writes
    // the names slot unconditionally for vector results, so pre-existing vector
    // names never leak through a dimensional squeeze.
    let stripped =
        copy_with_attrib(heap, interner, x, "dim", ValueId::NIL).map_err(RSignal::from)?;
    let stripped = copy_with_attrib(heap, interner, stripped, "dimnames", ValueId::NIL)
        .map_err(RSignal::from)?;

    if retained.len() <= 1 {
        let mut newnames = ValueId::NIL;
        if !drop_value_is_null(heap, dimnames) {
            if vector_length(heap, x).unwrap_or(0) != 1 {
                if let Some(margin) = retained.first().copied() {
                    let part = dimnames_part(margin);
                    if !drop_dimname_part_is_null(heap, part) {
                        newnames = part;
                    }
                }
            } else {
                let non_null: Vec<usize> = (0..dims.len())
                    .filter(|margin| !drop_dimname_part_is_null(heap, dimnames_part(*margin)))
                    .collect();
                if non_null.len() == 1 {
                    newnames = dimnames_part(non_null[0]);
                }
            }
        }
        return copy_with_attrib(heap, interner, stripped, "names", newnames)
            .map_err(RSignal::from);
    }

    let kept_dims: Vec<i32> = retained.iter().map(|&index| dims[index]).collect();
    let mut new_dim = heap.alloc(RObject::Integer(kept_dims));
    if let Some(dim_names) = get_attrib(heap, interner, dim_attr, "names") {
        let selected = drop_selected_names(heap, interner, dim_names, &retained);
        new_dim =
            copy_with_attrib(heap, interner, new_dim, "names", selected).map_err(RSignal::from)?;
    }
    let mut out =
        copy_with_attrib(heap, interner, stripped, "dim", new_dim).map_err(RSignal::from)?;

    let have_names = retained
        .iter()
        .any(|margin| !drop_dimname_part_is_null(heap, dimnames_part(*margin)));
    if have_names {
        let kept_entries: Vec<ValueId> = retained
            .iter()
            .map(|margin| dimnames_part(*margin))
            .collect();
        let mut new_dimnames = heap.alloc(RObject::List(kept_entries));
        if let Some(dimnames_names) = get_attrib(heap, interner, dimnames, "names") {
            let selected = drop_selected_names(heap, interner, dimnames_names, &retained);
            new_dimnames = copy_with_attrib(heap, interner, new_dimnames, "names", selected)
                .map_err(RSignal::from)?;
        }
        out = copy_with_attrib(heap, interner, out, "dimnames", new_dimnames)
            .map_err(RSignal::from)?;
    }
    Ok(out)
}
