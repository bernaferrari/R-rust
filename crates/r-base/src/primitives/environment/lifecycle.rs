//! Environment creation, parent manipulation, names, and namespace imports.

use super::super::*;

pub(super) fn environment_operand(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<ValueId> {
    if value == ValueId::EMPTY_ENV
        || matches!(heap.object(value), Some(RObject::Environment { .. }))
    {
        return Some(value);
    }
    if !heap.get(value)?.flags.s4() {
        return None;
    }
    let data = get_attrib(heap, interner, value, ".xData")?;
    (data == ValueId::EMPTY_ENV || matches!(heap.object(data), Some(RObject::Environment { .. })))
        .then_some(data)
}

pub(super) fn check_parent_arity(
    heap: &Heap,
    args: ValueId,
    name: &str,
    expected: usize,
) -> Result<(), RSignal> {
    let count = raw_args(heap, args).len();
    if count != expected {
        let plural = if count == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{count} argument{plural} passed to .Internal({name}) which requires {expected}"
        ))
        .into());
    }
    Ok(())
}

/// parent.env<- — GNU's exact behavior: the target mutates in place so
/// every alias observes the new enclosure, locked modeled namespaces and
/// their imports refusing exactly as builtin.c's protection arranges.
pub fn parent_env_set(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    check_parent_arity(heap, args, "parent.env<-", 2)?;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    if operands[0] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let target = environment_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("argument is not an environment"))?;
    if target == ValueId::EMPTY_ENV {
        return Err(EvalError::Condition(
            "can not set parent of the empty environment".to_string(),
        )
        .into());
    }
    if r_core::env::is_locked(heap, target) {
        if heap
            .packages
            .package_registry
            .values()
            .any(|env| *env == target)
        {
            return Err(EvalError::Condition(
                "can not set the parent environment of a namespace".to_string(),
            )
            .into());
        }
        let imports = heap
            .packages
            .namespace_runtime
            .values()
            .any(|runtime| runtime.imports_env == Some(target));
        if imports
            || (r_core::env::enclosure_of(heap, target) == heap.packages.base_namespace_id
                && environment_name_of(heap, interner, target).starts_with("imports:"))
        {
            return Err(EvalError::Condition(
                "can not set the parent environment of package imports".to_string(),
            )
            .into());
        }
    }
    if operands[1] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let parent = environment_operand(heap, interner, operands[1])
        .ok_or(EvalError::TypeError("'parent' is not an environment"))?;
    // Check the complete proposed chain before changing the target. Do not
    // rely on the bounded search-path display helper for cycle detection.
    let mut seen = std::collections::HashSet::new();
    let mut cursor = parent;
    while cursor != ValueId::EMPTY_ENV {
        if cursor == target || !seen.insert(cursor) {
            return Err(EvalError::TypeError("cycles in parent chains are not allowed").into());
        }
        let Some(next) = r_core::env::enclosure_of(heap, cursor) else {
            break;
        };
        cursor = next;
    }
    if let Some(RObject::Environment { enclos: slot, .. }) = heap.object_mut(target) {
        *slot = parent;
    }
    Ok(operands[0])
}

/// The environment's print name exactly as environmentName arranges.
/// Canonical environments answer their identity names before consulting
/// attributes — a user attribute on .GlobalEnv never renames R_GlobalEnv —
/// while ordinary and attachment environments use their `name` attribute.
pub(crate) fn environment_name_of(heap: &Heap, interner: &SymbolInterner, env: ValueId) -> String {
    if Some(env) == heap.packages.global_env_id {
        return "R_GlobalEnv".to_string();
    }
    if Some(env) == heap.packages.base_env_id {
        return "base".to_string();
    }
    if env == ValueId::EMPTY_ENV {
        return "R_EmptyEnv".to_string();
    }
    if let Some((name, _)) = heap
        .packages
        .package_registry
        .iter()
        .find(|(_, namespace)| **namespace == env)
    {
        return name.clone();
    }
    get_attrib(heap, interner, env, "name")
        .and_then(|n| string_operand(heap, interner, n))
        .unwrap_or_default()
}

pub(in crate::primitives) fn new_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's new.env(hash = TRUE, parent = parent.frame(), size = 29L).
    // hash is not a performance hint here: bucket enumeration order is
    // observable through as.list/env2list, so the frame shape is semantic.
    let mut parent = caller_env;
    let mut hash = true;
    let mut size = 29usize;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let logical_value = |v: ValueId| -> Option<bool> {
            match heap.object(v) {
                Some(RObject::Logical(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Integer(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Real(vals)) => vals.first().map(|x| *x != 0.0 && !x.is_nan()),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("parent") => parent = value,
            Some("hash") => {
                if let Some(v) = logical_value(value) {
                    hash = v;
                }
            }
            Some("size") => {
                size = match heap.object(value) {
                    Some(RObject::Integer(vals)) => {
                        vals.first().copied().unwrap_or(29).max(0) as usize
                    }
                    Some(RObject::Real(vals)) => {
                        vals.first().copied().unwrap_or(29.0).max(0.0) as usize
                    }
                    _ => size,
                };
            }
            _ => match positional {
                1 => {
                    if let Some(v) = logical_value(value) {
                        hash = v;
                    }
                }
                2 => parent = value,
                3 => {
                    size = match heap.object(value) {
                        Some(RObject::Integer(vals)) => {
                            vals.first().copied().unwrap_or(29).max(0) as usize
                        }
                        Some(RObject::Real(vals)) => {
                            vals.first().copied().unwrap_or(29.0).max(0.0) as usize
                        }
                        _ => size,
                    };
                }
                _ => {}
            },
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if hash {
        Ok(r_core::env::new_hashed_environment(heap, parent, size))
    } else {
        Ok(r_core::env::new_environment(heap, parent))
    }
}

pub(in crate::primitives) fn parent_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    check_parent_arity(heap, args, "parent.env", 1)?;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?;
    let env = environment_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("argument is not an environment"))?;
    if env == ValueId::EMPTY_ENV {
        return Err(EvalError::TypeError("the empty environment has no parent").into());
    }
    r_core::env::enclosure_of(heap, env)
        .ok_or_else(|| EvalError::TypeError("argument is not an environment").into())
}

pub(in crate::primitives) fn environment_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Closure environment replacement copies the closure exactly
    // as GNU — formals and body shared, env swapped; every other
    // object carrying the arrangement as the .Environment attribute
    // exactly as formulas arrange.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let env_is_null =
        operands[1] == ValueId::NIL || matches!(heap.object(operands[1]), Some(RObject::Nil));
    let env_is_env = operands[1] == ValueId::EMPTY_ENV
        || matches!(heap.object(operands[1]), Some(RObject::Environment { .. }));
    if !env_is_null && !env_is_env {
        return Err(EvalError::TypeError("replacement object is not an environment").into());
    }
    match heap.object(operands[0]).cloned() {
        Some(RObject::Primitive(_)) => {
            if !env_is_null {
                signal_warning(
                    heap,
                    interner,
                    "setting environment of a primitive is deprecated",
                    caller_env,
                )?;
            }
            Ok(operands[0])
        }
        Some(RObject::Closure { formals, body, .. }) => {
            if env_is_null {
                return Err(EvalError::TypeError("use of NULL environment is defunct").into());
            }
            let (orig_attrib, orig_flags) = heap
                .get(operands[0])
                .map(|s| (s.attrib, s.flags))
                .unwrap_or((ValueId::NIL, Default::default()));
            let result = heap.alloc(RObject::Closure {
                formals,
                body,
                env: operands[1],
            });
            if let Some(slot) = heap.get_mut(result) {
                slot.attrib = orig_attrib;
                slot.flags = orig_flags;
            }
            Ok(result)
        }
        None if operands[0] == ValueId::NIL => {
            if env_is_null {
                Ok(ValueId::NIL)
            } else {
                Err(EvalError::TypeError("attempt to set an attribute on NULL").into())
            }
        }
        Some(RObject::Nil) => {
            if env_is_null {
                Ok(ValueId::NIL)
            } else {
                Err(EvalError::TypeError("attempt to set an attribute on NULL").into())
            }
        }
        Some(_) => copy_with_attrib(heap, interner, operands[0], ".Environment", operands[1])
            .map_err(RSignal::from),
        _ => Err(EvalError::TypeError("environment<- requires a function").into()),
    }
}

pub(in crate::primitives) fn environment_name_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = eval_args(heap, interner, args, caller_env, 1)?[0];
    let label = if value == ValueId::EMPTY_ENV {
        "R_EmptyEnv"
    } else if Some(value) == heap.packages.global_env_id {
        "R_GlobalEnv"
    } else if Some(value) == heap.packages.base_env_id
        || Some(value) == heap.packages.base_namespace_id
    {
        "base"
    } else if matches!(heap.object(value), Some(RObject::Environment { .. })) {
        let attr = get_attrib(heap, interner, value, "name");
        if let Some(id) = attr
            && let Some(RObject::String(names)) = heap.object(id)
            && let Some(first) = names.first()
            && interner.string_text(*first).starts_with("package:")
        {
            return Ok(heap.alloc(RObject::String(vec![*first])));
        }
        if packages::is_namespace(heap, interner, value)? {
            if let Some(spec) = packages::namespace_spec(heap, interner, value)?
                && let Some(RObject::String(names)) = heap.object(spec)
            {
                return Ok(heap.alloc(RObject::String(vec![names[0]])));
            }
            if let Some((name, _)) = heap
                .packages
                .package_registry
                .iter()
                .find(|(_, ns)| **ns == value)
            {
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(name)])));
            }
        }
        if let Some(id) = attr {
            return Ok(id);
        }
        ""
    } else {
        ""
    };
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(label)])))
}

pub(in crate::primitives) fn environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // .Internal(environment(fun)) evaluates its operands before the
    // arity check, including surplus expressions supplied by a direct call.
    // Querying a closure's environment does not need ALTREP materialization.
    let raw = raw_args(heap, args);
    let mut v = ValueId::NIL;
    for (index, &arg) in raw.iter().enumerate() {
        if arg == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {} is empty", index + 1)).into());
        }
        let evaluated = eval(heap, interner, arg, caller_env)?;
        v = force_if_promise(heap, interner, evaluated)?;
    }
    if raw.len() != 1 {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to .Internal(environment) which requires 1",
            raw.len()
        ))
        .into());
    }
    // builtin.c::do_envir returns the active context's sysparent. In the
    // ordinary public call this is the caller of the environment wrapper.
    if v == ValueId::NIL || matches!(heap.object(v), Some(RObject::Nil)) {
        return Ok(heap
            .eval
            .contexts
            .last()
            .map_or(caller_env, |ctx| ctx.callenv));
    }
    match heap.object(v) {
        Some(RObject::Closure { env, .. }) => Ok(*env),
        // GNU's formula behavior exactly — the .Environment
        // attribute answering for formulas and terms objects
        // exactly as the birth-frame arrangement arranges;
        // anything else without `.Environment` answers NULL.
        _ => {
            if let Some(ev) = get_attrib(heap, interner, v, ".Environment") {
                return Ok(ev);
            }
            Ok(ValueId::NIL)
        }
    }
}

pub(in crate::primitives) fn import_into_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 4)?;
    let impenv = ops[0];
    let impnames = string_vec(heap, interner, ops[1]);
    let expenv = ops[2];
    let expnames = string_vec(heap, interner, ops[3]);
    if !matches!(heap.object(impenv), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("bad import environment argument".to_string()).into());
    }
    if !matches!(heap.object(expenv), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("bad export environment argument".to_string()).into());
    }
    if impnames.len() != expnames.len() {
        return Err(EvalError::Condition(
            "import and export name vectors must be the same length".into(),
        )
        .into());
    }
    for (imp_name, exp_name) in impnames.iter().zip(expnames.iter()) {
        let exp_sym = interner.intern_symbol(exp_name);
        let imp_sym = interner.intern_symbol(imp_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, expenv, exp_sym) {
            let val = binding.value;
            let _ = r_core::env::define(heap, impenv, imp_sym, val);
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
