use super::super::*;

/// Read one named field of a restart object as a plain string.
pub fn restart_field_string(
    heap: &Heap,
    interner: &SymbolInterner,
    restart: ValueId,
    field: &str,
) -> Option<String> {
    if let Some(RObject::List(items)) = heap.object(restart) {
        let names =
            get_attrib(heap, interner, restart, "names").and_then(|id| match heap.object(id) {
                Some(RObject::String(entries)) => Some(entries.clone()),
                _ => None,
            })?;
        let pos = names
            .iter()
            .position(|e| interner.string_text(*e) == field)?;
        if pos < items.len() {
            return string_operand(heap, interner, items[pos]);
        }
    }
    None
}

/// GNU errors.c supplies this final unnamed pair after the dynamic
/// stack. It has no handler, description or exit environment.
pub(in crate::primitives) fn abort_restart(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    let name = heap.alloc(RObject::String(vec![interner.intern_string("abort")]));
    let object = heap.alloc(RObject::List(vec![name, ValueId::NIL]));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("restart")]));
    Ok(copy_with_attrib(heap, interner, object, "class", class)?)
}

fn restart_exit(heap: &Heap, restart: ValueId) -> Option<ValueId> {
    let RObject::List(items) = heap.object(restart)? else {
        return None;
    };
    items.get(1).copied()
}

/// Wrap values as pre-forced promise arguments exactly as the active-
/// binding invocation does — the receiver's formals bind directly.
pub fn promise_args(heap: &mut Heap, values: &[ValueId], env: ValueId) -> ValueId {
    let mut head = ValueId::NIL;
    for value in values.iter().rev() {
        let forced = heap.alloc(RObject::Promise {
            expr: *value,
            env,
            value: *value,
        });
        head = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: head,
            tag: ValueId::NIL,
        });
    }
    head
}

/// Apply a closure value to already-computed argument values.
pub fn apply_closure_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let arg_node = promise_args(heap, values, caller_env);
            r_core::eval::apply_closure_public(
                heap, interner, formals, body, env, arg_node, caller_env,
            )
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// withRestarts(expr, ...) — register the tagged restart handlers for the
/// dynamic extent of the expression. An invokeRestart matching one of the
/// frame's restarts unwinds here and the handler's value becomes the whole
/// form's value exactly as GNU.
pub fn with_restarts_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let call = heap.eval.primitive_call;
    r_core::apply::with_restarts_form(heap, interner, args, caller_env, call)
}

/// invokeRestart/tryInvokeRestart — unwind to the owning frame with the
/// argument values. The try form returns NULL quietly when no restart
/// answers exactly as GNU.
pub fn invoke_restart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    try_form: bool,
) -> EvalResult {
    // Resolve r before forcing ... . A missing restart must not run
    // side effects from a handler's arguments, including in the try form.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let mut rest = raw_args_tagged(heap, args);
    let mut named = rest.iter().enumerate().filter(|&(_, &(_, tag))| {
        matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "r")
    }).map(|(i, _)| i);
    let index = named
        .next()
        .or_else(|| rest.iter().position(|&(_, tag)| tag == ValueId::NIL));
    if named.next().is_some() {
        return Err(EvalError::TypeError(
            "formal argument \"r\" matched by multiple actual arguments",
        )
        .into());
    }
    let Some(index) = index.filter(|&i| rest[i].0 != ValueId::MISSING) else {
        return Err(EvalError::TypeError("argument \"r\" is missing, with no default").into());
    };
    let target = eval(heap, interner, rest.remove(index).0, caller_env)?;
    let target = roots.protect(force_if_promise(heap, interner, target)?);
    let found = if types::inherits_any_class(heap, interner, target, &["restart"]) {
        target
    } else {
        let len = vector_length(heap, target).unwrap_or(0);
        if len > 1 {
            return Err(EvalError::Condition(format!(
                "'length = {len}' in coercion to 'logical(1)'"
            ))
            .into());
        }
        if len == 0 || types::element_is_na(heap, interner, target, 0) {
            return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
        }
        let names = strings_of_value(heap, interner, target)?;
        let name = names
            .first()
            .map(|s| interner.string_text(*s))
            .unwrap_or_default();
        if let Some(entry) = heap.conditions.restart_stack.iter().rev().find(|entry| {
            restart_field_string(heap, interner, entry.object, "name").as_deref() == Some(name)
        }) {
            entry.object
        } else if name == "abort" {
            roots.protect(abort_restart(heap, interner)?)
        } else if try_form {
            heap.eval.visible = false;
            return Ok(ValueId::NIL);
        } else {
            return Err(EvalError::Condition(format!("no 'restart' '{name}' found")).into());
        }
    };
    let mut values = Vec::with_capacity(rest.len());
    for (expr, tag) in rest {
        let value = eval(heap, interner, expr, caller_env)?;
        values.push((roots.protect(force_if_promise(heap, interner, value)?), tag));
    }
    // GNU .invokeRestart forces the argument list before jumping.
    let exit = restart_exit(heap, found).ok_or(EvalError::TypeError("bad restart"))?;
    if exit == ValueId::NIL {
        return Err(RSignal::Abort);
    }
    let id = heap
        .conditions
        .restart_stack
        .iter()
        .rev()
        .find(|entry| restart_exit(heap, entry.object) == Some(exit))
        .map(|entry| entry.id)
        .ok_or(EvalError::TypeError("restart not on stack"))?;
    Err(RSignal::RestartInvoke { id, args: values })
}

/// findRestart(name) — the innermost matching restart object or NULL.
pub fn find_restart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let wanted = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v));
    if let Some(name) = wanted {
        for entry in heap.conditions.restart_stack.iter().rev() {
            if restart_field_string(heap, interner, entry.object, "name").as_deref()
                == Some(name.as_str())
            {
                return Ok(entry.object);
            }
        }
        if name == "abort" {
            return abort_restart(heap, interner);
        }
    }
    Ok(ValueId::NIL)
}
