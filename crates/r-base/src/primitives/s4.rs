use super::*;

/// GNU's setS4Object validates complete even if the flag already matches.
/// Only the first atomic element participates in its integer coercion.
fn complete_mode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<i32, RSignal> {
    let invalid = EvalError::TypeError("invalid 'complete' argument");
    let mode = match heap.object(value) {
        Some(RObject::Integer(_) | RObject::Logical(_)) => coercion::first_as_integer(heap, value),
        object => {
            let scalar = match object {
                Some(RObject::Real(v)) if !v.is_empty() => RObject::Real(vec![v[0]]),
                Some(RObject::String(v)) if !v.is_empty() => RObject::String(vec![v[0]]),
                Some(RObject::Complex(v)) if !v.is_empty() => RObject::Complex(vec![v[0]]),
                Some(RObject::Raw(v)) if !v.is_empty() => RObject::Raw(vec![v[0]]),
                _ => return Err(invalid.into()),
            };
            let roots = heap.eval.eval_roots.frame();
            let first = roots.protect(heap.alloc(scalar));
            let integer = coercion::coerce_integer(heap, interner, first, caller_env)?;
            coercion::first_as_integer(heap, integer)
        }
    };
    if mode == r_core::object::NA_INTEGER {
        return Err(invalid.into());
    }
    Ok(mode)
}

pub(super) fn has_s4_marker(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match value {
        ValueId::NIL => heap.eval.null_is_s4,
        ValueId::EMPTY_ENV => heap.eval.empty_env_is_s4,
        _ => match heap.object(value) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_is_s4(*name),
            _ => heap.get(value).is_some_and(|s| s.flags.s4),
        },
    }
}

pub(super) fn set_s4_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let v = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let object = v[0];
    let flag = gnu_boolean_scalar(heap, interner, v[1])?;
    let complete = complete_mode(heap, interner, v[2], caller_env)?;
    if has_s4_marker(heap, interner, object) == flag {
        return Ok(object);
    }
    if object == ValueId::NIL {
        // GNU clears the marker before finding no S3 data in NULL.
        heap.eval.null_is_s4 = flag;
        if !flag && complete == 1 {
            return Err(EvalError::TypeError(
                "object of class \"NULL\" does not correspond to a valid S3 object",
            )
            .into());
        }
        return Ok(object);
    }
    if object == ValueId::EMPTY_ENV {
        heap.eval.empty_env_is_s4 = flag;
        return Ok(object);
    }
    if let Some(RObject::Symbol { name, .. }) = heap.object(object) {
        interner.set_symbol_s4(*name, flag);
        return Ok(object);
    }
    let recover_data = !flag && complete != 0;
    if recover_data && matches!(heap.object(object), Some(RObject::S4Object)) {
        if let Some(data) = get_attrib(heap, interner, object, ".Data")
            .or_else(|| get_attrib(heap, interner, object, ".xData"))
            && data != ValueId::NIL
            && !has_s4_marker(heap, interner, data)
        {
            return Ok(data);
        }
        if complete != 1 {
            return Ok(object);
        }
        let name = get_attrib(heap, interner, object, "class")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(labels)) => labels.first().copied(),
                _ => None,
            })
            .map_or("S4", |id| interner.string_text(id));
        let parts = r_core::diagnostic::bounded_parts(
            [
                "object of class \"",
                name,
                "\" does not correspond to a valid S3 object",
            ],
            8191,
        );
        return Err(EvalError::Condition(r_core::diagnostic::checked_message(heap, parts)?).into());
    }

    // Reference types retain their identity when duplicated. For all
    // other objects make one independent shallow copy of the payload.
    let slot = heap
        .get(object)
        .ok_or(EvalError::TypeError("invalid object"))?;
    let reference = matches!(
        &slot.body,
        RObject::Environment { .. }
            | RObject::Primitive(_)
            | RObject::External(_)
            | RObject::WeakRef { .. }
    );
    let attrib = slot.attrib;
    let result = if reference {
        object
    } else {
        heap.check_allocation(r_core::heap::payload_estimate(&slot.body), 1)?;
        let body = slot.body.clone();
        roots.protect(heap.alloc(body))
    };
    let attrib = if recover_data && attrib != ValueId::NIL {
        // Edit the attribute chain independently, so restoring .S3Class
        // never clones a second vector or a reference object's contents.
        let class = get_attrib(heap, interner, object, ".S3Class");
        if class.is_some() || get_attrib(heap, interner, object, "class").is_some() {
            let shell = roots.protect(heap.alloc(RObject::S4Object));
            heap.get_mut(shell).unwrap().attrib = attrib;
            let restored = roots.protect(copy_with_attrib(
                heap,
                interner,
                shell,
                "class",
                class.unwrap_or(ValueId::NIL),
            )?);
            let restored = if class.is_some() {
                copy_with_attrib(heap, interner, restored, ".S3Class", ValueId::NIL)?
            } else {
                restored
            };
            heap.get(restored).unwrap().attrib
        } else {
            attrib
        }
    } else {
        attrib
    };
    let result_slot = heap
        .get_mut(result)
        .ok_or(EvalError::TypeError("invalid object"))?;
    result_slot.attrib = attrib;
    result_slot.flags.s4 = flag;
    Ok(result)
}

/// setClass(Class, ...) — delegate to GNU's methods:::.rportSetClass
/// (handling ClassUnionRepresentation, sealed classes, multiple superclasses,
/// completeClassDefinition, assignClassDef, setIs, and classGeneratorFunction)
/// while keeping heap.eval.s4_classes synchronized for fast Rust paths.
pub fn setclass_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut class_name = String::new();
    let mut where_env = caller_env;
    let mut explicit_where = false;
    let mut forwarded: Vec<(Option<String>, ValueId)> = Vec::new();
    let roots = heap.eval.eval_roots.frame();
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let s = interner.symbol_name(*name).to_string();
                if s.is_empty() { None } else { Some(s) }
            }
            _ => None,
        };
        if tag_name.is_none() {
            positional += 1;
        }
        if car == ValueId::MISSING {
            forwarded.push((tag_name, ValueId::MISSING));
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            roots.protect(v);
            match tag_name.as_deref() {
                Some("where") => {
                    where_env = v;
                    explicit_where = true;
                }
                Some("Class") => {
                    class_name = string_operand(heap, interner, v).unwrap_or_default();
                }
                None if positional == 1 => {
                    class_name = string_operand(heap, interner, v).unwrap_or_default();
                }
                _ => {}
            }
            forwarded.push((tag_name, v));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if !explicit_where {
        where_env = packages::top_environment(heap, interner, where_env, ValueId::NIL, caller_env)?;
        roots.protect(where_env);
        forwarded.push((Some("where".to_string()), where_env));
    }
    let mut call_args = ValueId::NIL;
    for (name, value) in forwarded.into_iter().rev() {
        let tag = match name {
            Some(ref s) => {
                let sym = interner.intern_symbol(s);
                evaluation::name_sym_obj(heap, interner, sym)
            }
            None => ValueId::NIL,
        };
        let car = if value == ValueId::MISSING {
            ValueId::MISSING
        } else {
            heap.alloc(RObject::Promise {
                expr: value,
                env: caller_env,
                value,
            })
        };
        call_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: call_args,
            tag,
        });
    }
    roots.protect(call_args);
    let ns = heap.packages.package_registry["methods"];
    let helper = interner.intern_symbol(".rportSetClass");
    let binding = r_core::env::lookup_in_frame(heap, ns, helper)
        .ok_or(EvalError::TypeError("missing methods .rportSetClass"))?;
    let call = heap.alloc(RObject::Language {
        car: binding.value,
        cdr: call_args,
        tag: ValueId::NIL,
    });
    let generator = eval(heap, interner, call, caller_env)?;
    roots.protect(generator);
    // Sync heap.eval.s4_classes from the assigned classRepresentation.
    if !class_name.is_empty() {
        let def_sym = interner.intern_symbol(&format!(".__C__{class_name}"));
        let def_opt = if matches!(heap.object(where_env), Some(RObject::Environment { .. })) {
            r_core::env::lookup_in_frame(heap, where_env, def_sym).map(|b| b.value)
        } else {
            None
        };
        if let Some(def) = def_opt {
            let mut slots: Vec<(String, String)> = Vec::new();
            let mut contains_first: Option<String> = None;
            if let Some(slots_val) = get_attrib(heap, interner, def, "slots")
                && let Some(RObject::List(items)) = heap.object(slots_val).cloned()
            {
                let names: Vec<String> = match get_attrib(heap, interner, slots_val, "names") {
                    Some(n) => string_vec(heap, interner, n),
                    None => Vec::new(),
                };
                for (index, item) in items.iter().enumerate() {
                    let sname = names.get(index).cloned().unwrap_or_default();
                    let stype = string_operand(heap, interner, *item).unwrap_or_default();
                    if sname == ".Data" {
                        if contains_first.is_none() && !stype.is_empty() {
                            contains_first = Some(stype);
                        }
                    } else if !sname.is_empty() {
                        slots.push((sname, stype));
                    }
                }
            }
            if contains_first.is_none()
                && let Some(contains_val) = get_attrib(heap, interner, def, "contains")
                && let Some(n) = get_attrib(heap, interner, contains_val, "names")
            {
                let super_names = string_vec(heap, interner, n);
                if let Some(first) = super_names.into_iter().find(|s| !s.is_empty()) {
                    contains_first = Some(first);
                }
            }
            let validity = get_attrib(heap, interner, def, "validity").filter(|v| {
                *v != ValueId::NIL
                    && !matches!(heap.object(*v), Some(RObject::Nil))
                    && !matches!(
                        heap.object(*v),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "\u{1}NULL\u{1}"
                    )
            });
            let is_virtual = get_attrib(heap, interner, def, "virtual")
                .and_then(|v| first_as_logical(heap, v))
                .is_some_and(|b| b != 0);
            if is_virtual {
                heap.eval.s4_classes.remove(&class_name);
            } else {
                heap.eval
                    .s4_classes
                    .insert(class_name, (slots, contains_first, validity));
            }
        }
    }
    heap.eval.visible = false;
    Ok(generator)
}

pub use r_core::attrib::s4_all_slots;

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

/// new(Class, ...) — delegate to GNU's methods:::.rportNew, which resolves
/// ClassDef in the caller's topenv, allocates the prototype via C_new_object,
/// and dispatches initialize(value, ...).
pub fn new_s4_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let where_env =
        packages::top_environment(heap, interner, caller_env, ValueId::NIL, caller_env)?;
    roots.protect(where_env);
    let mut forwarded: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let s = interner.symbol_name(*name).to_string();
                if s.is_empty() { None } else { Some(s) }
            }
            _ => None,
        };
        if car == ValueId::MISSING {
            forwarded.push((tag_name, ValueId::MISSING));
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            roots.protect(v);
            forwarded.push((tag_name, v));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    forwarded.push((Some(".where".to_string()), where_env));
    let mut call_args = ValueId::NIL;
    for (name, value) in forwarded.into_iter().rev() {
        let tag = match name {
            Some(ref s) => {
                let sym = interner.intern_symbol(s);
                evaluation::name_sym_obj(heap, interner, sym)
            }
            None => ValueId::NIL,
        };
        let car = if value == ValueId::MISSING {
            ValueId::MISSING
        } else {
            heap.alloc(RObject::Promise {
                expr: value,
                env: caller_env,
                value,
            })
        };
        call_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: call_args,
            tag,
        });
    }
    roots.protect(call_args);
    let ns = heap.packages.package_registry["methods"];
    let helper = interner.intern_symbol(".rportNew");
    let binding = r_core::env::lookup_in_frame(heap, ns, helper)
        .ok_or(EvalError::TypeError("missing methods .rportNew"))?;
    let call = heap.alloc(RObject::Language {
        car: binding.value,
        cdr: call_args,
        tag: ValueId::NIL,
    });
    eval(heap, interner, call, caller_env)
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
/// attribute-backed slot storage, matching formals `(object, name)` by name
/// before positional fill (e.g. `lapply(sigSlots, slot, object = object)`).
pub fn slot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut object_val: Option<ValueId> = None;
    let mut name_val: Option<ValueId> = None;
    let mut positional: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let val = eval(heap, interner, car, caller_env)?;
        let val = force_if_promise(heap, interner, val)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let tag_name = interner.symbol_name(*name);
                if "object".starts_with(tag_name) && !tag_name.is_empty() && object_val.is_none() {
                    object_val = Some(val);
                } else if "name".starts_with(tag_name) && !tag_name.is_empty() && name_val.is_none()
                {
                    name_val = Some(val);
                } else {
                    positional.push(val);
                }
            }
            _ => positional.push(val),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut pos_iter = positional.into_iter();
    let object = object_val
        .or_else(|| pos_iter.next())
        .ok_or(EvalError::MissingArgument("object".to_string()))?;
    let name_arg = name_val
        .or_else(|| pos_iter.next())
        .ok_or(EvalError::MissingArgument("name".to_string()))?;
    // GNU's name lattice exactly — missing or empty names answering the
    // invalid-type error exactly as the slot arrangement arranges.
    let name_len = match heap.object(name_arg) {
        Some(RObject::String(vals)) => vals.len(),
        _ => 0,
    };
    let raw_name = string_operand(heap, interner, name_arg).unwrap_or_default();
    if name_len != 1 || raw_name == "\0NA" || raw_name.is_empty() {
        return Err(EvalError::TypeError("invalid type or length for slot name").into());
    }
    let slot_name = raw_name;
    s4_slot_get(heap, interner, object, &slot_name)
}

/// The registered S4 class named by the object's explicit class attribute.
fn registered_s4_class(heap: &Heap, interner: &SymbolInterner, obj: ValueId) -> Option<String> {
    let class_id = get_attrib(heap, interner, obj, "class")?;
    let class_name = match heap.object(class_id) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            interner.string_text(vals[0]).to_string()
        }
        _ => return None,
    };
    heap.eval
        .s4_classes
        .contains_key(&class_name)
        .then_some(class_name)
}

/// Slot order for rport's positional S4 representation. Objects constructed
/// for classes that do not contain list store slot values in list positions
/// ordered exactly as `s4_all_slots`; their names attribute is representation
/// metadata, not automatically a user-visible slot value. Classes containing
/// list instead spread the data payload across those positions, so their
/// elements are not a positional slot layout.
fn positional_slot_names(heap: &Heap, obj: ValueId, class_name: &str) -> Option<Vec<String>> {
    if s4_inherits(heap, class_name, "list") {
        return None;
    }
    let slots: Vec<String> = s4_all_slots(heap, class_name)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    match heap.object(obj) {
        Some(RObject::List(items)) if items.len() == slots.len() => Some(slots),
        _ => None,
    }
}

fn names_attribute_strings(heap: &Heap, interner: &SymbolInterner, obj: ValueId) -> Vec<String> {
    match get_attrib(heap, interner, obj, "names") {
        Some(names) => string_vec(heap, interner, names),
        None => Vec::new(),
    }
}

/// S4 slot extraction: the object's slot list is a named list — position
/// lookup exactly as the class definition orders it.
pub fn s4_slot_get(
    heap: &mut Heap,
    interner: &SymbolInterner,
    obj: ValueId,
    slot_name: &str,
) -> EvalResult {
    let registered_class = registered_s4_class(heap, interner, obj);
    let positional_slots = registered_class
        .as_deref()
        .and_then(|class_name| positional_slot_names(heap, obj, class_name));
    let names_attribute = names_attribute_strings(heap, interner, obj);
    // The positional representation historically labels its elements with
    // the slot order in the names attribute. GNU stores slots as attributes,
    // but that names vector is metadata here: unless it has been replaced by
    // a genuine names attribute, it must not answer slot(object, "names").
    let internal_names_metadata = positional_slots
        .as_ref()
        .is_some_and(|slots| slots.as_slice() == names_attribute.as_slice());
    if (heap.get(obj).is_some_and(|s| s.flags.s4)
        || get_attrib(heap, interner, obj, "class").is_some())
        && let Some(value) = get_attrib(heap, interner, obj, slot_name)
        && !(slot_name == "names" && internal_names_metadata)
        && !(slot_name == "class" && !heap.get(obj).is_some_and(|s| s.flags.s4))
    {
        let resolved = if matches!(heap.object(value), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "\u{1}NULL\u{1}")
        {
            ValueId::NIL
        } else if slot_name == "prototype"
            && value != ValueId::NIL
            && !matches!(
                heap.object(value),
                Some(RObject::Environment { .. }) | Some(RObject::External(_))
            )
        {
            // Shallow-copy non-environment prototypes on read so subclass
            // prototype construction (which installs slots via R_set_slot)
            // never mutates a superclass prototype in place.
            if let Some(slot) = heap.get(value) {
                let (body, attrib, s4) = (slot.body.clone(), slot.attrib, slot.flags.s4);
                let copy = heap.alloc(body);
                if let Some(copy_slot) = heap.get_mut(copy) {
                    copy_slot.attrib = attrib;
                    copy_slot.flags.s4 = s4;
                }
                copy
            } else {
                value
            }
        } else {
            value
        };
        return Ok(resolved);
    }
    // GNU's .Data pseudo-slot exactly: a class containing a data part reads
    // its payload with structural vector attributes preserved and S4 class/slot
    // attributes stripped.
    if slot_name == ".Data" {
        if get_attrib(heap, interner, obj, "class").is_none()
            && !heap.get(obj).is_some_and(|slot| slot.flags.s4)
        {
            return Ok(obj);
        }
        let class_name = get_attrib(heap, interner, obj, "class")
            .and_then(|c| string_operand(heap, interner, c))
            .unwrap_or_default();
        let names_is_slot = class_name == "signature"
            || s4_all_slots(heap, &class_name)
                .iter()
                .any(|(n, _)| n == "names");
        if let Some(body) = heap.object(obj).cloned()
            && !matches!(body, RObject::S4Object)
        {
            let mut kept: Vec<(ValueId, ValueId)> = Vec::new();
            let mut cursor = heap.get(obj).map(|s| s.attrib).unwrap_or(ValueId::NIL);
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    let aname = interner.symbol_name(*name);
                    if matches!(aname, "dim" | "dimnames" | "tsp")
                        || (aname == "names" && !names_is_slot)
                    {
                        kept.push((tag, car));
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let result = heap.alloc(body);
            let mut attrib = ValueId::NIL;
            for (tag, car) in kept.into_iter().rev() {
                attrib = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: attrib,
                    tag,
                });
            }
            if let Some(slot) = heap.get_mut(result) {
                slot.attrib = attrib;
            }
            return Ok(result);
        }
    }
    // Positional S4 objects resolve through the class definition rather
    // than their names metadata. This keeps a true slot named "names"
    // distinct from the representation labels and keeps ordinary slots
    // available even after a user replaces the names attribute exactly as
    // GNU's attribute-backed storage permits.
    if let Some(slot_order) = &positional_slots
        && let Some(position) = slot_order.iter().position(|name| name == slot_name)
        && let Some(RObject::List(items)) = heap.object(obj)
        && let Some(value) = items.get(position)
    {
        return Ok(*value);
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
        Some(RObject::S4Object) => {
            if heap.get(obj).is_some_and(|s| s.flags.s4) {
                "S4"
            } else {
                "object"
            }
        }
        _ => "NULL",
    };
    Err(EvalError::Condition(format!(
        "cannot get a slot (\"{}\") from an object of type \"{}\"",
        slot_name, type_name
    ))
    .into())
}

/// GNU's R_do_slot_assign (`installAttrib(obj, name, value)`): installs the
/// slot attribute onto `obj` in place (replacing `obj`'s attribute pairlist
/// head with a fresh chain so no other object sharing the old pairlist is
/// affected) and returns `obj`. GNU's `initialize` ANY method relies on this
/// when calling `` `slot<-`(.Object, slotName, check = FALSE, slotVal) ``
/// without reassigning `.Object` for slots 2..n.
pub(super) fn assign_slot_attribute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    slot_name: &str,
    value: ValueId,
) -> EvalResult {
    if obj == ValueId::NIL {
        return Err(EvalError::Condition("attempt to set slot on NULL object".into()).into());
    }
    let stored = if value == ValueId::NIL {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("\u{1}NULL\u{1}"),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        })
    } else {
        value
    };
    let mut entries: Vec<(ValueId, ValueId)> = Vec::new();
    let mut replaced = false;
    let mut cursor = heap.get(obj).map(|s| s.attrib).unwrap_or(ValueId::NIL);
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let is_target = matches!(
            heap.object(tag),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == slot_name
        );
        if is_target {
            entries.push((tag, stored));
            replaced = true;
        } else {
            entries.push((tag, car));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if !replaced {
        let sym = interner.intern_symbol(slot_name);
        let tag = evaluation::name_sym_obj(heap, interner, sym);
        entries.push((tag, stored));
    }
    let mut new_attrib = ValueId::NIL;
    for (tag, car) in entries.into_iter().rev() {
        new_attrib = heap.alloc(RObject::Pairlist {
            car,
            cdr: new_attrib,
            tag,
        });
    }
    if let Some(slot) = heap.get_mut(obj) {
        slot.attrib = new_attrib;
    }
    Ok(obj)
}

fn copy_slot_attribute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    slot_name: &str,
    value: ValueId,
) -> EvalResult {
    let stored = if value == ValueId::NIL {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("\u{1}NULL\u{1}"),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        })
    } else {
        value
    };
    Ok(copy_with_attrib(heap, interner, obj, slot_name, stored)?)
}

pub fn s4_slot_set(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    slot_name: &str,
    value: ValueId,
) -> EvalResult {
    let registered_class = registered_s4_class(heap, interner, obj);
    let positional_slots = registered_class
        .as_deref()
        .and_then(|class_name| positional_slot_names(heap, obj, class_name));
    let names_attribute = names_attribute_strings(heap, interner, obj);
    let internal_names_metadata = positional_slots
        .as_ref()
        .is_some_and(|slots| slots.as_slice() == names_attribute.as_slice());
    if heap.get(obj).is_some_and(|s| s.flags.s4) {
        if slot_name == ".Data" {
            let body = heap
                .object(value)
                .cloned()
                .ok_or(EvalError::TypeError("invalid data part"))?;
            // Preserve S4 slots/class from `obj`, while updating structural
            // data-part attributes (`names`, `dim`, `dimnames`, `tsp`) from
            // `value` matching GNU's set_data_part().
            let mut val_struct: Vec<(String, ValueId, ValueId)> = Vec::new();
            let mut vcursor = heap.get(value).map(|s| s.attrib).unwrap_or(ValueId::NIL);
            while let Some((car, cdr, tag)) = pairlist_parts(heap, vcursor) {
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    let aname = interner.symbol_name(*name).to_string();
                    if matches!(
                        aname.as_str(),
                        "dim" | "dimnames" | "names" | "tsp" | "srcref"
                    ) {
                        val_struct.push((aname, tag, car));
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                vcursor = cdr;
            }
            let mut entries: Vec<(ValueId, ValueId)> = Vec::new();
            let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut ocursor = heap.get(obj).map(|s| s.attrib).unwrap_or(ValueId::NIL);
            while let Some((car, cdr, tag)) = pairlist_parts(heap, ocursor) {
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    let aname = interner.symbol_name(*name).to_string();
                    if let Some((_, vtag, vcar)) = val_struct.iter().find(|(n, _, _)| n == &aname) {
                        entries.push((*vtag, *vcar));
                        used.insert(aname);
                    } else if matches!(aname.as_str(), "dim" | "dimnames" | "tsp") {
                        // Drop stale structural dims from the old data part.
                    } else {
                        entries.push((tag, car));
                    }
                } else {
                    entries.push((tag, car));
                }
                if cdr == ValueId::NIL {
                    break;
                }
                ocursor = cdr;
            }
            for (aname, vtag, vcar) in val_struct {
                if !used.contains(&aname) {
                    entries.push((vtag, vcar));
                }
            }
            let mut new_attrib = ValueId::NIL;
            for (tag, car) in entries.into_iter().rev() {
                new_attrib = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: new_attrib,
                    tag,
                });
            }
            let result = heap.alloc(body);
            let slot = heap.get_mut(result).unwrap();
            slot.attrib = new_attrib;
            slot.flags.s4 = true;
            return Ok(result);
        }
        if get_attrib(heap, interner, obj, slot_name).is_some()
            && !(slot_name == "names" && internal_names_metadata)
        {
            return copy_slot_attribute(heap, interner, obj, slot_name, value);
        }
    }
    if slot_name == "names"
        && positional_slots
            .as_ref()
            .is_some_and(|slot_order| slot_order.iter().any(|n| n == "names"))
    {
        return copy_slot_attribute(heap, interner, obj, slot_name, value);
    }
    if let Some(slot_order) = &positional_slots
        && let Some(pos) = slot_order.iter().position(|n| n == slot_name)
        && let Some(RObject::List(items)) = heap.object(obj)
    {
        let mut items = items.clone();
        if pos < items.len() {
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
    let names: Vec<String> = names_attribute;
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

/// slotNames(x) — delegate to GNU's methods:::.rportSlotNames so baked
/// classes, classRepresentation objects, character names, and instances all
/// match GNU R.
pub fn slotnames_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let ns = heap.packages.package_registry["methods"];
    let helper = interner.intern_symbol(".rportSlotNames");
    let binding = r_core::env::lookup_in_frame(heap, ns, helper)
        .ok_or(EvalError::TypeError("missing methods .rportSlotNames"))?;
    let prom = heap.alloc(RObject::Promise {
        expr: operands[0],
        env: caller_env,
        value: operands[0],
    });
    let cdr = heap.alloc(RObject::Pairlist {
        car: prom,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car: binding.value,
        cdr,
        tag: ValueId::NIL,
    });
    eval(heap, interner, call, caller_env)
}

pub(super) fn validobject_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut forwarded: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let s = interner.symbol_name(*name).to_string();
                if s.is_empty() { None } else { Some(s) }
            }
            _ => None,
        };
        if car == ValueId::MISSING {
            forwarded.push((tag_name, ValueId::MISSING));
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            roots.protect(v);
            forwarded.push((tag_name, v));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut call_args = ValueId::NIL;
    for (name, value) in forwarded.into_iter().rev() {
        let tag = match name {
            Some(ref s) => {
                let sym = interner.intern_symbol(s);
                evaluation::name_sym_obj(heap, interner, sym)
            }
            None => ValueId::NIL,
        };
        let car = if value == ValueId::MISSING {
            ValueId::MISSING
        } else {
            heap.alloc(RObject::Promise {
                expr: value,
                env: caller_env,
                value,
            })
        };
        call_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: call_args,
            tag,
        });
    }
    roots.protect(call_args);
    let ns = heap.packages.package_registry["methods"];
    let helper = interner.intern_symbol(".rportValidObject");
    let binding = r_core::env::lookup_in_frame(heap, ns, helper)
        .ok_or(EvalError::TypeError("missing methods .rportValidObject"))?;
    let call = heap.alloc(RObject::Language {
        car: binding.value,
        cdr: call_args,
        tag: ValueId::NIL,
    });
    eval(heap, interner, call, caller_env)
}

/// Resolve an `@.<class>` S3 method through the user-visible chain and
/// base's registered-methods table, exactly as the internal generic's
/// R_LookupMethod lattice arranges.
fn at_s3_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: r_core::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    if let Some(method) = lookup_method_function_in_chain(heap, interner, caller_env, sym)? {
        return Ok(Some(method));
    }
    let table = heap
        .packages
        .base_env_id
        .and_then(|base| {
            r_core::env::lookup_in_frame(heap, base, interner.intern_symbol(".__S3MethodsTable__."))
        })
        .map(|binding| binding.value);
    if let Some(table) = table
        && let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym)
    {
        let method = force_if_promise(heap, interner, binding.value)?;
        if matches!(heap.object(method), Some(RObject::Closure { .. })) {
            return Ok(Some(method));
        }
    }
    Ok(None)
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
    if !is_s4_object && get_attrib(heap, interner, object, "class").is_some() {
        let classes = class_vector(heap, interner, object);
        for class in classes {
            let sym = interner.intern_symbol(&format!("@.{class}"));
            if let Some(method) = at_s3_method(heap, interner, caller_env, sym)? {
                // fixSubset3Args converts the slot-name symbol to a one-element
                // character vector before DispatchOrEval. The first promise keeps
                // the original surface expression with the already-forced value:
                // substitute(x) in the method reads `x`, `abc`, the block, or the
                // active-binding symbol exactly as GNU, while forcing never
                // evaluates that expression a second time.
                let name_text = interner.intern_string(&name);
                let name_value = heap.alloc(RObject::String(vec![name_text]));
                let object_cell = heap.alloc(RObject::Promise {
                    expr: parts[0],
                    env: caller_env,
                    value: object,
                });
                let name_cell = heap.alloc(RObject::Promise {
                    expr: name_value,
                    env: caller_env,
                    value: name_value,
                });
                let tail = heap.alloc(RObject::Pairlist {
                    car: name_cell,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let method_args = heap.alloc(RObject::Pairlist {
                    car: object_cell,
                    cdr: tail,
                    tag: ValueId::NIL,
                });
                return s3_apply_args(heap, interner, method, method_args, caller_env);
            }
        }
    }
    if !is_s4_object && name != ".Data" {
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
    let roots = heap.eval.eval_roots.frame();
    let object = eval(heap, interner, parts[0], caller_env)?;
    let object = roots.protect(force_if_promise(heap, interner, object)?);
    let name = match heap.object(parts[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
        Some(RObject::String(names)) if names.len() == 1 => {
            interner.string_text(names[0]).to_owned()
        }
        Some(RObject::String(_)) => {
            return Err(EvalError::TypeError("invalid slot name length").into());
        }
        _ => {
            return Err(EvalError::Condition(format!(
                "invalid type '{}' for slot name",
                types::type_name(heap, parts[1])
            ))
            .into());
        }
    };
    let value = eval(heap, interner, parts[2], caller_env)?;
    let value = roots.protect(force_if_promise(heap, interner, value)?);

    // GNU attrib.c check_slot_assign uses the methods namespace closure,
    // including its inheritance and class-union rules. Validate before
    // copying slots, leaving both aliases and the original intact on error.
    let ns = heap
        .packages
        .package_registry
        .get("methods")
        .copied()
        .ok_or(EvalError::TypeError("methods namespace is missing"))?;
    let check = interner.intern_symbol("checkAtAssignment");
    let binding = r_core::env::lookup_in_frame(heap, ns, check)
        .ok_or(EvalError::TypeError("checkAtAssignment is missing"))?;
    let checker = roots.protect(read_binding(heap, interner, binding, ns)?);
    let class = roots.protect(attributes::data_class(heap, interner, object));
    let slot = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string(&name)])));
    let value_class = roots.protect(attributes::data_class(heap, interner, value));
    let call = roots.protect(evaluation::language_rebuild(
        heap,
        &[checker, class, slot, value_class],
    ));
    eval(heap, interner, call, caller_env)?;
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

/// Construct a fresh object from the registered class prototype.
pub(super) fn new_from_definition(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    definition: ValueId,
) -> EvalResult {
    let is_virtual = s4_slot_get(heap, interner, definition, "virtual")?;
    let class = s4_slot_get(heap, interner, definition, "className")?;
    if first_as_logical(heap, is_virtual) != Some(0) {
        let name = string_operand(heap, interner, class).unwrap_or_default();
        return Err(EvalError::Condition(format!(
            "trying to generate an object from a virtual class (\"{name}\")"
        ))
        .into());
    }
    let prototype = s4_slot_get(heap, interner, definition, "prototype")?;
    let Some(slot) = heap.get(prototype) else {
        return Ok(prototype);
    };
    if matches!(
        slot.body,
        RObject::Environment { .. } | RObject::External(_) | RObject::Symbol { .. }
    ) {
        return Ok(prototype);
    }
    if matches!(slot.body, RObject::S4Object)
        || get_attrib(heap, interner, class, "package").is_some()
    {
        let result = copy_with_attrib(heap, interner, prototype, "class", class)?;
        if let Some(slot) = heap.get_mut(result) {
            slot.flags.s4 = true;
        }
        return Ok(result);
    }
    let (body, attrib, flags) = (slot.body.clone(), slot.attrib, slot.flags);
    let result = heap.alloc(body);
    if let Some(slot) = heap.get_mut(result) {
        slot.attrib = attrib;
        slot.flags = flags;
    }
    Ok(result)
}

pub(super) fn call_get_class(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    class: ValueId,
) -> EvalResult {
    let ns = heap
        .packages
        .package_registry
        .get("methods")
        .copied()
        .ok_or(EvalError::TypeError("methods namespace is missing"))?;
    let name = interner.intern_symbol("getClass");
    let car = evaluation::name_sym_obj(heap, interner, name);
    let cdr = heap.alloc(RObject::Pairlist {
        car: class,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car,
        cdr,
        tag: ValueId::NIL,
    });
    eval(heap, interner, call, ns)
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
    if table == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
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

/// Primitive generics run with the original call and the already-forced first operand.
pub(super) fn dispatch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    object: ValueId,
    args: ValueId,
    caller: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    if heap.eval.methods_dispatch_disabled || heap.eval.primitive_methods_disabled {
        return Ok(None);
    }
    if !heap.eval.primitive_methods.contains_key(&id)
        && heap.get(object).is_some_and(|slot| slot.flags.s4)
        && let Some(&methods_ns) = heap.packages.package_registry.get("methods")
        && let Some(&prim_name) = primitive_names()
            .iter()
            .find(|n| primitive_id_for_name(n) == Some(id))
    {
        let meta_sym = interner.intern_symbol(&format!(".__T__{prim_name}:base"));
        if r_core::env::lookup_in_frame(heap, methods_ns, meta_sym).is_some()
            && let Some(gg_binding) =
                r_core::env::lookup_in_frame(heap, methods_ns, interner.intern_symbol("getGeneric"))
        {
            let gg_fun = force_if_promise(heap, interner, gg_binding.value)?;
            let name_val = heap.alloc(RObject::String(vec![interner.intern_string(prim_name)]));
            let name_prom = heap.alloc(RObject::Promise {
                expr: name_val,
                env: caller,
                value: name_val,
            });
            let cdr = heap.alloc(RObject::Pairlist {
                car: name_prom,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: gg_fun,
                cdr,
                tag: ValueId::NIL,
            });
            let roots = heap.eval.eval_roots.frame();
            roots.protect(call);
            if let Ok(gen_val) = eval(heap, interner, call, caller)
                && matches!(heap.object(gen_val), Some(RObject::Closure { .. }))
            {
                let table = match heap.object(gen_val) {
                    Some(RObject::Closure { env, .. }) => Some(*env),
                    _ => None,
                };
                let entry = heap.eval.primitive_methods.entry(id).or_default();
                entry.generic.get_or_insert(gen_val);
                if entry.table.is_none() {
                    entry.table = table;
                }
            }
        }
    }
    let Some(entry) = heap.eval.primitive_methods.get(&id) else {
        return Ok(None);
    };
    if entry.suppressed {
        return Ok(None);
    }
    let Some(generic) = entry.generic else {
        return Ok(None);
    };
    let class =
        get_attrib(heap, interner, object, "class").and_then(|v| string_operand(heap, interner, v));
    if !heap.get(object).is_some_and(|slot| slot.flags.s4)
        && !class.is_some_and(|class| heap.eval.s4_classes.contains_key(&class))
    {
        return Ok(None);
    }
    // GNU first performs the table quick check and invokes a matching
    // method directly. Doing so before entering the stored generic is also
    // what lets primitive aliases share their canonical method table: a
    // method registered through as.numeric is found when the as.double
    // standardGeneric falls through to .Primitive("as.double").
    if let Some(table) = entry.table {
        let method_table =
            r_core::env::lookup_in_frame(heap, table, interner.intern_symbol(".AllMTable"))
                .map(|binding| binding.value)
                .unwrap_or(table);
        let class_value = attributes::data_class(heap, interner, object);
        if let Some(class) = string_operand(heap, interner, class_value) {
            let key = interner.intern_symbol(&class);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, method_table, key) {
                let method = read_binding(heap, interner, binding, method_table)?;
                if class_vector(heap, interner, method)
                    .iter()
                    .any(|class| class == "internalDispatchMethod")
                {
                    return Ok(None);
                }
                match heap.object(method).cloned() {
                    Some(RObject::Closure { formals, body, env }) => {
                        let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
                        if let Some(value) = get_attrib(heap, interner, generic, "generic")
                            .or_else(|| get_attrib(heap, interner, method, "generic"))
                        {
                            bindings.push((interner.intern_symbol(".Generic"), value));
                        }
                        for (slot, name) in [
                            ("target", ".target"),
                            ("defined", ".defined"),
                            ("nextMethod", ".nextMethod"),
                        ] {
                            if let Some(value) = get_attrib(heap, interner, method, slot) {
                                bindings.push((interner.intern_symbol(name), value));
                            }
                        }
                        return r_core::eval::apply_closure_with_bindings(
                            heap,
                            interner,
                            formals,
                            body,
                            env,
                            args,
                            caller,
                            heap.eval.primitive_call,
                            method,
                            None,
                            &bindings,
                        )
                        .map(Some);
                    }
                    // Primitive/internal default markers mean no S4 method
                    // dispatch, exactly as R_possible_dispatch arranges.
                    Some(RObject::Primitive(_)) => return Ok(None),
                    _ => {}
                }
            }
        }
    }
    let Some(RObject::Closure { formals, body, env }) = heap.object(generic).cloned() else {
        return Ok(None);
    };
    r_core::eval::apply_closure_dispatched(
        heap,
        interner,
        formals,
        body,
        env,
        args,
        caller,
        generic,
        heap.eval.primitive_call,
    )
    .map(Some)
}

/// Group-generic primitive S4 dispatch (Ops, Math, Summary, Complex, matrixOps),
/// matching GNU `DispatchGroup` -> `R_possible_dispatch(..., promisedArgs = FALSE)`.
pub(super) fn dispatch_group_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    group: &str,
    id: PrimitiveId,
    args: ValueId,
    caller: ValueId,
    operands: &[ValueId],
) -> Result<Option<ValueId>, RSignal> {
    // DispatchGroup's fast pretest uses only the first two normalized
    // operands. A later named x cannot by itself start method selection.
    if group == "Summary"
        && operands.iter().take(2).all(|&v| {
            get_attrib(heap, interner, v, "class").is_none()
                && !heap.get(v).is_some_and(|slot| slot.flags.s4)
        })
    {
        return Ok(None);
    }
    if !operands
        .iter()
        .any(|&v| heap.get(v).is_some_and(|slot| slot.flags.s4))
    {
        return Ok(None);
    }
    let Some(entry) = heap.eval.primitive_methods.get(&id) else {
        return Ok(None);
    };
    if entry.suppressed
        || heap.eval.methods_dispatch_disabled
        || heap.eval.primitive_methods_disabled
    {
        return Ok(None);
    }
    let Some(generic) = entry.generic else {
        return Ok(None);
    };
    // A reset may leave the primitive table unset. Direct Summary methods
    // still quick-match by position, before the generic matches named x.
    // Ignore inherited group entries cached after full dispatch here.
    let table = entry.table.or_else(|| {
        if group != "Summary" {
            return None;
        }
        let RObject::Closure { env, .. } = heap.object(generic)? else {
            return None;
        };
        let length =
            r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".SigLength"))?;
        // GNU R_quick_dispatch has a 200-byte signature buffer. Invalid
        // or oversized signatures must leave selection to the generic.
        if !(1.0..200.0).contains(&first_real(heap, length.value).ok()?) {
            return None;
        }
        r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".MTable"))
            .map(|binding| binding.value)
    });
    let strip_tags = group == "Ops" || group == "matrixOps";
    let mut cells = Vec::with_capacity(operands.len());
    let mut tail = args;
    for &value in operands {
        let Some((expr, cdr, tag)) = pairlist_parts(heap, tail) else {
            return Ok(None);
        };
        tail = cdr;
        let promise = heap.alloc(RObject::Promise {
            expr,
            env: caller,
            value,
        });
        cells.push((promise, if strip_tags { ValueId::NIL } else { tag }));
    }
    let mut promised_args = ValueId::NIL;
    for (car, tag) in cells.into_iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: promised_args,
            tag,
        });
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(promised_args);

    // Summary replaces the primitive call's argument list before
    // DispatchGroup. Retain its head for both direct and generic S4 methods.
    let visible = match heap.object(heap.eval.primitive_call) {
        Some(RObject::Language { car, tag, .. }) if group == "Summary" => {
            roots.protect(heap.alloc(RObject::Language {
                car: *car,
                cdr: args,
                tag: *tag,
            }))
        }
        _ => heap.eval.primitive_call,
    };

    if let Some(table) = table {
        let method_table =
            r_core::env::lookup_in_frame(heap, table, interner.intern_symbol(".AllMTable"))
                .map(|binding| binding.value)
                .unwrap_or(table);
        let sig_len = if let Some(RObject::Closure { env, .. }) = heap.object(generic)
            && let Some(binding) =
                r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".SigLength"))
        {
            first_real(heap, binding.value).unwrap_or(operands.len() as f64) as usize
        } else {
            get_attrib(heap, interner, generic, "signature")
                .map(|v| string_vec(heap, interner, v).len())
                .unwrap_or(operands.len())
        };
        let mut classes = Vec::with_capacity(sig_len);
        for i in 0..sig_len {
            if let Some(&operand) = operands.get(i) {
                let class_value = attributes::data_class(heap, interner, operand);
                classes.push(
                    string_operand(heap, interner, class_value).unwrap_or_else(|| "NULL".into()),
                );
            } else {
                classes.push("missing".into());
            }
        }
        let key = interner.intern_symbol(&classes.join("#"));
        if let Some(binding) = r_core::env::lookup_in_frame(heap, method_table, key) {
            let method = read_binding(heap, interner, binding, method_table)?;
            if class_vector(heap, interner, method)
                .iter()
                .any(|class| class == "internalDispatchMethod")
            {
                return Ok(None);
            }
            match heap.object(method).cloned() {
                Some(RObject::Closure { formals, body, env }) => {
                    let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
                    if let Some(value) = get_attrib(heap, interner, generic, "generic")
                        .or_else(|| get_attrib(heap, interner, method, "generic"))
                    {
                        bindings.push((interner.intern_symbol(".Generic"), value));
                    }
                    for (slot, name) in [
                        ("target", ".target"),
                        ("defined", ".defined"),
                        ("nextMethod", ".nextMethod"),
                    ] {
                        if let Some(value) = get_attrib(heap, interner, method, slot) {
                            bindings.push((interner.intern_symbol(name), value));
                        }
                    }
                    return r_core::eval::apply_closure_with_bindings(
                        heap,
                        interner,
                        formals,
                        body,
                        env,
                        promised_args,
                        caller,
                        visible,
                        method,
                        None,
                        &bindings,
                    )
                    .map(Some);
                }
                Some(RObject::Primitive(_)) => return Ok(None),
                _ => {}
            }
        }
    }
    let Some(RObject::Closure { formals, body, env }) = heap.object(generic).cloned() else {
        return Ok(None);
    };
    r_core::eval::apply_closure_dispatched(
        heap,
        interner,
        formals,
        body,
        env,
        promised_args,
        caller,
        generic,
        visible,
    )
    .map(Some)
}

fn inheritance_distance(heap: &Heap, class: &str, target: &str) -> Option<usize> {
    let mut current = class;
    for distance in 0..=heap.eval.s4_classes.len() {
        if current == target {
            return Some(distance);
        }
        if current == "integer" && target == "numeric" {
            return Some(distance + 1);
        }
        let Some((_, Some(parent), _)) = heap.eval.s4_classes.get(current) else {
            break;
        };
        current = parent;
    }
    (target == "ANY").then_some(usize::MAX)
}

fn applicable_methods(
    heap: &Heap,
    interner: &SymbolInterner,
    table: ValueId,
    classes: &[String],
) -> Vec<ValueId> {
    let mut candidates = Vec::new();
    for symbol in r_core::env::frame_symbols(heap, table) {
        let name = interner.symbol_name(symbol);
        let signature: Vec<_> = name.split('#').collect();
        if signature.len() != classes.len() {
            continue;
        }
        let distances: Option<Vec<_>> = classes
            .iter()
            .zip(signature)
            .map(|(class, target)| inheritance_distance(heap, class, target))
            .collect();
        if let Some(distances) = distances
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, symbol)
        {
            candidates.push((distances, name, binding.value));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    candidates.into_iter().map(|(_, _, value)| value).collect()
}

/// Select from the method tables owned by the invoking generic. Its
/// arguments are already promises and must be forwarded without re-evaluation.
pub(super) fn standard_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Signature forcing temporarily detaches handlers. Keep selection and
    // primitive-method fallbacks opaque, as for UseMethod.
    let selection = heap.enter_opaque_primitive();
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
    let mut class_objs = Vec::with_capacity(sig.len());
    let roots = heap.eval.eval_roots.frame();
    let wrap_arg_err = |arg: &str, sig_err: RSignal| -> RSignal {
        match sig_err {
            RSignal::Error(err) => {
                let msg = match err {
                    EvalError::Condition(m) => m,
                    EvalError::ByteCondition(b) => String::from_utf8_lossy(&b).into_owned(),
                    EvalError::TypeError(m) | EvalError::UnsupportedForm(m) => m.to_string(),
                    EvalError::UnboundVariable(v) => format!("object '{v}' not found"),
                    EvalError::UnboundFunction(f) => format!("could not find function \"{f}\""),
                    EvalError::MissingArgument(a) | EvalError::GetMissingArgument(a) => {
                        format!("argument \"{a}\" is missing, with no default")
                    }
                    EvalError::NotCallable => r_core::diagnostic::NOT_CALLABLE.to_string(),
                    EvalError::RecursiveForcing => {
                        r_core::diagnostic::RECURSIVE_FORCING.to_string()
                    }
                    EvalError::NodeStackOverflow => "node stack overflow".to_string(),
                    EvalError::ExpressionStackOverflow => {
                        "evaluation nested too deeply: infinite recursion / options(expressions=)?"
                            .to_string()
                    }
                };
                RSignal::Error(EvalError::Condition(format!(
                    "error in evaluating the argument '{arg}' in selecting a method for function '{name}': {msg}"
                )))
            }
            other => other,
        }
    };
    for arg in &sig {
        let (class_val, class_str) = if arg == "..." {
            let ns = heap.packages.package_registry["methods"];
            let dots_fn =
                r_core::env::lookup_in_frame(heap, ns, interner.intern_symbol(".dotsClass"))
                    .ok_or(EvalError::TypeError("missing methods .dotsClass"))?
                    .value;
            let dots_id = interner.intern_symbol("...");
            let dots_sym = evaluation::name_sym_obj(heap, interner, dots_id);
            let cdr = heap.alloc(RObject::Pairlist {
                car: dots_sym,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let dots_call = heap.alloc(RObject::Language {
                car: dots_fn,
                cdr,
                tag: ValueId::NIL,
            });
            let saved_handlers = std::mem::take(&mut heap.conditions.calling_handlers);
            heap.conditions.calling_handlers = saved_handlers
                .iter()
                .copied()
                .filter(|h| {
                    !matches!(
                        interner.string_text(h.class_name),
                        "error" | "simpleError" | "condition"
                    )
                })
                .collect();
            let eval_res = eval(heap, interner, dots_call, caller_env);
            heap.conditions.calling_handlers = saved_handlers;
            let cval = eval_res.map_err(|err| {
                heap.conditions.error_signaled = false;
                wrap_arg_err("...", err)
            })?;
            let cstr = string_operand(heap, interner, cval).unwrap_or_else(|| "missing".into());
            (cval, cstr)
        } else {
            let sym = interner.intern_symbol(arg);
            let binding = r_core::env::lookup_in_frame(heap, caller_env, sym);
            match binding {
                Some(b) if b.value != ValueId::MISSING && !b.omitted => {
                    let saved_handlers = std::mem::take(&mut heap.conditions.calling_handlers);
                    heap.conditions.calling_handlers = saved_handlers
                        .iter()
                        .copied()
                        .filter(|h| {
                            !matches!(
                                interner.string_text(h.class_name),
                                "error" | "simpleError" | "condition"
                            )
                        })
                        .collect();
                    let eval_res = read_binding(heap, interner, b, caller_env);
                    heap.conditions.calling_handlers = saved_handlers;
                    let object = eval_res.map_err(|err| {
                        heap.conditions.error_signaled = false;
                        wrap_arg_err(arg, err)
                    })?;
                    let class = attributes::data_class(heap, interner, object);
                    let cstr =
                        string_operand(heap, interner, class).unwrap_or_else(|| "NULL".into());
                    (class, cstr)
                }
                _ => {
                    let cval = heap.alloc(RObject::String(vec![interner.intern_string("missing")]));
                    (cval, "missing".into())
                }
            }
        };
        roots.protect(class_val);
        class_objs.push(class_val);
        classes.push(class_str);
    }
    let key = interner.intern_symbol(&classes.join("#"));
    let mut selected = None;
    let all_mtable = field(heap, interner, ".AllMTable");
    for table in [all_mtable, field(heap, interner, ".MTable")] {
        if let Some(table) = table
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, key)
        {
            selected = Some(read_binding(heap, interner, binding, table)?);
            break;
        }
    }
    // GNU's do_inherited_table: when .AllMTable misses, invoke
    // methods:::.InheritForDispatch(class_objs, fdef, mtable) so baked
    // classes, multiple inheritance, class unions, old classes, and
    // MethodWithNext dispatch with full GNU semantics and populate .AllMTable.
    if selected.is_none()
        && let Some(mtable) = all_mtable
        && let Some(&ns) = heap.packages.package_registry.get("methods")
        && let Some(inherit_binding) =
            r_core::env::lookup_in_frame(heap, ns, interner.intern_symbol(".InheritForDispatch"))
    {
        let class_list = heap.alloc(RObject::List(class_objs));
        roots.protect(class_list);
        let mk_prom = |heap: &mut Heap, val: ValueId| {
            heap.alloc(RObject::Promise {
                expr: val,
                env: caller_env,
                value: val,
            })
        };
        let p3 = mk_prom(heap, mtable);
        let p2 = mk_prom(heap, generic);
        let p1 = mk_prom(heap, class_list);
        let cdr = heap.alloc(RObject::Pairlist {
            car: p3,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let cdr = heap.alloc(RObject::Pairlist {
            car: p2,
            cdr,
            tag: ValueId::NIL,
        });
        let cdr = heap.alloc(RObject::Pairlist {
            car: p1,
            cdr,
            tag: ValueId::NIL,
        });
        let inherit_call = heap.alloc(RObject::Language {
            car: inherit_binding.value,
            cdr,
            tag: ValueId::NIL,
        });
        roots.protect(inherit_call);
        let inherited = eval(heap, interner, inherit_call, caller_env)?;
        if inherited != ValueId::NIL {
            selected = Some(inherited);
        }
    }
    let candidates = field(heap, interner, ".MTable")
        .map(|table| applicable_methods(heap, interner, table, &classes))
        .unwrap_or_default();
    let method = selected
        .or_else(|| candidates.first().copied())
        .or_else(|| get_attrib(heap, interner, generic, "default"))
        .unwrap_or(ValueId::NIL);
    match heap.object(method).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
            // Forward non-promise formal bindings updated in the generic's
            // frame (e.g. by trace() entry tracers modifying arguments before
            // standardGeneric() runs), matching GNU's R_execMethod frame copy.
            let dots_sym = interner.intern_symbol("...");
            let mut fcursor = formals;
            while let Some((fcar, fcdr, ftag)) = pairlist_parts(heap, fcursor) {
                if let Some(RObject::Symbol { name: fsym, .. }) = heap.object(ftag) {
                    let fsym = *fsym;
                    if fsym != dots_sym
                        && let Some(b) = r_core::env::lookup_in_frame(heap, caller_env, fsym)
                        && b.value != ValueId::MISSING
                    {
                        let missing_in_generic = b.omitted;
                        let non_promise =
                            !matches!(heap.object(b.value), Some(RObject::Promise { .. }));
                        let method_has_no_default = fcar == ValueId::MISSING
                            || matches!(
                                heap.object(fcar),
                                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
                            );
                        if (!missing_in_generic && non_promise)
                            || (missing_in_generic && method_has_no_default)
                        {
                            bindings.push((fsym, b.value));
                        }
                    }
                }
                if fcdr == ValueId::NIL {
                    break;
                }
                fcursor = fcdr;
            }
            if let Some(value) = get_attrib(heap, interner, generic, "generic")
                .or_else(|| get_attrib(heap, interner, method, "generic"))
            {
                bindings.push((interner.intern_symbol(".Generic"), value));
            }
            for (slot, name) in [
                ("target", ".target"),
                ("defined", ".defined"),
                ("nextMethod", ".nextMethod"),
            ] {
                if let Some(value) = get_attrib(heap, interner, method, slot) {
                    bindings.push((interner.intern_symbol(name), value));
                }
            }
            if get_attrib(heap, interner, method, "nextMethod").is_none()
                && let Some(next) = candidates.iter().skip_while(|&&m| m != method).nth(1)
            {
                bindings.push((interner.intern_symbol(".nextMethod"), *next));
            }
            // Closure application binds the continuation and roots the
            // activation before any method code can run.
            drop(selection);
            r_core::eval::apply_closure_with_bindings(
                heap,
                interner,
                formals,
                body,
                env,
                supplied,
                caller_env,
                call,
                method,
                Some(callenv),
                &bindings,
            )
        }
        Some(RObject::Primitive(id)) => {
            let same_generic = heap
                .eval
                .primitive_methods
                .get(&id)
                .is_some_and(|entry| entry.generic == Some(generic));
            let previous = if same_generic {
                heap.eval
                    .primitive_methods
                    .get_mut(&id)
                    .map(|entry| std::mem::replace(&mut entry.suppressed, true))
            } else {
                None
            };
            let result = call_primitive(heap, interner, id, supplied, caller_env);
            if let Some(prev) = previous
                && let Some(entry) = heap.eval.primitive_methods.get_mut(&id)
            {
                entry.suppressed = prev;
            }
            result
        }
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

/// Reconstruct the matched call in the method's own frame, forwarding named
/// arguments as promises of their formal symbols, including explicit missingness.
pub(super) fn next_method_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    matched: ValueId,
    frame: ValueId,
) -> EvalResult {
    let sym = interner.intern_symbol(".nextMethod");
    let method = r_core::env::lookup_in_frame(heap, frame, sym)
        .ok_or(EvalError::TypeError(
            "'.nextMethod' was not assigned in the frame of the method call",
        ))?
        .value;
    let Some(RObject::Language { cdr, .. }) = heap.object(matched) else {
        return Err(EvalError::TypeError("expected a matched method call").into());
    };
    let mut tail = *cdr;
    let mut cells = Vec::new();
    while let Some((expr, rest, tag)) = pairlist_parts(heap, tail) {
        cells.push((
            if tag != ValueId::NIL && expr != ValueId::MISSING {
                tag
            } else {
                expr
            },
            tag,
        ));
        tail = rest;
    }
    for (car, tag) in cells.into_iter().rev() {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag,
        });
    }
    let primitive = match heap.object(method) {
        Some(RObject::Primitive(id)) => Some(*id),
        _ if class_vector(heap, interner, method)
            .iter()
            .any(|c| c == "internalDispatchMethod") =>
        {
            r_core::env::lookup_in_frame(heap, frame, interner.intern_symbol(".Generic"))
                .and_then(|b| string_operand(heap, interner, b.value))
                .and_then(|s| primitive_id_for_name(&s))
        }
        _ => None,
    };
    let head = if let Some(id) = primitive {
        heap.alloc(RObject::Primitive(id))
    } else {
        evaluation::name_sym_obj(heap, interner, sym)
    };
    let call = heap.alloc(RObject::Language {
        car: head,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let mut previous = false;
    if let Some(entry) = primitive.and_then(|id| heap.eval.primitive_methods.get_mut(&id)) {
        previous = std::mem::replace(&mut entry.suppressed, true);
    }
    let result = eval(heap, interner, call, frame);
    if let Some(entry) = primitive.and_then(|id| heap.eval.primitive_methods.get_mut(&id)) {
        entry.suppressed = previous;
    }
    result
}
