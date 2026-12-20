//! The `@` and `@<-` slot operators and `@.<class>` S3 method lookup.

use super::super::*;
use super::slots::{s4_slot_get, s4_slot_set};

/// Resolve an `@.<class>` S3 method through the user-visible chain and
/// base's registered-methods table, matching GNU's `R_LookupMethod`.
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

pub(in crate::primitives) fn at_op_builtin(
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
    // Match GNU's `@` dispatch: S4 objects go straight to slot extraction,
    // S3-classed objects try `@.<class>` methods before failing, and
    // unclassed objects (except `.Data`) raise the no-applicable-method error.
    let object_class = match get_attrib(heap, interner, object, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => String::new(),
        },
        None => String::new(),
    };
    let is_s4_object = heap.get(object).is_some_and(|s| s.flags.s4())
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

pub(in crate::primitives) fn at_assign_builtin(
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
