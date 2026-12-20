//! S4 class registration, inheritance queries, object construction, and validation.

use super::super::*;
use super::slots::s4_slot_get;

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
                heap.eval.s4_classes.insert(
                    class_name,
                    r_core::heap::S4ClassEntry {
                        slots,
                        parent: contains_first,
                        validity,
                    },
                );
            }
        }
    }
    heap.eval.visible = false;
    Ok(generator)
}

/// Class membership through the contains chain exactly as GNU's is().
pub fn s4_inherits(heap: &Heap, class: &str, target: &str) -> bool {
    let mut current = Some(class.to_string());
    while let Some(name) = current {
        if name == target {
            return true;
        }
        current = heap
            .eval
            .s4_classes
            .get(&name)
            .and_then(|entry| entry.parent.clone());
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

pub(in crate::primitives) fn validobject_builtin(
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
pub(in crate::primitives) fn new_from_definition(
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
            slot.flags.set_s4(true);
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

pub(in crate::primitives) fn call_get_class(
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

pub(in crate::primitives) fn get_cached_class(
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
