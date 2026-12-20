use crate::eval::{EvalError, EvalResult, RSignal, apply_closure_public, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// Whether the transparent assignment port applies to this call: exactly
/// simple-symbol targets. Replacement targets (`x[i] <- v`, `x$name <- v`
/// desugars) carry the registry's assign_replacement temporaries
/// and quoted-string targets are vanishingly rare in iterative code — both
/// keep the conservative opaque dispatch, correct but vetoed.
pub fn transparent_assign_target(heap: &Heap, args: ValueId) -> bool {
    match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => {
            matches!(heap.object(*car), Some(RObject::Symbol { .. }))
        }
        _ => false,
    }
}

/// `<-` / `=` / `<<-` with a simple-symbol target — the evaluator-transparent
/// port of the registry's `assign_form` simple-target path, byte-exact in
/// every user-visible arrangement.
///
/// The rooting analysis is the small end of the family: across the RHS
/// evaluation — the only window user code can reach safepoints in — the
/// frame's live temporaries are the operand pairlist (protected here), the
/// caller environment (protected here), and the target symbol (a SymId —
/// no heap object at all). Once the RHS returns, the value rides a scoped
/// protect through the forcing and binding path: active-binding writes
/// wrap it into the application promise the closure machinery roots, and
/// no evaluation happens anywhere else before the define.
pub fn assign_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    super_assign: bool,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    let parts = crate::prim::raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("assignment arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        // The interception guard admits only symbol targets, so this arm
        // is unreachable in practice; the error text mirrors the registry
        // path exactly either way.
        _ => {
            return Err(EvalError::TypeError("assignment target must be a symbol").into());
        }
    };
    let value = eval(heap, interner, parts[1], caller_env)?;
    frame.protect(value);
    let value = force_if_promise(heap, interner, value)?;
    frame.protect(value);
    // Active-binding write interception — GNU fires the binding's closure
    // with the assigned value instead of replacing the binding, in both
    // the frame-local and chain-walking forms. Binding locks fire first.
    {
        let found = if super_assign {
            let search_start = crate::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
            crate::env::lookup(heap, search_start, sym)
        } else {
            crate::env::lookup_in_frame(heap, caller_env, sym).map(|b| (caller_env, b))
        };
        if let Some((_, binding)) = found {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            if binding.active {
                invoke_active_write(heap, interner, binding.value, value, caller_env)?;
                heap.eval.visible = false;
                return Ok(value);
            }
        }
    }
    if super_assign {
        // GNU's <<- discipline exactly as eval.c's applydefine: the search
        // walks the ENCLOSING environments — the current activation frame
        // never eligible, so a shadowing parameter or local binding is
        // never the rewrite target — and a fruitless search falls back to
        // defining in the global environment rather than the frame.
        let search_start = crate::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        match crate::env::assign(heap, search_start, sym, value) {
            Ok(crate::env::AssignOutcome::Assigned) => {}
            Ok(crate::env::AssignOutcome::NoExistingBinding) => {
                // GNU's fallback exactly — the binding defining in the
                // global environment exactly as the arrangement arranges,
                // the .GlobalEnv indirection resolving exactly as the
                // session bootstrap arranges.
                let global = {
                    let marker = interner.intern_symbol(".GlobalEnv");
                    match crate::env::lookup(heap, caller_env, marker) {
                        Some((_, binding)) => binding.value,
                        None => heap.packages.global_env_id.unwrap_or_else(|| {
                            // The chain terminal exactly — the deepest
                            // environment before the empty sentinel.
                            let mut cursor = caller_env;
                            let mut cycle = crate::prim::CycleGuard::new(cursor);
                            while let Some(next) = crate::env::enclosure_of(heap, cursor) {
                                if next == cursor || next.is_sentinel() || cycle.step_is_cycle(next)
                                {
                                    break;
                                }
                                cursor = next;
                            }
                            cursor
                        }),
                    }
                };
                if let Some(existing) = crate::env::lookup_in_frame(heap, global, sym) {
                    if existing.locked {
                        return Err(EvalError::Condition(
                            crate::env::EnvError::LockedBinding.message(interner.symbol_name(sym)),
                        )
                        .into());
                    }
                    if existing.active {
                        frame.protect(global);
                        frame.protect(existing.value);
                        invoke_active_write(heap, interner, existing.value, value, caller_env)?;
                        heap.eval.visible = false;
                        return Ok(value);
                    }
                }
                crate::env::define(heap, global, sym, value).map_err(|error| {
                    RSignal::error(EvalError::Condition(
                        error.message(interner.symbol_name(sym)),
                    ))
                })?;
            }
            Err(crate::env::EnvError::LockedEnvironment) => {
                return Err(EvalError::Condition(
                    "cannot add bindings to a locked environment".to_string(),
                )
                .into());
            }
            Err(crate::env::EnvError::LockedBinding) => {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            Err(crate::env::EnvError::NotAnEnvironment) => {
                return Err(EvalError::TypeError("invalid assignment environment").into());
            }
            Err(error @ crate::env::EnvError::ActiveBinding) => {
                return Err(EvalError::Condition(error.message(interner.symbol_name(sym))).into());
            }
        }
    } else {
        crate::env::define(heap, caller_env, sym, value).map_err(|error| match error {
            crate::env::EnvError::LockedEnvironment => RSignal::error(EvalError::Condition(
                "cannot add bindings to a locked environment".to_string(),
            )),
            crate::env::EnvError::LockedBinding => RSignal::error(EvalError::Condition(format!(
                "cannot change value of locked binding for '{}'",
                interner.symbol_name(sym)
            ))),
            crate::env::EnvError::NotAnEnvironment => {
                RSignal::error(EvalError::TypeError("invalid assignment environment"))
            }
            crate::env::EnvError::ActiveBinding => RSignal::error(EvalError::Condition(
                error.message(interner.symbol_name(sym)),
            )),
        })?;
    }
    // GNU's invisibility exactly as the registry's central discipline
    // arranged: assignment answers its value invisibly on every path.
    heap.eval.visible = false;
    Ok(value)
}

/// Fire an active binding's write closure with the assigned value exactly
/// as the registry's `invoke_active_write` arranges: the value rides as a
/// pre-forced promise the application machinery itself roots.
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
        Some(RObject::Closure { formals, body, env }) => {
            apply_closure_public(heap, interner, formals, body, env, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}
