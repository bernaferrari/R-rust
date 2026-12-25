//! Closure application, `on.exit` epilogues, argument matching/binding,
//! and cycle-safe pairlist collection helpers.

use super::*;

/// Apply a closure: match arguments to formals as lazy promises, then
/// evaluate the body in the application frame.
/// One closure-activation record — GNU's context-stack entry shape: the
/// application frame, the originating call expression, the closure object,
/// and the supplied-argument count nargs() reports.
///
/// Argument matching implements GNU's order — exact names first, then
/// positional — with lazy promise construction. Formals without defaults
/// and without supplied arguments bind the missing-argument sentinel.
/// Cross-module access for the apply family — primitives need closure
/// application with synthetic argument pairlists.
pub fn apply_closure_public(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    apply_closure(
        heap,
        interner,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        ValueId::NIL,
        ValueId::NIL,
        None,
    )
}

/// The same application carrying the closure's own identity into the
/// context frame exactly as GNU's closure application arranges — method
/// dispatch reading sys.function/match.arg off the context requires it.
#[allow(clippy::too_many_arguments)] // thin wrapper over apply_closure, mirroring GNU's dispatch shape
pub fn apply_closure_with_id(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
    closure_id: ValueId,
) -> EvalResult {
    apply_closure(
        heap,
        interner,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        ValueId::NIL,
        closure_id,
        None,
    )
}

/// Method-dispatch application exactly as GNU arranges — the method's
/// context carries the generic's original call so sys.call/match.call
/// inside the method reconstruct exactly as if the method had been
/// invoked in the generic's place.
#[allow(clippy::too_many_arguments)] // thin wrapper over apply_closure, mirroring GNU's dispatch shape
pub fn apply_closure_dispatched(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
    closure_id: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    apply_closure(
        heap,
        interner,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        call_expr,
        closure_id,
        None,
    )
}

/// UseMethod/NextMethod dispatch exactly as GNU arranges — the method's
/// argument promises force in the generic's frame (the caller env here)
/// while the context records the generic's own calling environment, so
/// parent.frame() inside the method answers the original caller exactly
/// as if the method had been invoked in the generic's place.
#[allow(clippy::too_many_arguments)] // thin wrapper over apply_closure, mirroring GNU's dispatch shape
pub fn apply_closure_method_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
    closure_id: ValueId,
    call_expr: ValueId,
    context_callenv: ValueId,
) -> EvalResult {
    apply_closure(
        heap,
        interner,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        call_expr,
        closure_id,
        Some(context_callenv),
    )
}

#[allow(clippy::too_many_arguments)] // algorithm-shaped signature exactly as the GNU/Fortran port arranges
pub(super) fn apply_closure(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    closure_id: ValueId,
    context_callenv: Option<ValueId>,
) -> EvalResult {
    apply_closure_with_bindings(
        heap,
        interner,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        call_expr,
        closure_id,
        context_callenv,
        &[],
    )
}

/// Activate a dispatched method with its method metadata in the same frame
/// as the matched formals, where callNextMethod and sys.frame can inspect it.
#[allow(clippy::too_many_arguments)] // mirrors GNU's closure activation context for method dispatch
pub fn apply_closure_with_bindings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    body: ValueId,
    closure_env: ValueId,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    closure_id: ValueId,
    context_callenv: Option<ValueId>,
    bindings: &[(crate::intern::SymId, ValueId)],
) -> EvalResult {
    let frame = env::new_environment(heap, closure_env);
    // A closure activation owns more state than the heap context records
    // before its body starts (and again after the context pops for on.exit):
    // the fresh frame, the incoming argument chain, and the closure pieces
    // are evaluator temporaries in Rust locals. Root the activation inputs
    // for the whole application; the frame's bindings and the context entry
    // supply the finer-grained object graph from there.
    let application_roots = heap.eval.eval_roots.frame();
    application_roots.protect_all(&[
        frame,
        formals,
        body,
        closure_env,
        args,
        caller_env,
        call_expr,
        closure_id,
    ]);

    // Partial matches may run warning handlers. The scoped roots above
    // retain the call and frame throughout argument binding. As before,
    // they run in their own frame: the recursion descends through this
    // slim activation frame alone rather than through the matching
    // machinery's vectors on every level.
    let (supplied, nargs) =
        bind_closure_arguments(heap, interner, formals, args, caller_env, frame, call_expr)
            .inspect_err(|error| {
                if matches!(error, RSignal::Error(_))
                    && heap.conditions.error_call == ValueId::NIL
                    && call_expr != ValueId::NIL
                {
                    attribute_error_call(heap, interner, call_expr);
                    heap.conditions.error_before_entry = heap.conditions.error_call == call_expr;
                }
            })?;
    for &(symbol, value) in bindings {
        let _ = env::define(heap, frame, symbol, value);
    }

    // The context entry GNU's sys.* family reads — pushed for the body
    // evaluation exactly as GNU's context stack, popped on every exit.
    let context = ContextFrame {
        frame,
        call: call_expr,
        closure: closure_id,
        nargs,
        // GNU's dispatch transparency exactly — UseMethod/NextMethod
        // invocations record the generic's own calling environment so
        // parent.frame() inside the method reads the original caller,
        // argument promises still forcing in the generic's frame.
        callenv: context_callenv.unwrap_or(caller_env),
        supplied,
        srcref: heap.eval.current_srcref,
    };
    heap.with_context(context, |heap| {
        // eval.c::applyClosure saves the call site in the context. A closure
        // without source must not attribute its body to that outer statement.
        heap.eval.current_srcref =
            crate::attrib::get_attrib(heap, interner, closure_id, "srcref").unwrap_or(ValueId::NIL);
        // The closure boundary absorbs a `return` signal — exactly one frame
        // of unwinding — while break/next/errors propagate outward.
        // .addCondHands installs local handlers for this activation only.
        // Restore the previous depth before unwinding on every R signal.
        let result = heap.with_calling_handlers(&[], |heap| {
            let code = jit::program(heap, interner, closure_id, body, jit::Trigger::Closure);
            eval_checked(heap, interner, body, frame, code.as_deref())
        });
        finish_closure_activation(heap, interner, frame, result)
    })
}

fn return_value_for_frame(outcome: &EvalResult, frame: ValueId) -> Option<ValueId> {
    match outcome {
        Ok(value) => Some(*value),
        Err(RSignal::Return(value, target))
            if *target == ValueId::NO_TARGET || *target == frame =>
        {
            Some(*value)
        }
        Err(RSignal::Tailcall(value, target)) if *target == frame => Some(*value),
        _ => None,
    }
}

/// The on.exit epilogue and return-signal absorption of a closure
/// activation — a separate frame so the handler-chain machinery's slots
/// never weigh the body evaluation's recursion path.
pub fn finish_closure_activation(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    frame: ValueId,
    result: EvalResult,
) -> EvalResult {
    // on.exit handlers fire on every exit path exactly as GNU — normal
    // completion, return, and error unwinding alike — in registration
    // order within the closure's own frame.
    let result = if let Some(handlers) = heap.eval.exit_handlers.remove(&frame) {
        // Removal from the registry is what allows the frame to finish;
        // until each handler has run, however, the not-yet-evaluated tail
        // exists only in this Rust Vec — and the body's own result sits in
        // a Rust local with no other owner once the context entry popped.
        // Handler expressions can themselves allocate inside loops, so the
        // whole tail and the result payload stay rooted across every
        // collection the handler chain can trigger, exactly as GNU's
        // R_run_onexits re-protects the remainder and the context value.
        let handler_roots = heap.eval.eval_roots.frame();
        handler_roots.protect(frame);
        for handler in &handlers {
            handler_roots.protect(*handler);
        }
        protect_eval_result_payload(&handler_roots, &result);

        // GNU's endcontext snapshots R_Visible across the handler chain and
        // restores it afterwards: the handlers evaluate for side effects
        // only, so the visibility the closure result carries is the body's
        // own — an invisible() or cat() inside a handler must never leak
        // into it. The one exception exactly as GNU's jump machinery: a
        // return() raised inside a handler replaces the outcome outright —
        // even an in-flight error — and then the result carries the
        // visibility the jump itself carried, saved at the moment the
        // return fired and preserved across the remaining handlers.
        let body_visible = heap.eval.visible;
        let saved_exit_return_value = heap.eval.exit_return_value;
        let depth = heap.eval.exiting_frames.len();
        let (outcome, handler_return_visible) = heap.with_cleanup(
            |heap| {
                heap.eval.exiting_frames.truncate(depth);
                heap.eval.exit_handlers.remove(&frame);
                heap.eval.exit_return_value = saved_exit_return_value;
                heap.eval.visible = body_visible;
            },
            |heap| {
                heap.eval.exiting_frames.push(frame);
                let mut outcome = result;
                heap.eval.exit_return_value = return_value_for_frame(&outcome, frame);
                // Visibility captured at the in-flight handler return — Some only
                // while the winning outcome is a handler-raised return, reset the
                // moment any later non-return signal supersedes it.
                let mut handler_return_visible: Option<bool> = None;
                for handler in handlers {
                    let _pending = heap.hold_pending_error(&mut outcome);
                    // on.exit stores source expressions. The caller's compiled
                    // context has already been restored when the body returns.
                    if let Err(signal) = eval_dynamic(heap, interner, handler, frame) {
                        // Any signal a handler raises supersedes the in-flight
                        // outcome exactly as GNU's retargeting jumps: a later
                        // return masks a body error, a later error masks an
                        // earlier return, and the remaining handlers still run to
                        // completion before the final outcome unwinds — endcontext
                        // re-entering around each intermediate jump. The new
                        // payload joins the rooted set before the next handler can
                        // trigger a collection.
                        handler_return_visible = match &signal {
                            RSignal::Return(_, target)
                                if *target == ValueId::NO_TARGET || *target == frame =>
                            {
                                Some(heap.eval.visible)
                            }
                            RSignal::Tailcall(_, target) if *target == frame => {
                                Some(heap.eval.visible)
                            }
                            _ => None,
                        };
                        outcome = Err(signal);
                        heap.eval.exit_return_value = return_value_for_frame(&outcome, frame);
                        protect_eval_result_payload(&handler_roots, &outcome);
                    }
                }
                (outcome, handler_return_visible)
            },
        );
        if let Some(visible) = handler_return_visible {
            heap.eval.visible = visible;
        }
        outcome
    } else {
        result
    };
    match result {
        Err(RSignal::Return(value, target)) if target == ValueId::NO_TARGET || target == frame => {
            Ok(value)
        }
        Err(RSignal::Tailcall(value, target)) if target == frame => Ok(value),
        other => other,
    }
}

/// GNU match.c's argument matching and binding logic — the fat,
/// non-recursive half of closure application. Exact tags first across
/// every non-dots formal, partial prefix matching over unmatched pre-dots
/// formals only, positional filling last; supplied arguments become
/// promises in the caller's environment, defaults promises in the
/// application frame. Returns the supplied pairlist and argument count the
/// context entry records.
#[inline(never)]
fn bind_closure_arguments(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    args: ValueId,
    caller_env: ValueId,
    frame: ValueId,
    call_expr: ValueId,
) -> Result<(ValueId, usize), RSignal> {
    // One positional actual for an ordinary unary closure has a unique
    // match. Keep the ordinary promise and caller-order context chain.
    if let Some((_, ValueId::NIL, formal)) = crate::prim::pairlist_parts(heap, formals)
        && let Some((expr, ValueId::NIL, ValueId::NIL)) = crate::prim::pairlist_parts(heap, args)
        && expr != ValueId::MISSING
        && let Some(RObject::Symbol { name, .. }) = heap.object(formal)
        && interner.symbol_name(*name) != "..."
    {
        let name = *name;
        let promise = supplied_promise(heap, expr, caller_env);
        env::define(heap, frame, name, promise)
            .map_err(|_| RSignal::error(EvalError::UnsupportedForm("frame define")))?;
        let supplied = if promise == expr {
            args
        } else {
            heap.alloc(RObject::Pairlist {
                car: promise,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            })
        };
        return Ok((supplied, 1));
    }
    // Collect formal parameters: (name, default-expr) pairs in order.
    let formal_list = collect_formals(heap, formals);
    // Walk supplied arguments once; reuse the raw cells when building the
    // S3-forwarded pairlist below.
    let cells = collect_pairlist(heap, args);
    let arg_list: Vec<(Option<SymId>, ValueId)> = cells
        .iter()
        .map(|&(expr, tag)| {
            let name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(*name),
                _ => None,
            };
            (name, expr)
        })
        .collect();

    let match_call::ArgumentMatches {
        matched,
        used_args,
        dots_position,
    } = match_call::match_arguments(
        heap,
        interner,
        &formal_list,
        &arg_list,
        caller_env,
        call_expr,
    )?;
    let dots_sym = interner.intern_symbol("...");
    // The invocation's promises exactly once per supplied argument —
    // already-promised cells ride through untouched so forwarding chains
    // never re-evaluate, the same promise serving the binding, the dots
    // capture and the S3 supplied pairlist exactly as GNU's single
    // evaluation discipline arranges.
    let promises: Vec<ValueId> = arg_list
        .iter()
        .map(|(_, expr)| supplied_promise(heap, *expr, caller_env))
        .collect();
    // Bind in declaration order. An omitted or explicitly missing actual
    // uses the default in the function's frame and still satisfies missing().
    for (position, &(name, default)) in formal_list.iter().enumerate() {
        if Some(position) == dots_position {
            continue;
        }
        let supplied = matched[position]
            .map(|index| promises[index])
            .filter(|&promise| promise != ValueId::MISSING);
        let value = supplied.unwrap_or_else(|| {
            if default == ValueId::MISSING {
                default
            } else {
                new_promise(heap, default, frame)
            }
        });
        let mut binding = crate::object::Binding::plain(value);
        binding.omitted = supplied.is_none();
        env::define_binding(heap, frame, name, binding)
            .map_err(|_| RSignal::error(EvalError::UnsupportedForm("frame define")))?;
    }

    // Dots capture: every argument matching left unconsumed joins the
    // pairlist as a promise in the caller's environment, tags preserved
    // exactly as GNU — forwarding and introspection both read this.
    if dots_position.is_some() {
        let mut dots = ValueId::NIL;
        let dot_cells: Vec<(usize, Option<SymId>, ValueId)> = arg_list
            .iter()
            .enumerate()
            .filter(|(index, _)| used_args[*index].is_unused())
            .map(|(index, (name, expr))| (index, *name, *expr))
            .collect();
        for (index, name, _) in dot_cells.iter().rev() {
            let promise = promises[*index];
            let tag = match name {
                Some(sym) => heap.install_symbol_object(*sym, ValueId::NIL, ValueId::NIL),
                None => ValueId::NIL,
            };
            dots = heap.alloc(RObject::Pairlist {
                car: promise,
                cdr: dots,
                tag,
            });
        }
        if let Some(head) = heap.get_mut(dots) {
            head.flags.set_dots(true);
        } else {
            dots = ValueId::MISSING;
        }
        env::define(heap, frame, dots_sym, dots)
            .map_err(|_| RSignal::error(EvalError::UnsupportedForm("dots define")))?;
    }

    // The supplied pairlist exactly as GNU's rematching arrangement —
    // original tags and caller order over the invocation's own promises,
    // UseMethod forwarding these rather than the generic's frame.
    let mut supplied = ValueId::NIL;
    if !cells.is_empty() {
        for ((_, tag), promise) in cells.iter().zip(promises.iter()).rev() {
            supplied = heap.alloc(RObject::Pairlist {
                car: *promise,
                cdr: supplied,
                tag: *tag,
            });
        }
    }
    Ok((supplied, arg_list.len()))
}

fn supplied_promise(heap: &mut Heap, expr: ValueId, caller_env: ValueId) -> ValueId {
    if expr == ValueId::MISSING || matches!(heap.object(expr), Some(RObject::Promise { .. })) {
        expr
    } else {
        let promise = new_promise(heap, expr, caller_env);
        if heap.eval.jit.compiled_operands()
            && let Some(slot) = heap.get_mut(promise)
        {
            slot.flags.set_compiled_promise();
        }
        promise
    }
}

/// Flatten a pairlist chain into its cells in order, each as (car, tag).
pub(super) fn collect_pairlist(heap: &Heap, mut cursor: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        cells.push((*car, *tag));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
        if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            cells.truncate(unique_len);
            break;
        }
    }
    cells
}

/// Collect the formals pairlist into (name, default) pairs.
pub(super) fn collect_formals(heap: &Heap, formals: ValueId) -> Vec<(SymId, ValueId)> {
    collect_pairlist(heap, formals)
        .into_iter()
        .filter_map(|(default, tag)| {
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                Some((*name, default))
            } else {
                None
            }
        })
        .collect()
}

/// Collect call arguments: each cell's car is the argument expression and
/// its tag, when a symbol, is the supplied argument name.
pub(super) fn collect_args(heap: &Heap, args: ValueId) -> Vec<(Option<SymId>, ValueId)> {
    collect_pairlist(heap, args)
        .into_iter()
        .map(|(expr, tag)| {
            let name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(*name),
                _ => None,
            };
            (name, expr)
        })
        .collect()
}
