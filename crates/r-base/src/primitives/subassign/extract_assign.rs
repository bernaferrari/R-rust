use super::super::dataframe::prepare_df_column;
use super::super::*;
use super::array::signal_missing_subscript_error;
use super::helpers::grow_replacement;

/// `[[<-(x, index, value)` — GNU's single-element replacement: lists replace,
/// extend or delete by numeric or character index exactly as do_subassign2;
/// atomic vectors replace one element with coercion, extending by at most
/// one position; environments define through reference semantics exactly
/// as `$<-` does. NULL values delete list elements rather than storing
/// the null constant.
pub fn subset2_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — the single replacement dispatches
    // its `[[<-.class` method before the default arrangement applies.
    let raw = raw_args(heap, args);
    if raw.len() >= 3
        && let Some(dispatched) =
            replace_s3_dispatch(heap, interner, args, &raw, caller_env, "[[<-.")?
    {
        return Ok(dispatched);
    }
    if raw.len() == 3 && raw[1] == ValueId::MISSING {
        let target = eval(heap, interner, raw[0], caller_env)?;
        let object = force_if_promise(heap, interner, target)?;
        return Err(signal_missing_subscript_error(
            heap, interner, object, caller_env,
        ));
    }
    let operands = eval_args_up_to(heap, interner, args, caller_env, raw.len().max(3))?;
    if operands.len() < 3 {
        return Err(EvalError::TypeError("[[<- requires at least 3 arguments").into());
    }
    let Some(&last_operand) = operands.last() else {
        return Err(EvalError::TypeError("[[<- requires at least 3 arguments").into());
    };
    let object = force_if_promise(heap, interner, operands[0])?;
    let value = force_if_promise(heap, interner, last_operand)?;
    let mut index = force_if_promise(heap, interner, operands[1])?;
    // A symbol selects by its print name for [[<- (PR 17314). Normalize
    // before resolving the slot so atomic replacement uses the same name.
    if operands.len() == 3
        && let Some(RObject::Symbol { name, .. }) = heap.object(index)
    {
        if matches!(heap.object(object), Some(RObject::Environment { .. })) {
            return Err(EvalError::TypeError("wrong args for environment subassignment").into());
        }
        let text = interner.symbol_name(*name).to_owned();
        index = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
    }
    if operands.len() > 3 {
        let dims: Vec<usize> = match get_attrib(heap, interner, object, "dim") {
            Some(dim) => match heap.object(dim) {
                Some(RObject::Integer(v)) => v.iter().map(|d| *d as usize).collect(),
                Some(RObject::Real(v)) => v.iter().map(|d| *d as usize).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let nsubs = operands.len() - 2;
        if nsubs != dims.len() {
            return Err(EvalError::TypeError("incorrect number of subscripts").into());
        }
        let dn_parts: Vec<ValueId> = match get_attrib(heap, interner, object, "dimnames") {
            Some(dn) => match heap.object(dn) {
                Some(RObject::List(parts)) => parts.clone(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let mut linear = 0usize;
        let mut stride = 1usize;
        for (k, &dim_len) in dims.iter().enumerate() {
            let sub = force_if_promise(heap, interner, operands[1 + k])?;
            let pos0 = match heap.object(sub) {
                Some(RObject::Integer(v)) => {
                    if v.is_empty() {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if v.len() > 1 {
                        return Err(EvalError::Condition(
                            "attempt to select more than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    let idx = v[0];
                    if idx == r_core::object::NA_INTEGER {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    if idx == 0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if idx > 0 {
                        (idx - 1) as usize
                    } else {
                        let excluded = idx.unsigned_abs() as usize;
                        let remaining = if excluded <= dim_len {
                            dim_len - 1
                        } else {
                            dim_len
                        };
                        if remaining == 0 {
                            return Err(EvalError::Condition(
                                "attempt to select less than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if remaining > 1 {
                            return Err(EvalError::Condition(
                                "attempt to select more than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        // Exactly one position remains in 0..dim_len.
                        if excluded == 1 { 1 } else { 0 }
                    }
                }
                Some(RObject::Real(v)) => {
                    if v.is_empty() {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if v.len() > 1 {
                        return Err(EvalError::Condition(
                            "attempt to select more than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    let x = v[0];
                    if x.is_nan() {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    let t = x.trunc();
                    if t == 0.0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if t > 0.0 {
                        if t > dim_len as f64 {
                            return Err(EvalError::Condition(
                                "subscript out of bounds".to_string(),
                            )
                            .into());
                        }
                        (t as usize) - 1
                    } else {
                        let abs_t = -t;
                        let in_range = abs_t <= dim_len as f64;
                        let remaining = if in_range { dim_len - 1 } else { dim_len };
                        if remaining == 0 {
                            return Err(EvalError::Condition(
                                "attempt to select less than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if remaining > 1 {
                            return Err(EvalError::Condition(
                                "attempt to select more than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if abs_t == 1.0 { 1 } else { 0 }
                    }
                }
                Some(RObject::Logical(v)) => {
                    if v.len() != 1 {
                        return Err(EvalError::Condition(
                            if v.is_empty() {
                                "attempt to select less than one element in get1index"
                            } else {
                                "attempt to select more than one element in get1index"
                            }
                            .to_string(),
                        )
                        .into());
                    }
                    if v[0] == r_core::object::NA_INTEGER {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    if v[0] == 0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    0
                }
                Some(RObject::String(v)) if v.len() == 1 => {
                    let wanted = interner.string_text(v[0]).to_string();
                    let margin_names = dn_parts
                        .get(k)
                        .copied()
                        .map(|id| string_vec(heap, interner, id))
                        .unwrap_or_default();
                    margin_names
                        .iter()
                        .position(|s| s == &wanted)
                        .ok_or(EvalError::Condition("subscript out of bounds".to_string()))?
                }
                _ => return Err(EvalError::TypeError("invalid subscript type").into()),
            };
            if pos0 >= dim_len {
                return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
            }
            linear += pos0 * stride;
            stride *= dim_len;
        }
        index = heap.alloc(RObject::Integer(vec![(linear + 1) as i32]));
    }
    // Walk a recursive [[<- path one level at a time. Keep each parent
    // alive across dispatch, then rebuild in reverse without consuming
    // native stack or copying the remaining subscript at each step.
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
        let roots = heap.eval.eval_roots.frame();
        roots.protect(index);
        roots.protect(value);
        let mut parent = roots.protect(object);
        heap.check_allocation(idx_len, size_of::<(ValueId, ValueId)>())?;
        let mut path = Vec::new();
        let arguments = |heap: &mut Heap, parent: ValueId, key: ValueId, replacement: ValueId| {
            let mut args = ValueId::NIL;
            for actual in [replacement, key, parent] {
                let car = heap.alloc(RObject::Promise {
                    expr: actual,
                    env: caller_env,
                    value: actual,
                });
                args = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: args,
                    tag: ValueId::NIL,
                });
            }
            args
        };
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
            let args = step.protect(arguments(heap, parent, key, updated));
            updated = roots.protect(subset2_assign_primitive(heap, interner, args, caller_env)?);
        }
        return Ok(updated);
    }

    // OneIndex selects exactly one element. Only a two-element
    // target can use a negative index to select its complement.
    let length = vector_length(heap, object).unwrap_or(0);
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
        match vector_length(heap, value).unwrap_or(1) {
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
    if idx_len == 0 {
        return Err(
            EvalError::TypeError("attempt to select less than one element in OneIndex").into(),
        );
    }
    if idx_len > 1 {
        return Err(
            EvalError::TypeError("attempt to select more than one element in vectorIndex").into(),
        );
    }
    enum Slot {
        Num(i64),
        Name(r_core::intern::InternedStr),
    }
    let slot = match heap.object(index) {
        Some(RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_)) => {
            let (number, origin) = match heap.object(index) {
                Some(RObject::Real(values)) => (values[0], "OneIndex <real>"),
                Some(RObject::Integer(values) | RObject::Logical(values)) => {
                    (f64::from(values[0]), "integerOneIndex")
                }
                _ => unreachable!(),
            };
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
                if value == ValueId::NIL && matches!(heap.object(object), Some(RObject::List(_))) {
                    return Ok(object);
                }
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
            if number < 1.0 || matches!(heap.object(index), Some(RObject::Logical(_))) {
                index = heap.alloc(RObject::Integer(vec![selected as i32]));
            }
            Slot::Num(selected)
        }
        Some(RObject::String(values)) => Slot::Name(values[0]),
        _ => return Err(EvalError::TypeError("unsupported [[<- index").into()),
    };

    // Environments define by name through reference semantics — GNU's
    // environment [[<- exactly as its $<-.
    if let Some(RObject::Environment { .. }) = heap.object(object) {
        let name = match slot {
            Slot::Name(id) => interner.string_text(id).to_string(),
            Slot::Num(_) => {
                return Err(EvalError::TypeError("environment [[<- requires a name").into());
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
        return Ok(object);
    }

    let is_null_value = value == ValueId::NIL;
    let value = if !is_null_value && let Some((nrow, _)) = data_frame_shape(heap, interner, object)
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        prepare_df_column(heap, interner, value, nrow, caller_env)?
    } else {
        value
    };

    if let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(object) {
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
        let items = items.clone();
        let empty_id = interner.intern_string("");
        let source_names = get_attrib(heap, interner, object, "names");
        let mut names = match source_names.and_then(|id| heap.object(id)) {
            Some(RObject::String(entries)) => entries.clone(),
            _ => vec![empty_id; items.len()],
        };
        if names.len() < items.len() {
            names.resize(items.len(), empty_id);
        }
        let mut new_items = items;
        match slot {
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let pos = usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                if pos < new_items.len() {
                    if is_null_value {
                        new_items.remove(pos);
                        names.remove(pos);
                    } else {
                        new_items[pos] = value;
                    }
                } else if !is_null_value {
                    let len = pos
                        .checked_add(1)
                        .ok_or(EvalError::TypeError("allocation is too large"))?;
                    grow_replacement(
                        heap,
                        &mut new_items,
                        len,
                        ValueId::NIL,
                        size_of::<r_core::intern::InternedStr>(),
                    )?;
                    grow_replacement(heap, &mut names, len, empty_id, 0)?;
                    new_items[pos] = value;
                }
            }
            Slot::Name(name_id) => {
                let native = heap.io.native_encoding;
                let wanted_key = matching::string_match_key(interner, name_id, native);
                match names.iter().position(|n| {
                    !interner.string_bytes(*n).is_empty()
                        && matching::string_match_key(interner, *n, native) == wanted_key
                }) {
                    Some(pos) => {
                        if is_null_value {
                            new_items.remove(pos);
                            names.remove(pos);
                        } else {
                            new_items[pos] = value;
                        }
                    }
                    None => {
                        if !is_null_value {
                            new_items.push(value);
                            names.push(name_id);
                        }
                    }
                }
            }
        }
        let result = if is_expression {
            heap.alloc(RObject::Expression(new_items))
        } else {
            heap.alloc(RObject::List(new_items))
        };
        // Deleting the final named element retains names=character(0).
        let has_names =
            source_names.is_some() || names.iter().any(|n| !interner.string_bytes(*n).is_empty());
        let names_vec = if has_names {
            Some(heap.alloc(RObject::String(names)))
        } else {
            None
        };
        let mut out = result;
        let source_chain = heap
            .get(object)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let mut chain_entries: Vec<(String, ValueId)> = Vec::new();
        let mut cursor = source_chain;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                        chain_entries.push((interner.symbol_name(*name).to_string(), *car));
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        let mut saw_names = false;
        for (attr_name, av) in chain_entries {
            if attr_name == "names" {
                saw_names = true;
                if let Some(nv) = names_vec {
                    out = copy_with_attrib(heap, interner, out, "names", nv)
                        .map_err(RSignal::from)?;
                }
            } else {
                out =
                    copy_with_attrib(heap, interner, out, &attr_name, av).map_err(RSignal::from)?;
            }
        }
        if !saw_names && let Some(nv) = names_vec {
            out = copy_with_attrib(heap, interner, out, "names", nv).map_err(RSignal::from)?;
        }
        return Ok(out);
    }

    // NULL object: element replacement materializes the minimal list GNU
    // grows from nothing — numeric positions padding with NULL and character
    // positions carrying their name. Assigning NULL deletes nothing and
    // therefore leaves NULL itself exactly as do_subassign2 arranges.
    if object == ValueId::NIL {
        if is_null_value {
            return Ok(ValueId::NIL);
        }
        match slot {
            Slot::Name(name) => {
                let result = heap.alloc(RObject::List(vec![value]));
                let interned = vec![name];
                let names_vec = heap.alloc(RObject::String(interned));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let len = usize::try_from(n)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                let mut items = Vec::new();
                grow_replacement(heap, &mut items, len, ValueId::NIL, 0)?;
                items[len - 1] = value;
                return Ok(heap.alloc(RObject::List(items)));
            }
        }
    }

    // GNU's language rules exactly — calls decomposing into head and
    // argument elements exactly as the pairlist arrangement arranges, NULL
    // deletion rebuilding the call without the element exactly as the
    // list arrangement arranges, the object's attributes carrying across.
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(object).cloned() {
        let mut elements: Vec<ValueId> = vec![car];
        let mut tags: Vec<ValueId> = Vec::new();
        let mut cursor = cdr;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist {
                    car,
                    cdr: next,
                    tag,
                }) => {
                    elements.push(*car);
                    tags.push(*tag);
                    cursor = *next;
                }
                _ => break,
            }
        }
        let is_null_value = value == ValueId::NIL;
        let (pos, new_tag) = match slot {
            Slot::Num(0) => return Ok(object),
            Slot::Num(n) if n < 0 => return Err(EvalError::TypeError("negative [[<- index").into()),
            Slot::Num(n) => (
                usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?,
                ValueId::NIL,
            ),
            Slot::Name(name) => {
                let text = interner.string_text(name).to_owned();
                let position = tags.iter().position(|tag| matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == text));
                match position {
                    Some(i) => (i + 1, ValueId::NIL),
                    None => {
                        let sym = interner.intern_symbol(&text);
                        (
                            elements.len(),
                            evaluation::name_sym_obj(heap, interner, sym),
                        )
                    }
                }
            }
        };
        if pos < elements.len() {
            if is_null_value {
                elements.remove(pos);
                if pos > 0 && pos - 1 < tags.len() {
                    tags.remove(pos - 1);
                }
            } else {
                elements[pos] = value;
            }
        } else if !is_null_value {
            let count = pos
                .checked_add(1)
                .ok_or(EvalError::TypeError("allocation is too large"))?;
            let bytes = size_of::<RObject>() + 2 * size_of::<ValueId>();
            heap.check_allocation(count, bytes)?;
            if count > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
                return Err(EvalError::TypeError("allocation is too large").into());
            }
            elements.resize(pos, ValueId::NIL);
            tags.resize(pos - 1, ValueId::NIL);
            elements.push(value);
            tags.push(new_tag);
        }
        let Some(&head) = elements.first() else {
            return Ok(ValueId::NIL);
        };
        let mut chain = ValueId::NIL;
        // The pairlist tags are the call's argument names, not a names
        // attribute. Rebuilding without them silently turns weights=
        // into positional data= in model.frame construction, so they
        // ride element replacement exactly as GNU's LANGSXP cells do.
        for (index, item) in elements[1..].iter().enumerate().rev() {
            let tag = tags.get(index).copied().unwrap_or(ValueId::NIL);
            chain = heap.alloc(RObject::Pairlist {
                car: *item,
                cdr: chain,
                tag,
            });
        }
        let result = heap.alloc(RObject::Language {
            car: head,
            cdr: chain,
            tag: ValueId::NIL,
        });
        // The attribute chain copies across exactly as GNU's
        // replacement arranges — the terms attribute riding it.
        let original_chain = heap.get(object).map(|s| s.attrib).unwrap_or(ValueId::NIL);
        if let Some(slot_ref) = heap.get_mut(result) {
            slot_ref.attrib = original_chain;
        }
        return Ok(result);
    }

    // Pairlist [[<- replacement: replace/extend/delete cells while preserving
    // pairlist storage and existing attributes (such as dim/dimnames).
    if matches!(heap.object(object), Some(RObject::Pairlist { .. })) {
        let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
        let mut cursor = object;
        while let Some((car, next, tag)) = pairlist_parts(heap, cursor) {
            cells.push((car, tag));
            if next == ValueId::NIL {
                break;
            }
            cursor = next;
        }
        let has_dim = get_attrib(heap, interner, object, "dim").is_some();
        match slot {
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let pos = usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                if pos < cells.len() {
                    if is_null_value && !has_dim {
                        cells.remove(pos);
                    } else {
                        cells[pos].0 = value;
                    }
                } else if !is_null_value {
                    let len = pos
                        .checked_add(1)
                        .ok_or(EvalError::TypeError("allocation is too large"))?;
                    grow_replacement(
                        heap,
                        &mut cells,
                        len,
                        (ValueId::NIL, ValueId::NIL),
                        size_of::<RObject>(),
                    )?;
                    cells[pos].0 = value;
                }
            }
            Slot::Name(name) => {
                let hit = cells.iter().position(|(_, tag)| {
                    matches!(heap.object(*tag), Some(RObject::Symbol { name: s, .. }) if interner.symbol_name(*s) == interner.string_text(name))
                });
                match hit {
                    Some(pos) => {
                        if is_null_value && !has_dim {
                            cells.remove(pos);
                        } else {
                            cells[pos].0 = value;
                        }
                    }
                    None if !is_null_value => {
                        let name_text = interner.string_text(name).to_string();
                        let sym = interner.intern_symbol(&name_text);
                        let tag = heap.alloc(RObject::Symbol {
                            name: sym,
                            value: ValueId::NIL,
                            internal: ValueId::NIL,
                        });
                        cells.push((value, tag));
                    }
                    None => {}
                }
            }
        }
        let mut result = ValueId::NIL;
        for (car, tag) in cells.into_iter().rev() {
            result = heap.alloc(RObject::Pairlist {
                car,
                cdr: result,
                tag,
            });
        }
        if result != ValueId::NIL
            && let Some(original_chain) = heap.get(object).map(|slot| slot.attrib)
            && original_chain != ValueId::NIL
            && let Some(slot_ref) = heap.get_mut(result)
        {
            slot_ref.attrib = original_chain;
        }
        return Ok(result);
    }

    // Atomic vectors: single-element replacement with coercion — reuse the
    // [<- core, which already implements GNU's rank promotion and recycling
    // for exactly one position.
    let length = vector_length(heap, object);
    if length.is_some() {
        return subset_replace(heap, interner, object, index, value, caller_env);
    }

    Err(EvalError::TypeError("[[<- requires a list, vector or environment").into())
}
