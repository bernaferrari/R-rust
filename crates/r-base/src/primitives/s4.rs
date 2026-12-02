use super::*;

/// setClass(name, slots, contains) — register the definition in the heap
/// class table exactly as GNU's session-wide registry. Returns invisible.
pub fn setclass_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut class_name = String::new();
    let mut slots: Vec<(String, String)> = Vec::new();
    let mut contains: Option<String> = None;
    let mut validity: Option<ValueId> = None;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("slots") => {
                let types = string_vec(heap, interner, v);
                let names: Vec<String> = match get_attrib(heap, interner, v, "names") {
                    Some(n) => string_vec(heap, interner, n),
                    None => Vec::new(),
                };
                for (index, ty) in types.iter().enumerate() {
                    let slot_name = names.get(index).cloned().unwrap_or_default();
                    slots.push((slot_name, ty.clone()));
                }
            }
            Some("contains") => {
                contains = string_operand(heap, interner, v);
            }
            // GNU stores the validity closure on the class exactly as
            // methods' class representation — validObject invokes it.
            Some("validity") => {
                validity = Some(v);
            }
            _ => {
                if positional == 1 {
                    class_name = string_operand(heap, interner, v).unwrap_or_default();
                } else if positional == 2 {
                    // GNU's representation arrangement exactly — the second
                    // positional carrying the representation object exactly
                    // as methods arranges, named elements answering slots,
                    // unnamed the superclass lattice.
                    if let Some(RObject::List(items)) = heap.object(v).cloned() {
                        let names: Vec<String> = match get_attrib(heap, interner, v, "names") {
                            Some(n) => string_vec(heap, interner, n),
                            None => Vec::new(),
                        };
                        for (index, item) in items.iter().enumerate() {
                            let ty = string_operand(heap, interner, *item).unwrap_or_default();
                            let slot_name = names.get(index).cloned().unwrap_or_default();
                            if slot_name.is_empty() {
                                if contains.is_none() {
                                    contains = Some(ty.clone());
                                }
                            } else {
                                slots.push((slot_name, ty));
                            }
                        }
                    }
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    heap.eval
        .s4_classes
        .insert(class_name.clone(), (slots, contains, validity));
    // GNU's generator return exactly: setClass answers a closure whose
    // formals are bare dots and whose body forwards to new() — calling
    // the class name constructs instances exactly as
    // mList(list(1, letters)) arranging new("mList2", ...) does.
    let dots_sym = {
        let sym = interner.intern_symbol("...");
        heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let formals = heap.alloc(RObject::Pairlist {
        car: ValueId::MISSING,
        cdr: ValueId::NIL,
        tag: dots_sym,
    });
    let new_sym = {
        let sym = interner.intern_symbol("new");
        heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let class_str = heap.alloc(RObject::String(vec![interner.intern_string(&class_name)]));
    let dots_sym2 = {
        let sym = interner.intern_symbol("...");
        heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let arg_tail = heap.alloc(RObject::Pairlist {
        car: dots_sym2,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let arg_list = heap.alloc(RObject::Pairlist {
        car: class_str,
        cdr: arg_tail,
        tag: ValueId::NIL,
    });
    let body = heap.alloc(RObject::Language {
        car: new_sym,
        cdr: arg_list,
        tag: ValueId::NIL,
    });
    let generator = heap.alloc(RObject::Closure {
        formals,
        body,
        env: caller_env,
    });
    heap.eval.visible = false;
    Ok(generator)
}

/// All slots of a class — own first, then the contains chain exactly as
/// GNU's slot ordering.
pub fn s4_all_slots(heap: &Heap, class: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut current = Some(class.to_string());
    while let Some(name) = current {
        match heap.eval.s4_classes.get(&name) {
            Some((slots, parent, _validity)) => {
                out.extend(slots.iter().cloned());
                current = parent.clone();
            }
            None => break,
        }
    }
    out
}

/// Class membership through the contains chain exactly as GNU's is().
pub fn s4_inherits(heap: &Heap, class: &str, target: &str) -> bool {
    let mut current = Some(class.to_string());
    while let Some(name) = current {
        if name == target {
            return true;
        }
        current = match heap.eval.s4_classes.get(&name) {
            Some((_, parent, _validity)) => parent.clone(),
            None => None,
        };
    }
    false
}

/// new("Class", slot = value, ...) — instantiate the S4 object as a named
/// list carrying the slot values plus the class attribute exactly as
/// GNU's attribute-backed S4SXP.
pub fn new_s4_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut class_name = String::new();
    let mut supplied: Vec<(String, ValueId)> = Vec::new();
    let mut positional = 0usize;
    let mut data_positional: Option<ValueId> = None;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name {
            Some(name) => supplied.push((name, v)),
            None => {
                if positional == 1 {
                    class_name = string_operand(heap, interner, v).unwrap_or_default();
                } else if positional == 2 {
                    data_positional = Some(v);
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if !heap.eval.s4_classes.contains_key(&class_name)
        && let Some(definition) = baked_class(heap, interner, &class_name)?
        && let Some(prototype) = get_attrib(heap, interner, definition, "prototype")
        && prototype != ValueId::NIL
    {
        let class = get_attrib(heap, interner, definition, "className")
            .ok_or(EvalError::TypeError("invalid class definition"))?;
        let mut result = copy_with_attrib(heap, interner, prototype, "class", class)?;
        heap.get_mut(result).unwrap().flags.s4 = true;
        if let Some(value) = data_positional {
            result = s4_slot_set(heap, interner, result, ".Data", value)?;
        }
        for (name, value) in supplied {
            result = s4_slot_set(heap, interner, result, &name, value)?;
        }
        return Ok(result);
    }
    // Slots in definition order — own first then inherited — missing
    // values filling with the type's empty prototype exactly as GNU.
    let all_slots = s4_all_slots(heap, &class_name);
    let mut items: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (slot_name, slot_type) in &all_slots {
        let value = match supplied.iter().find(|(n, _)| n == slot_name) {
            Some((_, v)) => *v,
            None => match slot_type.as_str() {
                "character" => heap.alloc(RObject::String(Vec::new())),
                "integer" => heap.alloc(RObject::Integer(Vec::new())),
                "logical" => heap.alloc(RObject::Logical(Vec::new())),
                _ => heap.alloc(RObject::Real(Vec::new())),
            },
        };
        items.push(value);
        names.push(slot_name.clone());
    }
    // GNU's .Data discipline exactly: a class containing list spreads
    // its data payload as the object's own elements — supplied either
    // as the second positional argument or the named .Data slot —
    // the slot machinery yielding to the payload when both exist.
    if s4_inherits(heap, &class_name, "list") {
        let payload = supplied
            .iter()
            .find(|(n, _)| n == ".Data")
            .map(|(_, v)| *v)
            .or(data_positional);
        if let Some(payload_id) = payload
            && let Some(RObject::List(elements)) = heap.object(payload_id)
        {
            items = elements.clone();
            names = Vec::new();
        }
    }
    let mut result = heap.alloc(RObject::List(items));
    let names_obj = heap.alloc(RObject::String(
        names.iter().map(|n| interner.intern_string(n)).collect(),
    ));
    result = copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string(&class_name)]));
    result = copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)?;
    Ok(result)
}

/// is(object, class) — class attribute membership through the contains
/// chain exactly as GNU.
pub fn is_s4_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let target = string_operand(heap, interner, operands[1]).unwrap_or_default();
    let mut classes: Vec<String> = match get_attrib(heap, interner, operands[0], "class") {
        Some(c) => string_vec(heap, interner, c),
        None => Vec::new(),
    };
    // GNU's implicit class answers for objects without the attribute
    // exactly as the class documentation arranges — integer extends
    // numeric, double is numeric, every other atomic type is its own
    // typeof, and matrix/array precede the element type.
    if classes.is_empty() {
        let element_classes: Vec<&str> = match heap.object(operands[0]) {
            Some(RObject::Integer(_)) => vec!["integer", "numeric"],
            Some(RObject::Real(_)) => vec!["numeric"],
            Some(RObject::Logical(_)) => vec!["logical"],
            Some(RObject::String(_)) => vec!["character"],
            Some(RObject::Complex(_)) => vec!["complex"],
            Some(RObject::Raw(_)) => vec!["raw"],
            Some(RObject::List(_)) => vec!["list"],
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_)) => vec!["function"],
            Some(RObject::Environment { .. }) => vec!["environment"],
            _ => Vec::new(),
        };
        let has_dim = get_attrib(heap, interner, operands[0], "dim").is_some();
        if has_dim {
            classes.push("matrix".to_string());
            classes.push("array".to_string());
        }
        classes.extend(element_classes.iter().map(|c| c.to_string()));
    }
    let mut hit = classes
        .iter()
        .any(|c| c == &target || s4_inherits(heap, c, &target));
    if !hit
        && let Some(class_name) = classes.first()
        && let Some(definition) = baked_class(heap, interner, class_name)?
        && let Some(contains) = get_attrib(heap, interner, definition, "contains")
    {
        hit = attrib_names(heap, interner, contains)
            .iter()
            .any(|name| name == &target);
    }
    Ok(heap.alloc(RObject::Logical(vec![hit as i32])))
}

/// slot(object, name) — the named-element extraction exactly as GNU's
/// attribute-backed slot storage.
pub fn slot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's name lattice exactly — missing or empty names answering the
    // invalid-type error exactly as the slot arrangement arranges.
    let name_len = match heap.object(operands[1]) {
        Some(RObject::String(vals)) => vals.len(),
        _ => 0,
    };
    let raw_name = string_operand(heap, interner, operands[1]).unwrap_or_default();
    if name_len != 1 || raw_name == "\0NA" || raw_name.is_empty() {
        return Err(EvalError::TypeError("invalid type or length for slot name").into());
    }
    let slot_name = raw_name;
    s4_slot_get(heap, interner, operands[0], &slot_name)
}

/// S4 slot extraction: the object's slot list is a named list — position
/// lookup exactly as the class definition orders it.
pub fn s4_slot_get(
    heap: &mut Heap,
    interner: &SymbolInterner,
    obj: ValueId,
    slot_name: &str,
) -> EvalResult {
    if heap.get(obj).is_some_and(|s| s.flags.s4) {
        if let Some(value) = get_attrib(heap, interner, obj, slot_name) {
            return Ok(
                if matches!(heap.object(value), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "\u{1}NULL\u{1}")
                {
                    ValueId::NIL
                } else {
                    value
                },
            );
        }
        if slot_name == ".Data"
            && let Some(RObject::Closure { .. }) = heap.object(obj)
        {
            return Ok(heap.alloc(heap.object(obj).unwrap().clone()));
        }
    }
    // GNU's .Data pseudo-slot exactly: a class containing list reads its
    // data part — the object's own payload elements — rather than any
    // named slot, the class attribute stripping from the answer.
    if slot_name == ".Data" {
        let class_name = match get_attrib(heap, interner, obj, "class") {
            Some(id) => match heap.object(id) {
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    interner.string_text(vals[0]).to_string()
                }
                _ => String::new(),
            },
            None => String::new(),
        };
        if !class_name.is_empty() && s4_inherits(heap, &class_name, "list") {
            let cloned = match heap.object(obj) {
                Some(RObject::List(items)) => items.clone(),
                _ => Vec::new(),
            };
            // The payload answers as a plain list: element names carry,
            // the S4 class does not — mutating the fresh object's chain
            // exactly as copy-on-write arranges.
            let payload = heap.alloc(RObject::List(cloned));
            return Ok(payload);
        }
    }
    // GNU's object lattice exactly — slot extraction serving only
    // S4-classed objects exactly as the arrangement arranges, plain
    // lists never answering their element names through the slot path.
    let obj_class_for_gate = match get_attrib(heap, interner, obj, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    let is_s4_classed =
        !obj_class_for_gate.is_empty() && heap.eval.s4_classes.contains_key(&obj_class_for_gate);
    if is_s4_classed {
        let names: Vec<String> = match get_attrib(heap, interner, obj, "names") {
            Some(n) => string_vec(heap, interner, n),
            None => Vec::new(),
        };
        if let Some(RObject::List(items)) = heap.object(obj)
            && let Some(pos) = names.iter().position(|n| n == slot_name)
            && let Some(value) = items.get(pos)
        {
            return Ok(*value);
        }
    }
    if slot_name == ".Data" {
        return Ok(ValueId::NIL);
    }
    // GNU's error lattice exactly — S4-classed objects answer the class
    // attribution exactly as the slot arrangement arranges; unclassed
    // input answers the typeof arrangement exactly as slot() arranges.
    let class_name = match get_attrib(heap, interner, obj, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    if !class_name.is_empty() && heap.eval.s4_classes.contains_key(&class_name) {
        return Err(EvalError::TypeError(Box::leak(
            format!(
                "no slot of name \"{}\" for this object of class \"{}\"",
                slot_name, class_name
            )
            .into_boxed_str(),
        ))
        .into());
    }
    let type_name = match heap.object(obj) {
        Some(RObject::Real(_)) => "double",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::String(_)) => "character",
        Some(RObject::List(_)) => "list",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        _ => "NULL",
    };
    Err(EvalError::TypeError(Box::leak(
        format!(
            "cannot get a slot (\"{}\") from an object of type \"{}\"",
            slot_name, type_name
        )
        .into_boxed_str(),
    ))
    .into())
}

/// S4 slot replacement: copy the object's slot list substituting the
/// named position exactly as GNU's `@<-` reconstruction.
pub fn s4_slot_set(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    slot_name: &str,
    value: ValueId,
) -> EvalResult {
    if heap.get(obj).is_some_and(|s| s.flags.s4) {
        if slot_name == ".Data" {
            let body = heap
                .object(value)
                .cloned()
                .ok_or(EvalError::TypeError("invalid data part"))?;
            let attrs = heap.get(obj).unwrap().attrib;
            let result = heap.alloc(body);
            let slot = heap.get_mut(result).unwrap();
            slot.attrib = attrs;
            slot.flags.s4 = true;
            return Ok(result);
        }
        if get_attrib(heap, interner, obj, slot_name).is_some() {
            let stored = if value == ValueId::NIL {
                heap.alloc(RObject::Symbol {
                    name: interner.intern_symbol("\u{1}NULL\u{1}"),
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                })
            } else {
                value
            };
            return Ok(copy_with_attrib(heap, interner, obj, slot_name, stored)?);
        }
    }
    let names: Vec<String> = match get_attrib(heap, interner, obj, "names") {
        Some(n) => string_vec(heap, interner, n),
        None => Vec::new(),
    };
    if let Some(RObject::List(items)) = heap.object(obj) {
        let mut items = items.clone();
        if let Some(pos) = names.iter().position(|n| n == slot_name)
            && pos < items.len()
        {
            items[pos] = value;
            let chain = heap
                .get(obj)
                .map(|slot| slot.attrib)
                .unwrap_or(ValueId::NIL);
            let result = heap.alloc(RObject::List(items));
            if let Some(slot) = heap.get_mut(result) {
                slot.attrib = chain;
            }
            return Ok(result);
        }
    }
    Err(EvalError::TypeError("slot does not exist").into())
}

/// slotNames(x) — definition-order slot names: the character form reads
/// the registry, the object form identical through its class.
pub fn slotnames_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let class_name = if let Some(name) = string_operand(heap, interner, operands[0]) {
        name
    } else {
        match get_attrib(heap, interner, operands[0], "class") {
            Some(c) => string_vec(heap, interner, c)
                .into_iter()
                .next()
                .unwrap_or_default(),
            None => String::new(),
        }
    };
    let slots = s4_all_slots(heap, &class_name);
    let out: Vec<r_core::intern::InternedStr> = slots
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn validobject_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's validObject exactly: the class validity closure
    // invokes with the object — TRUE answers valid, a character
    // vector errors carrying its messages.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let class_name = match get_attrib(heap, interner, operands[0], "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    let validity = heap
        .eval
        .s4_classes
        .get(&class_name)
        .and_then(|(_, _, v)| *v);
    match validity {
        Some(fun) => {
            let verdict = apply_closure_value(heap, interner, fun, &[operands[0]], caller_env)?;
            match heap.object(verdict) {
                Some(RObject::Logical(vals)) if vals.first().copied() == Some(1) => {
                    Ok(heap.alloc(RObject::Logical(vec![1])))
                }
                Some(RObject::String(vals)) => {
                    let messages: Vec<String> = vals
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect();
                    Err(EvalError::Condition(messages.join("\n")).into())
                }
                _ => Err(EvalError::Condition("invalid object".to_string()).into()),
            }
        }
        // No validity method: the object is valid exactly as GNU.
        None => Ok(heap.alloc(RObject::Logical(vec![1]))),
    }
}

pub(super) fn at_op_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The slot operator — exactly slot(obj, name) in operator form,
    // the slot name unevaluated precisely as `$`.
    let parts = raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("@ arity").into());
    }
    let object = eval(heap, interner, parts[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let name = match heap.object(parts[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        _ => {
            let evaluated = eval(heap, interner, parts[1], caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            string_operand(heap, interner, v).unwrap_or_default()
        }
    };
    // GNU's dispatch lattice exactly — the operator being an S4
    // generic, unclassed input answering the method-dispatch error
    // exactly as the generic arrangement arranges, classed input
    // riding the slot extraction exactly as slot() arranges.
    let object_class = match get_attrib(heap, interner, object, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    let is_s4_object = heap.get(object).is_some_and(|s| s.flags.s4)
        || (!object_class.is_empty() && heap.eval.s4_classes.contains_key(&object_class));
    if !is_s4_object {
        let class_word = match heap.object(object) {
            Some(RObject::Real(_)) => "numeric",
            Some(RObject::Integer(_)) => "numeric",
            Some(RObject::Logical(_)) => "logical",
            Some(RObject::String(_)) => "character",
            Some(RObject::List(_)) => "list",
            Some(RObject::Nil) => "NULL",
            Some(RObject::Closure { .. }) => "closure",
            Some(RObject::Environment { .. }) => "environment",
            _ => "NULL",
        };
        let effective = if object_class.is_empty() {
            class_word
        } else {
            object_class.as_str()
        };
        return Err(EvalError::TypeError(Box::leak(
            format!(
                "no applicable method for `@` applied to an object of class \"{}\"",
                effective
            )
            .into_boxed_str(),
        ))
        .into());
    }
    s4_slot_get(heap, interner, object, &name)
}

pub(super) fn at_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // `@<-`(obj, name, value) — slot replacement constructing the
    // updated object exactly as GNU's operator desugar; the slot
    // name arrives unevaluated in operator use and evaluated in
    // the explicit-function form.
    let parts = raw_args(heap, args);
    if parts.len() != 3 {
        return Err(EvalError::UnsupportedForm("@<- arity").into());
    }
    let object = eval(heap, interner, parts[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let name = match heap.object(parts[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        _ => {
            let evaluated = eval(heap, interner, parts[1], caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            string_operand(heap, interner, v).unwrap_or_default()
        }
    };
    let value = eval(heap, interner, parts[2], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    s4_slot_set(heap, interner, object, &name, value)
}

/// methods::R_getGeneric searches past ordinary functions and generics
/// from other packages, also consulting base for disconnected environments.
pub(super) fn get_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &[ValueId],
) -> EvalResult {
    let name = match heap.object(args[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(values)) if values.len() == 1 => {
            let text = interner.string_text(values[0]).to_owned();
            interner.intern_symbol(&text)
        }
        _ => return Err(EvalError::TypeError("invalid generic function name").into()),
    };
    let package = match heap.object(args[3]) {
        Some(RObject::String(values)) if values.len() == 1 => {
            interner.string_text(values[0]).to_owned()
        }
        _ => return Err(EvalError::TypeError("invalid package name").into()),
    };
    let mut env = args[2];
    let mut base = heap.packages.base_env_id;
    loop {
        if Some(env) == base {
            base = None;
        }
        if let Some(binding) = r_core::env::lookup_in_frame(heap, env, name) {
            let value = read_binding(heap, interner, binding, env)?;
            if matches!(heap.object(value), Some(RObject::Closure { .. }))
                && get_attrib(heap, interner, value, "generic").is_some()
                && (package.is_empty()
                    || get_attrib(heap, interner, value, "package")
                        .and_then(|slot| string_operand(heap, interner, slot))
                        .as_deref()
                        == Some(&package))
            {
                return Ok(value);
            }
        }
        match heap.object(env) {
            Some(RObject::Environment { enclos, .. })
                if *enclos != ValueId::EMPTY_ENV && *enclos != ValueId::NIL =>
            {
                env = *enclos
            }
            _ => {
                if let Some(last) = base.take() {
                    env = last;
                } else {
                    break;
                }
            }
        }
    }
    if logical_scalar(heap, args[1]) {
        let name = interner.symbol_name(name);
        let location = if Some(args[2]) == heap.packages.global_env_id {
            ""
        } else {
            " in the supplied environment"
        };
        return Err(EvalError::Condition(format!(
            "no generic function definition found for '{name}'{location}"
        ))
        .into());
    }
    Ok(ValueId::NIL)
}

fn baked_class(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
) -> Result<Option<ValueId>, RSignal> {
    let Some(ns) = heap.packages.package_registry.get("methods").copied() else {
        return Ok(None);
    };
    let sym = interner.intern_symbol(&format!(".__C__{name}"));
    r_core::env::lookup_in_frame(heap, ns, sym)
        .map(|b| read_binding(heap, interner, b, ns))
        .transpose()
}

pub(super) fn get_cached_class(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    class: ValueId,
    table: ValueId,
) -> EvalResult {
    if matches!(heap.object(class), Some(RObject::S4Object)) {
        return Ok(class);
    }
    let Some(RObject::String(names)) = heap.object(class) else {
        return Err(EvalError::TypeError(
            "class should be either a character-string name or a class definition",
        )
        .into());
    };
    let Some(name) = names.first() else {
        return Ok(ValueId::NIL);
    };
    let text = interner.string_text(*name).to_owned();
    let sym = interner.intern_symbol(&text);
    let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) else {
        return Ok(ValueId::NIL);
    };
    let definition = read_binding(heap, interner, binding, table)?;
    let pkg = |heap: &Heap, names: &SymbolInterner, obj| {
        get_attrib(heap, names, obj, "package").and_then(|v| string_operand(heap, names, v))
    };
    if let (Some(wanted), Some(found)) =
        (pkg(heap, interner, class), pkg(heap, interner, definition))
        && wanted != found
    {
        return Ok(ValueId::NIL);
    }
    Ok(definition)
}

/// Select from the method tables owned by the invoking generic. Its
/// arguments are already promises and must be forwarded without re-evaluation.
pub(super) fn standard_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let name = string_operand(heap, interner, operands[0]).unwrap_or_default();
    let activation = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|c| {
            c.frame == caller_env
                && get_attrib(heap, interner, c.closure, "generic")
                    .and_then(|v| string_operand(heap, interner, v))
                    .as_deref()
                    == Some(&name)
        })
        .map(|c| (c.closure, c.call, c.supplied, c.callenv));
    let Some((generic, call, supplied, callenv)) = activation else {
        return Err(EvalError::Condition(format!("call to standardGeneric(\"{name}\") apparently not from the body of that generic function")).into());
    };
    let Some(RObject::Closure { env, .. }) = heap.object(generic) else {
        unreachable!()
    };
    let env = *env;
    let field = |heap: &Heap, interner: &mut SymbolInterner, name| {
        r_core::env::lookup_in_frame(heap, env, interner.intern_symbol(name)).map(|b| b.value)
    };
    let mut sig = get_attrib(heap, interner, generic, "signature")
        .map(|v| string_vec(heap, interner, v))
        .unwrap_or_default();
    if let Some(len) = field(heap, interner, ".SigLength") {
        sig.truncate(first_real(heap, len)? as usize);
    }
    let mut classes = Vec::with_capacity(sig.len());
    for arg in sig {
        let sym = interner.intern_symbol(&arg);
        let binding = r_core::env::lookup_in_frame(heap, caller_env, sym);
        let class = match binding {
            Some(b)
                if b.value != ValueId::MISSING
                    && !heap.eval.missing_formals.contains(&(caller_env, sym)) =>
            {
                let object = read_binding(heap, interner, b, caller_env)?;
                let class = attributes::data_class(heap, interner, object);
                string_operand(heap, interner, class).unwrap_or_else(|| "NULL".into())
            }
            _ => "missing".into(),
        };
        classes.push(class);
    }
    let key = interner.intern_symbol(&classes.join("#"));
    let mut selected = None;
    for table_name in [".AllMTable", ".MTable"] {
        if let Some(table) = field(heap, interner, table_name)
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, key)
        {
            selected = Some(read_binding(heap, interner, binding, table)?);
            break;
        }
    }
    let method = selected
        .or_else(|| get_attrib(heap, interner, generic, "default"))
        .unwrap_or(ValueId::NIL);
    match heap.object(method).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            r_core::eval::apply_closure_method_dispatch(
                heap, interner, formals, body, env, supplied, caller_env, method, call, callenv,
            )
        }
        Some(RObject::Primitive(id)) => call_primitive(heap, interner, id, supplied, caller_env),
        _ => Err(EvalError::Condition(format!(
            "unable to find an inherited method for function '{name}' for signature '{}'",
            classes.join(", ")
        ))
        .into()),
    }
}

pub(super) fn set_primitive_methods(
    heap: &mut Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let code = string_operand(heap, interner, values[2]).ok_or(EvalError::TypeError(
        "argument 'code' must be a character string",
    ))?;
    if values[1] == ValueId::NIL {
        let old = !heap.eval.primitive_methods_disabled;
        match code.as_bytes().first().map(u8::to_ascii_lowercase) {
            Some(b'c') => heap.eval.primitive_methods_disabled = true,
            Some(b's') => heap.eval.primitive_methods_disabled = false,
            _ => {}
        }
        return Ok(heap.alloc(RObject::Logical(vec![i32::from(old)])));
    }
    let id = match heap.object(values[1]) {
        Some(RObject::Primitive(id)) => *id,
        _ => get_attrib(heap, interner, values[1], "internal")
            .and_then(|v| string_operand(heap, interner, v))
            .and_then(|n| primitive_id_for_name(&n))
            .ok_or(EvalError::TypeError("invalid primitive method target"))?,
    };
    match code.as_str() {
        "clear" => { heap.eval.primitive_methods.remove(&id); }
        "set" | "reset" | "suppress" => {
            if values[3] != ValueId::NIL && !matches!(heap.object(values[3]), Some(RObject::Closure { .. })) {
                return Err(EvalError::TypeError("the formal definition of a primitive generic must be a function object").into());
            }
            let entry = heap.eval.primitive_methods.entry(id).or_default();
            entry.suppressed = code == "suppress";
            if !entry.suppressed && values[3] != ValueId::NIL { entry.generic.get_or_insert(values[3]); }
            if code == "set" && values[4] != ValueId::NIL { entry.table = Some(values[4]); }
        }
        _ => return Err(EvalError::Condition(format!("invalid primitive methods code (\"{code}\"): should be \"clear\", \"reset\", \"set\", or \"suppress\"")).into()),
    }
    Ok(values[0])
}
