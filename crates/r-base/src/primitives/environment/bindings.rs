//! Binding access, assignment, locking, active bindings, removal, and finalizers.

use super::super::*;
use super::lifecycle::{check_parent_arity, environment_operand};

/// Read a binding's value honoring GNU's active-binding semantics: active
/// bindings invoke their stored closure with zero arguments and yield the
/// result; plain bindings force through the promise layer.
pub fn read_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    binding: r_core::object::Binding,
    caller_env: ValueId,
) -> EvalResult {
    if !binding.active {
        return force_if_promise(heap, interner, binding.value);
    }
    match heap.object(binding.value).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = r_core::eval::apply_closure_public(
                heap,
                interner,
                formals,
                body,
                env,
                ValueId::NIL,
                caller_env,
            )?;
            force_if_promise(heap, interner, applied)
        }
        _ => force_if_promise(heap, interner, binding.value),
    }
}

/// Environment extraction exposes the missing argument as the empty
/// symbol. Keep the internal sentinel in the frame for missing() and get().
pub(in crate::primitives) fn extracted_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    binding: r_core::object::Binding,
    caller_env: ValueId,
) -> EvalResult {
    if binding.value == ValueId::MISSING {
        let sym = interner.intern_symbol("");
        return Ok(evaluation::name_sym_obj(heap, interner, sym));
    }
    read_binding(heap, interner, binding, caller_env)
}

/// Active-binding write — invoke the stored closure with the assigned
/// value as its single pre-forced argument, exactly as GNU.
pub fn invoke_active_write(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let forced = heap.alloc(RObject::Promise {
        expr: value,
        env: caller_env,
        value,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => r_core::eval::apply_closure_public(
            heap, interner, formals, body, env, arg_node, caller_env,
        ),
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// GNU reg.finalizer(e, f, onexit): register a closure finalizer through the
/// heap's weak-reference mechanism. Keys are environments or external pointers,
/// the flag coerces through asLogical's first element, and registration
/// returns visible NULL exactly as the pinned oracle answers.
pub fn reg_finalizer_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let key = operands[0];
    let finalizer = operands[1];
    if !matches!(
        heap.object(key),
        Some(RObject::Environment { .. }) | Some(RObject::External(_))
    ) {
        return Err(EvalError::Condition(
            "first argument must be environment or external pointer".to_string(),
        )
        .into());
    }
    if !matches!(heap.object(finalizer), Some(RObject::Closure { .. })) {
        return Err(EvalError::Condition("second argument must be a function".to_string()).into());
    }
    // GNU's asLogical coercion of the first element: logical/integer/real
    // coerce, NA of any kind and every non-coercible input errors.
    let on_exit_value = operands[2];
    let flag = match heap.object(on_exit_value) {
        Some(RObject::Logical(vals)) => match vals.first() {
            Some(&v) if v != r_core::object::NA_INTEGER => Some(v != 0),
            _ => None,
        },
        Some(RObject::Integer(vals)) => match vals.first() {
            Some(&v) if v != r_core::object::NA_INTEGER => Some(v != 0),
            _ => None,
        },
        Some(RObject::Real(vals)) => match vals.first() {
            Some(&v) if !v.is_nan() => Some(v != 0.0),
            _ => None,
        },
        _ => None,
    };
    let Some(on_exit) = flag else {
        return Err(
            EvalError::Condition("third argument must be 'TRUE' or 'FALSE'".to_string()).into(),
        );
    };
    heap.alloc(RObject::WeakRef {
        key,
        value: ValueId::NIL,
        finalizer,
        on_exit,
    });
    Ok(ValueId::NIL)
}

/// `assign(name, value, envir)` — GNU's programmatic define: the name is a
/// character string, the target environment defaults to the caller.
pub fn assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_assign exactly — assign(x, value, envir, inherits)
    // positional: a length-zero or non-string name is the invalid first
    // argument, oversized names warn and ride their first element, a
    // NULL environment is defunct, and inherits=TRUE walks the enclosure
    // chain exactly as GNU's setVar — the first containing frame
    // receiving the binding, the global environment answering when no
    // frame holds it.
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let name_info = match heap.object(operands[0]) {
        Some(RObject::String(values)) if !values.is_empty() => {
            Some((values.len(), interner.string_text(values[0]).to_string()))
        }
        _ => None,
    };
    let (name_count, name) = match name_info {
        Some(pair) => pair,
        None => return Err(EvalError::Condition("invalid first argument".to_string()).into()),
    };
    if name_count > 1 {
        heap.defer_warning((
            "only the first element is used as variable name".to_string(),
            None,
        ));
    }
    if operands[2] == ValueId::NIL {
        return Err(EvalError::Condition("use of NULL environment is defunct".to_string()).into());
    }
    if !matches!(heap.object(operands[2]), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("invalid 'envir' argument".to_string()).into());
    }
    let env = operands[2];
    let inherits = match coerce_logical_scalar(heap, operands[3]) {
        Ok(Some(v)) => v,
        Ok(None) => {
            return Err(EvalError::Condition("invalid 'inherits' argument".to_string()).into());
        }
        Err(e) => return Err(e.into()),
    };
    let sym = interner.intern_symbol(&name);
    if name.is_empty() {
        return Err(
            EvalError::Condition("attempt to use zero-length variable name".to_string()).into(),
        );
    }
    // GNU's assign errors on a locked existing binding exactly as
    // assignment through `<-` does — redefinition is not a loophole.
    let target = if inherits {
        match r_core::env::lookup(heap, env, sym) {
            Some((frame, _)) => frame,
            None => heap.packages.global_env_id.unwrap_or(env),
        }
    } else {
        env
    };
    if r_core::env::binding_is_locked(heap, target, sym) {
        return Err(EvalError::Condition(format!(
            "cannot change value of locked binding for '{}'",
            name
        ))
        .into());
    }
    if let Some(binding) = r_core::env::lookup_in_frame(heap, target, sym)
        && binding.active
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(target);
        roots.protect(binding.value);
        roots.protect(operands[1]);
        invoke_active_write(heap, interner, binding.value, operands[1], caller_env)?;
        heap.eval.visible = false;
        return Ok(operands[1]);
    }
    r_core::env::define(heap, target, sym, operands[1]).map_err(|error| match error {
        r_core::env::EnvError::LockedEnvironment => RSignal::Error(EvalError::Condition(
            "cannot add bindings to a locked environment".to_string(),
        )),
        r_core::env::EnvError::LockedBinding => RSignal::Error(EvalError::Condition(format!(
            "cannot change value of locked binding for '{}'",
            name
        ))),
        r_core::env::EnvError::NotAnEnvironment => {
            RSignal::Error(EvalError::Condition("invalid 'envir' argument".to_string()))
        }
    })?;
    // GNU: assign returns the value invisibly.
    heap.eval.visible = false;
    Ok(operands[1])
}

fn binding_symbol(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<r_core::intern::SymId, EvalError> {
    match heap.object(value) {
        Some(RObject::Symbol { name, .. }) => Ok(*name),
        Some(RObject::String(names)) if !names.is_empty() => {
            let name = interner.string_text(names[0]).to_owned();
            if name.is_empty() {
                return Err(EvalError::TypeError(
                    "attempt to use zero-length variable name",
                ));
            }
            Ok(interner.intern_symbol(&name))
        }
        _ => Err(EvalError::TypeError("not a symbol")),
    }
}

pub(in crate::primitives) fn binding_query(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::Condition(format!(
            "no binding for \"{}\"",
            interner.symbol_name(sym)
        ))
        .into());
    };
    if id == PrimitiveId::ACTIVE_BINDING_FUNCTION {
        if !binding.active {
            return Err(EvalError::Condition(format!(
                "no active binding for \"{}\"",
                interner.symbol_name(sym)
            ))
            .into());
        }
        return Ok(binding.value);
    }
    let answer = if id == BINDING_IS_LOCKED {
        binding.locked
    } else {
        binding.active
    };
    Ok(heap.alloc(RObject::Logical(vec![i32::from(answer)])))
}

pub(in crate::primitives) fn lock_binding_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    let name = interner.symbol_name(sym);
    if r_core::env::lookup_in_frame(heap, operands[1], sym).is_none() {
        return Err(EvalError::Condition(format!("no binding for \"{name}\"")).into());
    }
    let result = if id == LOCK_BINDING {
        r_core::env::lock_binding(heap, operands[1], sym)
    } else {
        r_core::env::unlock_binding(heap, operands[1], sym)
    };
    result.map_err(|_| RSignal::Error(EvalError::TypeError("binding operation failed")))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn lock_environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // bindings=TRUE locks every existing binding alongside the
    // frame itself exactly as GNU.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut lock_bindings = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match tname.as_deref() {
            Some("bindings") => lock_bindings = logical_scalar(heap, v),
            _ => positional.push(v),
        }
        cursor = next;
    }
    if positional.len() > 1 {
        lock_bindings = logical_scalar(heap, positional[1]);
    }
    if positional.is_empty() {
        return Err(EvalError::TypeError("lockEnvironment requires an environment").into());
    }
    r_core::env::lock_environment(heap, positional[0])
        .map_err(|_| RSignal::Error(EvalError::TypeError("not an environment")))?;
    if lock_bindings {
        let _ = r_core::env::lock_all_bindings(heap, positional[0]);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn make_active_binding_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU: the closure becomes the binding's value with the active
    // flag — reads invoke it with zero arguments, writes with the
    // assigned value. Locked environments reject installation.
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let sym = binding_symbol(heap, interner, operands[0])?;
    if !matches!(
        heap.object(operands[1]),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(EvalError::TypeError("not a function").into());
    }
    if let Some(binding) = r_core::env::lookup_in_frame(heap, operands[2], sym) {
        if !binding.active {
            return Err(EvalError::TypeError("symbol already has a regular binding").into());
        }
        if binding.locked {
            return Err(
                EvalError::TypeError("cannot change active binding if binding is locked").into(),
            );
        }
    } else if r_core::env::is_locked(heap, operands[2]) {
        return Err(EvalError::TypeError("cannot add bindings to a locked environment").into());
    }
    r_core::env::define(heap, operands[2], sym, operands[1])
        .map_err(|_| RSignal::Error(EvalError::TypeError("not an environment")))?;
    r_core::env::mutate_binding_public(heap, operands[2], sym, |b| b.active = true)
        .map_err(|_| RSignal::Error(EvalError::TypeError("active binding install")))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn rm_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // base/R/rm.R validates the unevaluated dots before this primitive
    // receives .Internal(remove(list, envir, inherits)).
    check_parent_arity(heap, args, "remove", 3)?;
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    if args[0] == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    let Some(RObject::String(names)) = heap.object(args[0]) else {
        return Err(EvalError::TypeError("invalid first argument").into());
    };
    let names = names.clone();
    if args[1] == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    let env = environment_operand(heap, interner, args[1])
        .ok_or(EvalError::TypeError("invalid 'envir' argument"))?;
    let flag = if vector_length(heap, args[2]).is_some_and(|n| n > 1) {
        subset::extract_element_at(heap, args[2], 0)?
    } else {
        args[2]
    };
    let inherits = strings::gnu_boolean_scalar(heap, interner, flag)
        .map_err(|_| EvalError::TypeError("invalid 'inherits' argument"))?;
    for name in names {
        let text = interner.string_text(name);
        let text = if text == "\0NA" { "NA" } else { text }.to_string();
        let sym = interner.intern_symbol(&text);
        let mut target = env;
        let mut removed = false;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if target == ValueId::EMPTY_ENV {
                break;
            }
            if Some(target) == heap.packages.base_namespace_id {
                return Err(
                    EvalError::TypeError("cannot remove variables from base namespace").into(),
                );
            }
            if Some(target) == heap.packages.base_env_id {
                return Err(EvalError::TypeError(
                    "cannot remove variables from the base environment",
                )
                .into());
            }
            removed = r_core::env::remove(heap, target, sym).map_err(|err| match err {
                r_core::env::EnvError::LockedEnvironment | r_core::env::EnvError::LockedBinding => {
                    EvalError::TypeError("cannot remove bindings from a locked environment")
                }
                _ => EvalError::TypeError("invalid 'envir' argument"),
            })?;
            if removed || !inherits {
                break;
            }
            target = r_core::env::enclosure_of(heap, target).unwrap_or(ValueId::EMPTY_ENV);
        }
        if !removed {
            signal_warning(
                heap,
                interner,
                &format!("object '{text}' not found"),
                caller_env,
            )?;
        }
    }
    Ok(ValueId::NIL)
}
