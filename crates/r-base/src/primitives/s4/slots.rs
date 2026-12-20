//! S4 slot extraction, assignment, attribute updates, and `slotNames`.

use super::super::*;
use super::classes::s4_inherits;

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
    // Match GNU's slot-name validation: missing, non-scalar, NA, or empty
    // names raise the invalid-type error.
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
    if (heap.get(obj).is_some_and(|s| s.flags.s4())
        || get_attrib(heap, interner, obj, "class").is_some())
        && let Some(value) = get_attrib(heap, interner, obj, slot_name)
        && !(slot_name == "names" && internal_names_metadata)
        && !(slot_name == "class" && !heap.get(obj).is_some_and(|s| s.flags.s4()))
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
                let (body, attrib, s4) = (slot.body.clone(), slot.attrib, slot.flags.s4());
                let copy = heap.alloc(body);
                if let Some(copy_slot) = heap.get_mut(copy) {
                    copy_slot.attrib = attrib;
                    copy_slot.flags.set_s4(s4);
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
            && !heap.get(obj).is_some_and(|slot| slot.flags.s4())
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
    // Restrict positional list lookup to registered S4 classes so plain
    // lists never expose their element names through slot extraction.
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
    // Match GNU's error messages: registered S4 classes report the missing
    // slot by class name, while other objects report the object's type.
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
            if heap.get(obj).is_some_and(|s| s.flags.s4()) {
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
pub(in crate::primitives) fn assign_slot_attribute(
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
    if heap.get(obj).is_some_and(|s| s.flags.s4()) {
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
            let slot = heap
                .get_mut(result)
                .ok_or(EvalError::TypeError("invalid object"))?;
            slot.attrib = new_attrib;
            slot.flags.set_s4(true);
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
