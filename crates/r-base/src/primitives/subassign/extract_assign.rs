use super::super::coercion::copy_shallow_attributes;
use super::super::dataframe::prepare_df_column;
use super::super::*;
use super::array::{array_dimensions, missing_subscript_arg, signal_missing_subscript_error};
use super::helpers::{grow_replacement, pairlist_cells, symbol_object};
use super::s3_dispatch::{Replacement, dispatch_replacement};
use r_core::intern::InternedStr;

/// Dispatch before forcing indices. The default path evaluates every
/// expression once, retaining the target while later operands can run GC.
pub fn subset2_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    let [_, indices @ .., rhs] = raw.as_slice() else {
        return Err(EvalError::TypeError("[[<- requires at least 3 arguments").into());
    };
    let roots = heap.eval.eval_roots.frame();
    let object = match dispatch_replacement(heap, interner, args, &raw, caller_env, "[[<-.")? {
        Replacement::Dispatched(value) => return Ok(value),
        Replacement::Default(source) => roots.protect(materialize_operand(heap, source)?),
    };
    let force = |heap: &mut Heap, interner: &mut SymbolInterner, expr| {
        let evaluated = eval(heap, interner, expr, caller_env)?;
        let value = roots.protect(force_if_promise(heap, interner, evaluated)?);
        Ok::<_, RSignal>(roots.protect(materialize_operand(heap, value)?))
    };
    // A blank is a marker during evaluation. Report it only after the
    // remaining index expressions and replacement value have run.
    let mut subscripts = Vec::with_capacity(indices.len());
    for &expr in indices {
        if !missing_subscript_arg(heap, interner, expr) {
            subscripts.push(force(heap, interner, expr)?);
        }
    }
    let value = force(heap, interner, *rhs)?;
    if object == ValueId::NIL && value == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    if matches!(
        heap.object(object),
        Some(
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
        )
    ) {
        let rhs_length = if value == ValueId::NIL {
            0
        } else {
            vector_length(heap, value).unwrap_or(1)
        };
        match rhs_length {
            0 => return Err(EvalError::TypeError("replacement has length zero").into()),
            1 => {}
            _ => {
                return Err(EvalError::TypeError(
                    "more elements supplied than there are to replace",
                )
                .into());
            }
        }
    }

    if subscripts.is_empty() || subscripts.len() != indices.len() {
        return Err(signal_missing_subscript_error(
            heap, interner, object, caller_env,
        ));
    }
    let index = roots.protect(replacement_index(
        heap,
        interner,
        object,
        &subscripts,
        caller_env,
    )?);
    if subscripts.len() > 1
        && value == ValueId::NIL
        && matches!(
            heap.object(object),
            Some(RObject::List(_) | RObject::Expression(_))
        )
    {
        return Err(EvalError::Condition(format!(
            "incompatible types (from {} to NULL) in [[ assignment",
            types::type_name(heap, object)
        ))
        .into());
    }
    let idx_len = vector_length(heap, index).unwrap_or(0);
    if idx_len > 1
        && matches!(
            heap.object(object),
            Some(
                RObject::List(_)
                    | RObject::Expression(_)
                    | RObject::Pairlist { .. }
                    | RObject::Language { .. }
            )
        )
    {
        return replace_recursive(heap, interner, object, index, value, caller_env, idx_len);
    }
    match idx_len {
        0 => {
            return Err(EvalError::TypeError(
                "attempt to select less than one element in OneIndex",
            )
            .into());
        }
        1 => (),
        _ => {
            return Err(EvalError::TypeError(
                "attempt to select more than one element in vectorIndex",
            )
            .into());
        }
    }
    if matches!(
        heap.object(object),
        Some(RObject::Language { .. } | RObject::Pairlist { .. })
    ) {
        return write_cells(heap, interner, object, index, value);
    }
    let Some(slot) = resolve_slot(heap, interner, object, index, value)? else {
        return Ok(object);
    };
    match heap.object(object) {
        Some(RObject::Environment { .. }) => {
            write_environment(heap, interner, object, slot, value, caller_env)
        }
        Some(RObject::List(_) | RObject::Expression(_)) => {
            let value = if value != ValueId::NIL
                && let Some((nrow, _)) = data_frame_shape(heap, interner, object)
            {
                roots.protect(prepare_df_column(heap, interner, value, nrow, caller_env)?)
            } else {
                value
            };
            write_list(heap, interner, object, slot, value)
        }
        _ if object == ValueId::NIL => write_null(heap, interner, slot, value),
        _ if vector_length(heap, object).is_some() => {
            // Single-bracket replacement must see the resolved positive
            // position, never a negative exclusion or a recycled logical.
            let index = match slot {
                Slot::Num(pos) if pos < i32::MAX as usize => {
                    heap.alloc(RObject::Integer(vec![(pos + 1) as i32]))
                }
                _ => index,
            };
            subset_replace(heap, interner, object, index, value, caller_env)
        }
        _ => Err(EvalError::TypeError("[[<- requires a list, vector or environment").into()),
    }
}

fn replacement_index(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    indices: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    if let [index] = indices {
        if let Some(RObject::Symbol { name, .. }) = heap.object(*index) {
            if matches!(heap.object(object), Some(RObject::Environment { .. })) {
                return Err(
                    EvalError::TypeError("wrong args for environment subassignment").into(),
                );
            }
            let name = interner.symbol_name(*name).to_owned();
            return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&name)])));
        }
        return Ok(*index);
    }
    let dims = array_dimensions(heap, interner, object)
        .filter(|dims| dims.len() == indices.len())
        .ok_or(EvalError::TypeError("[[ ]] improper number of subscripts"))?;
    let offset =
        subset::array_element_offset(heap, interner, object, indices, &dims, 0, caller_env)?
            .ok_or(EvalError::TypeError("[[ ]] subscript out of bounds"))?;
    let position = offset
        .checked_add(1)
        .ok_or(EvalError::TypeError("array is too large"))?;
    Ok(heap.alloc(if let Ok(position) = i32::try_from(position) {
        RObject::Integer(vec![position])
    } else {
        RObject::Real(vec![position as f64])
    }))
}

/// Descend once, then rebuild from the leaf. Promise arguments carry values
/// (including language objects) without evaluating them a second time.
fn replace_recursive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
    caller_env: ValueId,
    idx_len: usize,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(index);
    roots.protect(value);
    let mut parent = roots.protect(object);
    heap.check_allocation(idx_len, size_of::<(ValueId, ValueId)>())?;
    let mut path = Vec::new();
    for i in 0..idx_len {
        heap.check_numerical_limits()?;
        let key = roots.protect(extract_elements(heap, interner, index, &[i])?);
        path.push((parent, key));
        if i + 1 < idx_len {
            let child =
                subset::recursive_index_step(heap, interner, parent, index, i, 0, caller_env);
            // GNU vectorIndex reports a missing parent against the
            // replacement call itself. Keep a diagnostic call distinct
            // from the setter rewritten to assignment syntax on unwind.
            if matches!(
                &child,
                Err(RSignal::Error(err)) if matches!(err.as_ref(), EvalError::Condition(_))
            ) && heap.conditions.error_call == ValueId::NIL
                && let Some((setter, _)) = heap.eval.replacement_call
                && setter == heap.eval.primitive_call
                && let Some(call @ RObject::Language { .. }) = heap.object(setter).cloned()
            {
                let call = heap.alloc(call);
                r_core::eval::set_error_call(heap, interner, call);
            }
            parent = roots.protect(child?);
        }
    }
    let mut updated = value;
    for (parent, key) in path.into_iter().rev() {
        let step = heap.eval.eval_roots.frame();
        let args = step.protect(promise_args(heap, &[parent, key, updated], caller_env));
        updated = roots.protect(subset2_assign_primitive(heap, interner, args, caller_env)?);
    }
    Ok(updated)
}

/// Numeric slots are zero based. Deleting a list entry beyond the largest
/// representable vector length is a no-op and needs no allocation.
#[derive(Clone, Copy)]
enum Slot {
    Num(usize),
    Name(InternedStr),
}

fn resolve_slot(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
) -> Result<Option<Slot>, RSignal> {
    let length = vector_length(heap, object).unwrap_or(0);
    let slot = match heap.object(index) {
        Some(RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_)) => {
            let (number, origin) = match heap.object(index) {
                Some(RObject::Real(values)) => (values[0], "OneIndex <real>"),
                Some(RObject::Integer(values) | RObject::Logical(values)) => {
                    (f64::from(values[0]), "integerOneIndex")
                }
                _ => unreachable!(),
            };
            if value == ValueId::NIL
                && (number.is_nan() || number.trunc() > length as f64)
                && matches!(
                    heap.object(object),
                    Some(RObject::List(_) | RObject::Expression(_))
                )
            {
                return Ok(None);
            }
            if number.is_nan() {
                return Err(EvalError::TypeError("[[ ]] subscript out of bounds").into());
            }
            // OneIndex subtracts one in floating point before converting
            // the offset. Preserve this order beyond exact integer precision.
            // NULL deletion outside a list is a no-op, even on Wasm where
            // these offsets cannot be represented as usize.
            if number > (1u64 << 52) as f64
                && !matches!(heap.object(object), Some(RObject::Environment { .. }))
            {
                let offset = (number - 1.0) as i64;
                let requested = offset.checked_add(1).ok_or(EvalError::TypeError(
                    "negative length vectors are not allowed",
                ))?;
                return Err(EvalError::Condition(format!(
                    "cannot allocate vector of length {requested}"
                ))
                .into());
            }
            let selected = if number >= 1.0 {
                number as i64
            } else if number > -1.0 || length < 2 {
                return Err(EvalError::Condition(format!(
                    "attempt to select less than one element in {origin}"
                ))
                .into());
            } else if length == 2 && number > -3.0 {
                3 + number as i64
            } else {
                return Err(EvalError::Condition(format!(
                    "attempt to select more than one element in {origin}"
                ))
                .into());
            };
            Slot::Num(
                usize::try_from(selected)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?
                    - 1,
            )
        }
        Some(RObject::String(values)) => {
            let name = values[0];
            if matches!(heap.object(object), Some(RObject::Environment { .. })) {
                return Ok(Some(Slot::Name(name)));
            }
            // OneIndex matches existing NA names, unlike [<- which always
            // allocates a fresh slot for a missing character subscript.
            let names = attributes::raw_names(heap, interner, object)?;
            let key = matching::string_match_key(interner, name, heap.io.native_encoding);
            if let Some(RObject::String(entries)) = heap.object(names)
                && let Some(pos) = entries.iter().position(|&n| {
                    !interner.string_bytes(n).is_empty()
                        && matching::string_match_key(interner, n, heap.io.native_encoding) == key
                })
            {
                Slot::Num(pos)
            } else {
                Slot::Name(name)
            }
        }
        _ => return Err(EvalError::TypeError("unsupported [[<- index").into()),
    };

    Ok(Some(slot))
}

fn write_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    slot: Slot,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let name = match slot {
        Slot::Name(id) => interner.string_text(id).to_string(),
        Slot::Num(_) => {
            return Err(EvalError::TypeError("wrong args for environment subassignment").into());
        }
    };
    let sym = interner.intern_symbol(&name);
    if let Some(existing) = r_core::env::lookup_in_frame(heap, object, sym) {
        if existing.locked {
            return Err(EvalError::Condition(format!(
                "cannot change value of locked binding for '{}'",
                name
            ))
            .into());
        }
        if existing.active {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(object);
            roots.protect(existing.value);
            roots.protect(value);
            invoke_active_write(heap, interner, existing.value, value, caller_env)?;
            return Ok(object);
        }
    }
    r_core::env::define(heap, object, sym, value).map_err(|error| {
        RSignal::error(EvalError::Condition(
            error.message(interner.symbol_name(sym)),
        ))
    })?;
    Ok(object)
}

fn write_null(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    slot: Slot,
    value: ValueId,
) -> EvalResult {
    if value == ValueId::NIL {
        return Ok(value);
    }
    match slot {
        Slot::Name(name) => {
            let result = heap.alloc(RObject::List(vec![value]));
            let names = heap.alloc(RObject::String(vec![name]));
            copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
        }
        Slot::Num(pos) => {
            let mut items = Vec::new();
            grow_replacement(heap, &mut items, pos + 1, ValueId::NIL, 0)?;
            items[pos] = value;
            Ok(heap.alloc(RObject::List(items)))
        }
    }
}

fn write_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    slot: Slot,
    value: ValueId,
) -> EvalResult {
    let is_null_value = value == ValueId::NIL;
    let is_expression = matches!(heap.object(object), Some(RObject::Expression(_)));
    if is_expression && !is_null_value {
        match heap.object(value) {
            Some(RObject::List(_)) => {
                return Err(EvalError::Condition(
                    "incompatible types (from expression to list) in [[ assignment".to_string(),
                )
                .into());
            }
            Some(RObject::Raw(_) | RObject::Closure { .. } | RObject::Environment { .. }) => {
                let ty = types::type_name(heap, value);
                return Err(EvalError::Condition(format!(
                    "incompatible types (from expression to {ty}) in subassignment type fix"
                ))
                .into());
            }
            _ => {}
        }
    }

    let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(object) else {
        return Err(EvalError::TypeError("invalid list target").into());
    };
    let mut items = items.clone();
    let pos = match slot {
        Slot::Num(pos) => pos,
        Slot::Name(_) => items.len(),
    };
    if !is_null_value && pos < items.len() {
        items[pos] = value;
        let result = heap.alloc(if is_expression {
            RObject::Expression(items)
        } else {
            RObject::List(items)
        });
        copy_shallow_attributes(heap, object, result);
        return Ok(result);
    }
    if is_null_value && pos >= items.len() {
        return Ok(object);
    }
    let source_names = attributes::raw_names(heap, interner, object)?;
    let mut names = match heap.object(source_names) {
        Some(RObject::String(names)) => Some(names.clone()),
        _ => None,
    };
    if is_null_value {
        items.remove(pos);
        if let Some(names) = &mut names
            && pos < names.len()
        {
            names.remove(pos);
        }
    } else {
        let needs_names = names.is_some() || matches!(slot, Slot::Name(_));
        let companion = if needs_names {
            size_of::<InternedStr>()
        } else {
            0
        };
        grow_replacement(heap, &mut items, pos + 1, ValueId::NIL, companion)?;
        items[pos] = value;
        if needs_names {
            let names = names.get_or_insert_with(Vec::new);
            grow_replacement(heap, names, pos + 1, interner.intern_string(""), 0)?;
            if let Slot::Name(name) = slot {
                names[pos] = name;
            }
        }
    }
    let result = heap.alloc(if is_expression {
        RObject::Expression(items)
    } else {
        RObject::List(items)
    });
    // Resizing invalidates the shape. One-dimensional dimnames become
    // ordinary names, while unrelated attributes survive the resize.
    arithmetic::copy_most_attribs(heap, interner, object, result);
    if let Some(names) = names {
        let names = heap.alloc(RObject::String(names));
        return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
    }
    Ok(result)
}

/// Pairlist assignment uses a selection over cells. Logical subscripts
/// recycle and negative subscripts exclude one cell, even for `[[<-`.
enum CellSelection {
    None,
    One(Slot),
    AllExcept(Option<usize>),
}

fn select_cells(
    heap: &Heap,
    index: ValueId,
    len: usize,
    deleting: bool,
) -> Result<CellSelection, RSignal> {
    use r_core::object::NA_INTEGER;
    let number = match heap.object(index) {
        Some(RObject::String(v)) => return Ok(CellSelection::One(Slot::Name(v[0]))),
        Some(RObject::Logical(v)) => {
            return Ok(match v[0] {
                0 => CellSelection::None,
                NA_INTEGER if len == 1 || deleting => CellSelection::None,
                _ => CellSelection::AllExcept(None),
            });
        }
        Some(RObject::Integer(v)) if v[0] == NA_INTEGER => return Ok(CellSelection::None),
        Some(RObject::Integer(v)) => f64::from(v[0]),
        Some(RObject::Real(v)) => v[0].trunc(),
        _ => return Err(EvalError::TypeError("invalid subscript in list assign").into()),
    };
    if !number.is_finite() || number == 0. {
        return Ok(CellSelection::None);
    }
    if number < 0. {
        let excluded = (-number <= len as f64).then(|| (-number as usize) - 1);
        return Ok(CellSelection::AllExcept(excluded));
    }
    let position = usize::try_from(number as u64)
        .ok()
        .filter(|&n| n < usize::MAX)
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    Ok(CellSelection::One(Slot::Num(position - 1)))
}

/// A call's head is its first cell. Keeping tags with their values avoids
/// shifting argument names when a cell is deleted, including the head.
fn write_cells(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
) -> EvalResult {
    let mut is_call = matches!(heap.object(object), Some(RObject::Language { .. }));
    let mut cells = if let Some(RObject::Language { car, cdr, tag }) = heap.object(object) {
        let mut cells = vec![(*car, *tag)];
        cells.extend(pairlist_cells(heap, *cdr));
        cells
    } else {
        pairlist_cells(heap, object)
    };
    let deleting = value == ValueId::NIL && get_attrib(heap, interner, object, "dim").is_none();
    let slot = match select_cells(heap, index, cells.len(), deleting)? {
        CellSelection::None => return Ok(object),
        CellSelection::One(slot) => slot,
        CellSelection::AllExcept(excluded) if deleting => {
            let Some(keep) = excluded else {
                return Ok(ValueId::NIL);
            };
            return rebuild_cells(heap, object, is_call && keep == 0, vec![cells[keep]]);
        }
        CellSelection::AllExcept(excluded) => {
            let mut positions = (0..cells.len()).filter(|&i| Some(i) != excluded);
            let Some(pos) = positions.next() else {
                return Ok(object);
            };
            if positions.next().is_some() {
                return Err(EvalError::TypeError("invalid subscript in list assign").into());
            }
            Slot::Num(pos)
        }
    };
    let (pos, new_tag) = match slot {
        Slot::Num(pos) => (pos, None),
        Slot::Name(name) => {
            let text = match interner.string_text(name) {
                "\0NA" => "NA",
                text => text,
            };
            let pos = cells.iter().position(|&(_,tag)| {
                matches!(heap.object(tag), Some(RObject::Symbol { name: sym, .. }) if interner.symbol_name(*sym) == text)
            });
            (pos.unwrap_or(cells.len()), Some(text.to_owned()))
        }
    };
    if deleting {
        if pos >= cells.len() {
            return Err(EvalError::TypeError("subscript out of bounds").into());
        }
        cells.remove(pos);
        is_call &= pos != 0;
    } else {
        if pos >= cells.len() {
            grow_replacement(
                heap,
                &mut cells,
                pos + 1,
                (ValueId::NIL, ValueId::NIL),
                size_of::<RObject>(),
            )?;
            if let Some(text) = new_tag {
                if text.is_empty() {
                    return Err(
                        EvalError::TypeError("attempt to use zero-length variable name").into(),
                    );
                }
                let sym = interner.intern_symbol(&text);
                cells[pos].1 = symbol_object(heap, sym);
            }
        }
        cells[pos].0 = value;
    }
    rebuild_cells(heap, object, is_call, cells)
}

fn rebuild_cells(
    heap: &mut Heap,
    object: ValueId,
    is_call: bool,
    cells: Vec<(ValueId, ValueId)>,
) -> EvalResult {
    let mut result = ValueId::NIL;
    for (i, (car, tag)) in cells.into_iter().enumerate().rev() {
        result = heap.alloc(if is_call && i == 0 {
            RObject::Language {
                car,
                cdr: result,
                tag,
            }
        } else {
            RObject::Pairlist {
                car,
                cdr: result,
                tag,
            }
        });
    }
    if result != ValueId::NIL {
        copy_shallow_attributes(heap, object, result);
    }
    Ok(result)
}
