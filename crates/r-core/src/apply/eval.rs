use crate::eval::{EvalError, EvalResult, RSignal, eval};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// Keep the local environment, expressions and suspended exit handlers
/// reachable so loops in the body can use the evaluator's GC safepoints.
pub fn local_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's base closure `local(envir = new.env(), ...)` in
    // special-form shape: the body expressions evaluate inside
    // the target environment — a fresh child of the calling
    // frame by default, the supplied envir otherwise — and the
    // last value answers with the inner visibility exactly as
    // eval does.
    let roots = heap.eval.eval_roots.frame();
    roots.protect_all(&[args, caller_env]);
    let mut target: Option<ValueId> = None;
    let mut body_exprs: Vec<ValueId> = Vec::new();
    let mut entries: Vec<(ValueId, bool)> = Vec::new();
    let mut cursor = args;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(RObject::Pairlist { car, tag, cdr }) = heap.object(cursor) {
        let tag_is_envir = if *tag == ValueId::NIL {
            false
        } else {
            matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "envir")
        };
        entries.push((*car, tag_is_envir));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
        if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            entries.truncate(unique_len);
            break;
        }
    }
    for (car, tag_is_envir) in entries {
        if tag_is_envir {
            let value = crate::eval::eval(heap, interner, car, caller_env)?;
            match heap.object(value) {
                Some(RObject::Environment { .. }) => {
                    roots.protect(value);
                    target = Some(value);
                }
                _ => {
                    return Err(EvalError::TypeError("'envir' must be an environment").into());
                }
            }
        } else {
            body_exprs.push(car);
        }
    }
    let target_env = match target {
        Some(env) => env,
        None => crate::env::new_environment(heap, caller_env),
    };
    // The evaluation has its own cleanup extent even if the caller's
    // environment is passed explicitly.
    roots.protect(target_env);
    for &expr in &body_exprs {
        roots.protect(expr);
    }
    let outer_handlers = heap.eval.exit_handlers.remove(&target_env);
    if let Some(handlers) = &outer_handlers {
        for &handler in handlers {
            roots.protect(handler);
        }
    }
    let result = body_exprs.into_iter().try_fold(ValueId::NIL, |_, expr| {
        crate::eval::eval(heap, interner, expr, target_env)
    });
    let result = crate::eval::finish_closure_activation(heap, interner, target_env, result);
    if let Some(handlers) = outer_handlers {
        heap.eval.exit_handlers.insert(target_env, handlers);
    }
    result
}

/// `eval(expr, envir, enclos)` — the evaluator-transparent port of the
/// registry implementation. The evaluated expression already reaches this
/// evaluator recursively; the port's only semantic-work beyond the registry
/// implementation is rooting the evaluated operands and the data-mask frame so
/// loop safepoints inside that recursion cannot sweep them.
pub fn eval_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    // The wrapper forces its operands in the caller. Only the second,
    // payload context owns the environment selected by envir/enclos.
    let nargs = crate::prim::raw_args(heap, args).len();
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: ValueId::NIL,
        call: call_expr,
        closure: ValueId::NIL,
        nargs,
        callenv: caller_env,
        supplied: ValueId::NIL,
        srcref: heap.eval.current_srcref,
    });
    let result = eval_extent(heap, interner, args, caller_env, &frame);
    heap.eval.contexts.pop();
    heap.eval.primitive_call = saved_call;
    result
}

/// Resolve the data mask shared by direct eval and the registry path.
/// A pairlist binds its tagged cars without forcing them. The fresh frame
/// shadows the enclosure and keeps assignments local to this evaluation.
pub fn eval_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    operands: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let Some(&source) = operands.get(1) else {
        return Ok(caller_env);
    };
    let environment = |id| {
        id == ValueId::EMPTY_ENV || matches!(heap.object(id), Some(RObject::Environment { .. }))
    };
    let enclos = match operands.get(2).copied() {
        None => caller_env,
        Some(ValueId::NIL) => heap.packages.base_env_id.unwrap_or(ValueId::EMPTY_ENV),
        Some(id) if environment(id) => id,
        // GNU passes a failed simple_as_environment result to R_typeToChar.
        Some(_) => {
            return Err(EvalError::TypeError("invalid 'enclos' argument of type 'NULL'").into());
        }
    };
    if source == ValueId::NIL {
        return Ok(enclos);
    }
    if environment(source) {
        return Ok(source);
    }
    let kind = crate::prim::type_name(heap, source);
    let invalid = || EvalError::Condition(format!("invalid 'envir' argument of type '{kind}'"));
    let pairs = match kind {
        "list" => false,
        "pairlist" => true,
        "integer" | "double" => {
            if crate::prim::vector_length(heap, source) != Some(1) {
                return Err(EvalError::TypeError("numeric 'envir' arg not of length one").into());
            }
            let value = crate::prim::first_real(heap, source).map_err(|_| invalid())?;
            if !value.is_finite() || value <= f64::from(i32::MIN) || value >= -f64::from(i32::MIN) {
                return Err(invalid().into());
            }
            // R_sysframe counts back from the eval wrapper. Zero is .GlobalEnv.
            let which = value as i32;
            let index = if which < 0 {
                heap.eval
                    .contexts
                    .len()
                    .checked_sub(which.unsigned_abs() as usize)
            } else {
                Some(which as usize)
            }
            .ok_or(EvalError::TypeError("not that many frames on the stack"))?;
            if index == 0 {
                return Ok(heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV));
            }
            let ctx = heap
                .eval
                .contexts
                .get(index - 1)
                .ok_or(EvalError::TypeError("not that many frames on the stack"))?;
            if ctx.frame != ValueId::NIL {
                return Ok(ctx.frame);
            }
            // This evaluator represents the public eval wrapper as a synthetic
            // context. Give explicit references to it a private argument frame.
            let parent = heap
                .packages
                .base_namespace_id
                .or(heap.packages.base_env_id)
                .unwrap_or(ValueId::EMPTY_ENV);
            let wrapper = crate::env::new_environment(heap, parent);
            for (name, value) in [
                ("expr", operands[0]),
                ("envir", source),
                (
                    "enclos",
                    operands
                        .get(2)
                        .copied()
                        .unwrap_or_else(|| heap.packages.base_env_id.unwrap_or(ValueId::EMPTY_ENV)),
                ),
            ] {
                crate::env::define(heap, wrapper, interner.intern_symbol(name), value)
                    .map_err(|_| EvalError::TypeError("invalid evaluation environment"))?;
            }
            return Ok(wrapper);
        }
        _ => return Err(invalid().into()),
    };
    let mask = crate::env::new_environment(heap, enclos);
    let bind = |heap: &mut Heap, sym, value| -> Result<(), EvalError> {
        // R resolves repeated tags at their first occurrence.
        if crate::env::lookup_in_frame(heap, mask, sym).is_none() {
            crate::env::define(heap, mask, sym, value)
                .map_err(|_| EvalError::TypeError("invalid evaluation environment"))?;
        }
        Ok(())
    };
    if pairs {
        let mut tail = source;
        let mut remaining = heap.live_count();
        while tail != ValueId::NIL {
            if remaining == 0 {
                return Err(EvalError::TypeError("cyclic pairlist").into());
            }
            remaining -= 1;
            let (car, cdr, tag) = crate::prim::pairlist_parts(heap, tail)
                .ok_or(EvalError::TypeError("invalid pairlist"))?;
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                let sym = *name;
                bind(heap, sym, car)?;
            }
            tail = cdr;
        }
    } else if let Some(names) = crate::attrib::get_attrib(heap, interner, source, "names") {
        let mut i = 0;
        while let (Some(RObject::String(tags)), Some(RObject::List(items))) =
            (heap.object(names), heap.object(source))
        {
            let (Some(&tag), Some(&item)) = (tags.get(i), items.get(i)) else {
                break;
            };
            let name = interner.string_text(tag);
            if !name.is_empty() {
                let owned = name.to_owned();
                let sym = interner.intern_symbol(&owned);
                bind(heap, sym, item)?;
            }
            i += 1;
        }
    }
    Ok(mask)
}

fn eval_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let operands = crate::prim::eval_args_up_to_rooted(heap, interner, args, caller_env, 3, frame)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("eval requires an expression").into());
    }
    let eval_env = eval_environment(heap, interner, &operands, caller_env)?;
    frame.protect(eval_env);
    let wrapper = *heap
        .eval
        .contexts
        .last()
        .ok_or(EvalError::TypeError("missing eval context"))?;
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: eval_env,
        ..wrapper
    });
    // do_eval uses the expression vector's own source references. The
    // original call site is rooted by the wrapper context until restoration.
    heap.eval.current_srcref = ValueId::NIL;
    let outcome = match heap.object(operands[0]) {
        Some(RObject::Bytecode(_)) => {
            crate::eval::jit::eval_bytecode(heap, interner, operands[0], eval_env)
        }
        Some(RObject::Expression(items)) => {
            // The clone is only the walking cursor: every item remains
            // reachable through operands[0], which eval_args_up_to_rooted
            // protected as soon as it was produced.
            let items = items.clone();
            let refs = crate::attrib::get_attrib_public(heap, interner, operands[0], "srcref");
            if let Some(refs) = refs {
                frame.protect(refs);
            }
            let mut res = Ok(ValueId::NIL);
            for (i, item) in items.into_iter().enumerate() {
                heap.eval.current_srcref = match refs.and_then(|id| heap.object(id)) {
                    Some(RObject::List(entries)) => entries.get(i).copied().unwrap_or(ValueId::NIL),
                    _ => ValueId::NIL,
                };
                match eval(heap, interner, item, eval_env) {
                    Ok(v) => {
                        res = Ok(v);
                    }
                    Err(sig) => {
                        res = Err(sig);
                        break;
                    }
                }
            }
            res
        }
        _ if operands[0] == ValueId::MISSING => Err(crate::eval::unnamed_missing_argument(
            heap, interner, eval_env,
        )),
        _ => eval(heap, interner, operands[0], eval_env),
    };
    heap.eval.current_srcref = wrapper.srcref;
    heap.eval.contexts.pop();
    match outcome {
        Err(RSignal::Return(value, Some(target))) if target == eval_env => Ok(value),
        other => other,
    }
}
