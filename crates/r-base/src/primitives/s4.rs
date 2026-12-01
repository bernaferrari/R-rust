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
    let hit = classes
        .iter()
        .any(|c| c == &target || s4_inherits(heap, c, &target));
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
    interner: &SymbolInterner,
    obj: ValueId,
    slot_name: &str,
    value: ValueId,
) -> EvalResult {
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
    let is_s4_object = !object_class.is_empty() && heap.eval.s4_classes.contains_key(&object_class);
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
