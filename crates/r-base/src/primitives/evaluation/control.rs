use super::super::*;

pub(in crate::primitives) fn withvisible_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // withVisible captures the evaluation's own visibility into a
    // two-element named list exactly as GNU.
    let raw = raw_args(heap, args);
    let expr = match raw.first() {
        Some(e) => *e,
        None => {
            return Err(EvalError::TypeError("withVisible requires an expression").into());
        }
    };
    let value = eval(heap, interner, expr, caller_env)?;
    let visible = heap.eval.visible;
    let visible_flag = heap.alloc(RObject::Logical(vec![visible as i32]));
    let result = heap.alloc(RObject::List(vec![value, visible_flag]));
    let names_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("value"),
        interner.intern_string("visible"),
    ]));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// GNU's .Internal(Recall(...)) behavior. The public Recall closure's own
/// activation supplies the replacement argument promises; the closure
/// activation immediately beneath it is the recursive target.
pub(in crate::primitives) fn recall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> EvalResult {
    let recall_error = || {
        RSignal::error(EvalError::Condition(
            "'Recall' called from outside a closure".to_string(),
        ))
    };
    let Some(recall_idx) = heap
        .eval
        .contexts
        .iter()
        .rposition(|ctx| ctx.frame == caller_env)
    else {
        return Err(recall_error());
    };
    let recall_ctx = heap.eval.contexts[recall_idx];
    let Some(&target_ctx) = heap.eval.contexts[..recall_idx]
        .iter()
        .rev()
        .find(|ctx| ctx.frame == recall_ctx.callenv)
    else {
        return Err(recall_error());
    };
    let Some(RObject::Closure { formals, body, env }) = heap.object(target_ctx.closure).cloned()
    else {
        return Err(recall_error());
    };
    r_core::eval::apply_closure_with_bindings(
        heap,
        interner,
        formals,
        body,
        env,
        recall_ctx.supplied,
        target_ctx.callenv,
        target_ctx.call,
        target_ctx.closure,
        Some(target_ctx.callenv),
        &[],
    )
}

/// GNU Exec(expr, envir) without a tail-call jump target: evaluate the
/// call expression in the requested environment exactly as the non-jump
/// fallback in do_tailcall arranges.
pub(in crate::primitives) fn exec_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["expr", "envir"])?;
    let mut expr = matched[0]
        .filter(|v| *v != ValueId::MISSING)
        .ok_or(EvalError::TypeError(
            "argument \"expr\" is missing, with no default",
        ))?;
    if let Some(RObject::Expression(items)) = heap.object(expr)
        && items.len() == 1
    {
        expr = items[0];
    }
    if !matches!(heap.object(expr), Some(RObject::Language { .. })) {
        return Err(EvalError::TypeError("\"expr\" must be a call expression").into());
    }
    let env = matched[1].unwrap_or(caller_env);
    if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("invalid 'envir' argument").into());
    }
    eval(heap, interner, expr, env)
}

/// GNU Tailcall(FUN, ...): jump out of the target closure frame (bypassing
/// intermediate expressions and `.Internal(eval())` frames), forward symbol
/// promises / missing arguments from `caller_env`, and run `FUN` with the
/// target closure's `callenv` as its `parent.frame()`.
pub(in crate::primitives) fn tailcall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((fun, tail, _)) = pairlist_parts(heap, args) else {
        return Err(EvalError::TypeError("argument \"FUN\" is missing, with no default").into());
    };
    if fun == ValueId::MISSING {
        return Err(EvalError::TypeError("argument \"FUN\" is missing, with no default").into());
    }
    let target_ctx = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .map(|ctx| (ctx.frame, ctx.callenv));
    let call = heap.alloc(RObject::Language {
        car: fun,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let fun_val = eval(heap, interner, fun, caller_env)?;
    let fun_val = force_if_promise(heap, interner, fun_val)?;
    let value = if let (Some((_, target_callenv)), Some(RObject::Closure { formals, body, env })) =
        (target_ctx, heap.object(fun_val).cloned())
    {
        // Build argument pairlist forwarding promises and missing-arg markers
        // from `caller_env` so `substitute()` and default arguments work as in GNU R.
        let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
        let mut cursor = tail;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            let forwarded = if car == ValueId::MISSING {
                ValueId::MISSING
            } else if let Some(RObject::Symbol { name, .. }) = heap.object(car) {
                let sym = *name;
                if sym == interner.intern_symbol("...") {
                    if let Some(dot_cells) = r_core::eval::dots_cells(heap, interner, caller_env) {
                        for (dcar, dtag) in dot_cells {
                            cells.push((dcar, dtag));
                        }
                    }
                    cursor = cdr;
                    continue;
                }
                match r_core::env::lookup_in_frame(heap, caller_env, sym) {
                    Some(binding) if binding.value == ValueId::MISSING => ValueId::MISSING,
                    Some(binding)
                        if matches!(heap.object(binding.value), Some(RObject::Promise { .. })) =>
                    {
                        binding.value
                    }
                    _ => heap.alloc(RObject::Promise {
                        expr: car,
                        env: caller_env,
                        value: ValueId::UNBOUND,
                    }),
                }
            } else {
                heap.alloc(RObject::Promise {
                    expr: car,
                    env: caller_env,
                    value: ValueId::UNBOUND,
                })
            };
            cells.push((forwarded, tag));
            cursor = cdr;
        }
        let mut call_args = ValueId::NIL;
        for (car, tag) in cells.into_iter().rev() {
            call_args = heap.alloc(RObject::Pairlist {
                car,
                cdr: call_args,
                tag,
            });
        }
        let roots = heap.eval.eval_roots.frame();
        roots.protect(fun_val);
        roots.protect(call_args);
        roots.protect(call);
        r_core::eval::apply_closure_dispatched(
            heap,
            interner,
            formals,
            body,
            env,
            call_args,
            target_callenv,
            fun_val,
            call,
        )?
    } else {
        eval(heap, interner, call, caller_env)?
    };
    if let Some((target_frame, _)) = target_ctx {
        return Err(RSignal::Tailcall(value, target_frame));
    }
    Ok(value)
}

/// GNU serialize.c::do_lazyLoadDBfetch. Force each argument once
/// without materializing a potentially huge compact key or compression flag.
pub(in crate::primitives) fn lazyloaddbfetch_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let mut values = [ValueId::NIL; 4];
    let mut cursor = args;
    for (i, slot) in values.iter_mut().enumerate() {
        let (expr, next, _) =
            pairlist_parts(heap, cursor).ok_or(EvalError::TypeError("wrong argument count"))?;
        if expr == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {} is empty", i + 1)).into());
        }
        *slot = roots.protect(super::forms::force_arg(heap, interner, expr, caller_env)?);
        cursor = next;
    }
    if cursor != ValueId::NIL {
        return Err(EvalError::TypeError("wrong argument count").into());
    }
    let [key, file, flag, hook] = values;
    let compressed = match heap.object(flag) {
        Some(RObject::String(v)) => v
            .first()
            .and_then(|id| interner.string_text(*id).trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or(1, |v| v as i32),
        Some(RObject::Raw(v)) => v.first().copied().map_or(1, i32::from),
        Some(RObject::Complex(v)) => v
            .first()
            .filter(|z| z.r.is_finite())
            .map_or(1, |z| z.r as i32),
        Some(obj @ RObject::Altrep(_)) => r_core::altrep::int_elt(obj, 0)
            .or_else(|| {
                r_core::altrep::real_elt(obj, 0)
                    .filter(|v| v.is_finite())
                    .map(|v| v as i32)
            })
            .unwrap_or(1),
        _ => first_as_integer(heap, flag),
    };
    let mode = match compressed {
        0 | 2 | 3 => compressed,
        _ => 1,
    };
    let Some(RObject::String(paths)) = heap.object(file) else {
        return Err(EvalError::TypeError("not a proper file name").into());
    };
    let path = paths
        .first()
        .ok_or(EvalError::TypeError("not a proper file name"))?;
    let path = interner.utf8_text(*path);
    let path = if path == "\0NA" { "NA" } else { path.as_ref() };
    let _name = heap.reserve_diagnostic(path.len())?;
    let path = path.to_owned();
    let bad_key = EvalError::TypeError("bad offset/length argument");
    if types::type_name(heap, key) != "integer" {
        return Err(bad_key.into());
    }
    let key = heap.object(key).ok_or_else(|| bad_key.clone())?;
    if r_core::altrep::vector_len(key) != Some(2) {
        return Err(bad_key.into());
    }
    let offset = r_core::altrep::int_elt(key, 0).ok_or_else(|| bad_key.clone())?;
    let length = r_core::altrep::int_elt(key, 1).ok_or_else(|| bad_key.clone())?;
    let length = u32::try_from(length)
        .map_err(|_| EvalError::TypeError("negative length vectors are not allowed"))?;
    let offset = u32::try_from(offset).map_err(|_| bad_key)?;
    crate::lazyload::fetch_record(
        heap,
        interner,
        &path,
        (offset, length),
        mode,
        hook,
        caller_env,
    )
}

pub(in crate::primitives) fn on_exit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exit-handler registration: the expression stays
    // UNEVALUATED until the enclosing frame exits. Plain on.exit
    // replaces; add=TRUE appends; after=FALSE prepends; a NULL
    // expression without add clears the handlers outright.
    let matched = r_core::prim::match_raw_args_with_warnings(
        heap,
        interner,
        args,
        caller_env,
        &["expr", "add", "after"],
    )?;
    let expr = matched[0].unwrap_or(ValueId::NIL);
    let add = if let Some(add_expr) = matched[1] {
        let v = eval(heap, interner, add_expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        logical_scalar(heap, v)
    } else {
        false
    };
    let after = if let Some(after_expr) = matched[2] {
        let v = eval(heap, interner, after_expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        logical_scalar(heap, v)
    } else {
        true
    };
    let is_null_expr = expr == ValueId::NIL || matches!(heap.object(expr), Some(RObject::Nil));
    let handlers = heap.eval.exit_handlers.entry(caller_env).or_default();
    if is_null_expr && !add {
        handlers.clear();
    } else if is_null_expr {
        // on.exit(NULL, add=TRUE) is a no-op exactly as GNU.
    } else if !add {
        handlers.clear();
        handlers.push(expr);
    } else if after {
        handlers.push(expr);
    } else {
        handlers.insert(0, expr);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn return_value_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    if let Some(rv) = heap.eval.exit_return_value {
        return Ok(rv);
    }
    Ok(operands.first().copied().unwrap_or(ValueId::NIL))
}

pub(in crate::primitives) fn sys_on_exit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 0)?;
    // GNU do_sys(case 7): `sys.on.exit()` is a closure calling
    // `.Internal(sys.on.exit())`, so the target frame is `sys.on.exit`'s
    // calling environment (`ctx.callenv`).
    let target_env = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .map(|ctx| ctx.callenv)
        .unwrap_or(caller_env);
    let Some(handlers) = heap.eval.exit_handlers.get(&target_env).cloned() else {
        return Ok(ValueId::NIL);
    };
    match handlers.as_slice() {
        [] => Ok(ValueId::NIL),
        [single] => Ok(*single),
        many => {
            let mut cdr = ValueId::NIL;
            for &expr in many.iter().rev() {
                cdr = heap.alloc(RObject::Pairlist {
                    car: expr,
                    cdr,
                    tag: ValueId::NIL,
                });
            }
            let brace_sym = interner.intern_symbol("{");
            let brace = heap.alloc(RObject::Symbol {
                name: brace_sym,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            Ok(heap.alloc(RObject::Language {
                car: brace,
                cdr,
                tag: ValueId::NIL,
            }))
        }
    }
}

pub(crate) fn build_traceback_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(ValueId, ValueId)],
) -> EvalResult {
    let mut out = ValueId::NIL;
    for &(call, srcref) in entries.iter().rev() {
        let deparsed = r_core::print::deparse(heap, interner, call);
        let lines: Vec<_> = deparsed
            .split('\n')
            .map(|line| interner.intern_string(line))
            .collect();
        let mut elem = heap.alloc(RObject::String(lines));
        if srcref != ValueId::NIL {
            elem = r_core::prim::copy_with_attrib(heap, interner, elem, "srcref", srcref)?;
        }
        out = heap.alloc(RObject::Pairlist {
            car: elem,
            cdr: out,
            tag: ValueId::NIL,
        });
    }
    Ok(out)
}

pub(in crate::primitives) fn traceback_internal_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let skip_val = match heap.object(operands[0]) {
        Some(RObject::String(_)) => {
            let value = coerce_integer(heap, interner, operands[0], caller_env)?;
            first_as_integer(heap, value) as f64
        }
        _ => first_real(heap, operands[0]).unwrap_or(f64::NAN).trunc(),
    };
    if !(0.0..=f64::from(i32::MAX)).contains(&skip_val) {
        return Err(EvalError::Condition("invalid 'skip' value".to_string()).into());
    }
    let skip = skip_val as usize;
    let entries: Vec<(ValueId, ValueId)> = heap
        .eval
        .contexts
        .iter()
        .rev()
        .filter_map(|ctx| {
            if ctx.call == ValueId::NIL {
                return None;
            }
            if let Some(RObject::Language { car, .. }) = heap.object(ctx.call)
                && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
            {
                let name = interner.symbol_name(*name);
                if name.starts_with(".rbg_") || name.starts_with(".rport") {
                    return None;
                }
            }
            Some((ctx.call, ctx.srcref))
        })
        .skip(skip)
        .collect();
    build_traceback_pairlist(heap, interner, &entries)
}
