//! Callable lookup, active-binding reads, call dispatch, error call
//! attribution, and replacement-setter evaluation.

use super::*;

/// GNU evaluates an active binding as a zero-argument call in the global
/// environment, for both symbol values and function-position lookup.
pub(crate) fn read_active_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
) -> EvalResult {
    let global = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    let invocation = heap.alloc(RObject::Language {
        car: fun,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let result = eval(heap, interner, invocation, global)?;
    force_if_promise(heap, interner, result)
}

/// GNU's `findFun` walks the enclosure chain, reading active bindings
/// and forcing promises before deciding whether to continue.
pub(crate) fn lookup_callable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    sym: SymId,
) -> Result<Option<ValueId>, RSignal> {
    let mut cursor = env;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    loop {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            return Ok(None);
        }
        let Some((binding, mut parent)) = env::lookup_step(heap, cursor, sym) else {
            return Ok(None);
        };
        if let Some(binding) = binding {
            let dynamic = binding.active
                || matches!(heap.object(binding.value), Some(RObject::Promise { .. }));
            let candidate = if dynamic {
                // The callback may detach this frame, reparent it or collect.
                let roots = heap.eval.eval_roots.frame();
                roots.protect(cursor);
                if binding.active {
                    read_active_binding(heap, interner, binding.value)?
                } else {
                    force_if_promise(heap, interner, binding.value)?
                }
            } else {
                binding.value
            };
            if matches!(
                heap.object(candidate),
                Some(RObject::Closure { .. } | RObject::Primitive(_))
            ) {
                return Ok(Some(candidate));
            }
            if dynamic {
                let Some(next) = env::enclosure_of(heap, cursor) else {
                    return Ok(None);
                };
                parent = next;
            }
        }
        cursor = parent;
        if cycle.step_is_cycle(cursor) {
            return Ok(None);
        }
    }
}

fn internal_name<'a>(heap: &Heap, interner: &'a SymbolInterner, args: ValueId) -> Option<&'a str> {
    let RObject::Pairlist { car: expr, .. } = heap.object(args)? else {
        return None;
    };
    let RObject::Language { car: head, .. } = heap.object(*expr)? else {
        return None;
    };
    let RObject::Symbol { name, .. } = heap.object(*head)? else {
        return None;
    };
    Some(interner.symbol_name(*name))
}

/// Call a resolved callee with an argument pairlist in the caller's
/// environment.
pub(crate) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    callee: ValueId,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    // Dots forwarding: a bare `...` argument splices the caller's dots
    // pairlist into the call exactly as GNU — promises carried intact so
    // downstream forcing shares the original cells.
    // Control forms and syntax-capturing primitives inspect the original
    // operands, including bare ... in an unselected branch or literal
    // name. Other specials such as switch and [ consume argument lists.
    use crate::primitive_ids as p;
    let raw_operands = matches!(
        heap.object(callee),
        Some(RObject::Primitive(
            p::DOLLAR
                | p::DOLLAR_ASSIGN
                | p::AT_OP
                | p::AT_ASSIGN
                | p::MISSING_FN
                | p::QUOTE
                | p::SUBSTITUTE_FN
                | p::EXPRESSION_FN
                | p::TILDE
                | p::FUNCTION
                | p::ASSIGN
                | p::SUPERASSIGN
                | p::BRACE
                | p::IF
                | p::WHILE
                | p::FOR
                | p::REPEAT
                | p::SHORT_AND
                | p::SHORT_OR
                | p::RETURN
        ))
    );
    let args = if !raw_operands && args_have_dots(heap, interner, args) {
        splice_dots(heap, interner, args, caller_env)
    } else {
        args
    };
    let result = match heap.object(callee) {
        Some(RObject::Primitive(id)) => {
            let id = *id;
            // Control flow is evaluator machinery, not an opaque primitive
            // activation: these forms recursively evaluate their operands
            // and must stay transparent to the loop safepoint collector.
            // The primitive registry keeps the same user-visible bindings;
            // dispatch intercepts only the implementations whose Rust-local
            // temporaries the core itself can root precisely. Interception
            // sits after the dots splice so the operand pairlist the forms
            // read is exactly the one the primitive implementations saw.
            match id {
                crate::primitive_ids::BRACE => {
                    brace_form_at(heap, interner, args, caller_env, call_expr)
                }
                crate::primitive_ids::IF => if_form(heap, interner, args, caller_env),
                crate::primitive_ids::WHILE => while_form(heap, interner, args, caller_env),
                crate::primitive_ids::REPEAT => repeat_form(heap, interner, args, caller_env),
                crate::primitive_ids::FOR => for_form(heap, interner, args, caller_env),
                // The idiomatic iteration primitive joins the transparent
                // forms: lapply's per-element applications re-enter the
                // evaluator exactly as closure invocations do, and the
                // port in crate::apply roots its accumulated results, its
                // input, and its extraction state across every safepoint
                // the element bodies can reach — the same treatment the
                // control forms received, extended to primitive-driven
                // iteration.
                crate::primitive_ids::LAPPLY => {
                    crate::apply::lapply_form(heap, interner, args, caller_env, call_expr)
                }
                // The condition forms are evaluator extents rather than
                // iteration drivers: their first operand is user code, and
                // the handler/restart registrations already live in the
                // heap's intrinsic root tables. Interception removes only
                // the opaque activation around that body evaluation; the
                // ports preserve the registry state byte-for-byte.
                crate::primitive_ids::TRYCATCH => {
                    crate::apply::trycatch_form(heap, interner, args, caller_env, call_expr)
                }
                crate::primitive_ids::WITH_CALLING_HANDLERS => {
                    crate::apply::with_calling_handlers_form(
                        heap, interner, args, caller_env, call_expr,
                    )
                }
                crate::primitive_ids::WITH_RESTARTS => {
                    crate::apply::with_restarts_form(heap, interner, args, caller_env, call_expr)
                }
                // eval's payload is likewise evaluator recursion that the
                // opaque activation would otherwise veto wholesale, and
                // substitute shares the same special-form treatment for
                // its evaluated environment operand.
                crate::primitive_ids::LOCAL_FN => {
                    crate::apply::local_form(heap, interner, args, caller_env)
                }
                crate::primitive_ids::EVAL_FN => {
                    crate::apply::eval_form(heap, interner, args, caller_env, call_expr)
                }
                crate::primitive_ids::SUBSTITUTE_FN => {
                    crate::apply::substitute_form(heap, interner, args, caller_env, call_expr)
                }
                // Assignment RHS evaluation is the other half of the
                // idiomatic chain: `x <- lapply(...)` and `x <- while(...)`
                // only stay transparent end-to-end when the assignment
                // itself is not an opaque extent. Simple-symbol targets
                // carry no evaluator-invisible state across the RHS
                // evaluation beyond what the scoped frame can root, so
                // they intercept here; replacement targets (`x[i] <- v`)
                // and quoted-string targets keep the conservative opaque
                // dispatch exactly as before.
                crate::primitive_ids::ASSIGN
                    if crate::apply::transparent_assign_target(heap, args) =>
                {
                    crate::apply::assign_form(heap, interner, args, caller_env, false)
                }
                crate::primitive_ids::SUPERASSIGN
                    if crate::apply::transparent_assign_target(heap, args) =>
                {
                    crate::apply::assign_form(heap, interner, args, caller_env, true)
                }
                _ => {
                    // The actual call rides the heap for the dispatch exactly as
                    // GNU's Rf_printcall discipline — mathlib warning attribution
                    // deparses the user's own invocation, alias head included.
                    let internal = (id == p::INTERNAL)
                        .then(|| internal_name(heap, interner, args))
                        .flatten();
                    // return only evaluates and forces its expression. The
                    // other transparent primitives guard selection or option
                    // validation themselves. Outer opaque guards still win.
                    let transparent =
                        matches!(
                            id,
                            crate::primitive_ids::SWITCH
                                | crate::primitive_ids::RETURN
                                | crate::primitive_ids::LIST
                                | crate::primitive_ids::USEMETHOD
                                | crate::primitive_ids::STANDARDGENERIC
                                | crate::primitive_ids::SERIALIZE
                                | crate::primitive_ids::DO_CALL
                                | crate::primitive_ids::LT
                                | crate::primitive_ids::LE
                                | crate::primitive_ids::GT
                                | crate::primitive_ids::GE
                                | crate::primitive_ids::EQ
                                | crate::primitive_ids::NE
                                | crate::primitive_ids::MATCH
                        ) || matches!(internal, Some("do.call" | "lapply" | "vapply" | "match"));
                    let roots = transparent.then(|| heap.eval.eval_roots.frame());
                    if let Some(roots) = &roots {
                        roots.protect_all(&[call_expr, args, caller_env]);
                    }
                    let opaque = (!transparent).then(|| heap.enter_opaque_primitive());
                    // Only internal specials evaluate raw operands in the
                    // interpreter, even inside a compiled wrapper.
                    let special = matches!(
                        internal,
                        Some(
                            "Recall"
                                | "cbind"
                                | "rbind"
                                | "withVisible"
                                | "eapply"
                                | "lapply"
                                | "vapply"
                                | "NextMethod"
                        )
                    );
                    let dispatched = heap.with_primitive_call(call_expr, |heap| {
                        if id == p::INTERNAL {
                            heap.eval.special_internal_env = special.then_some(caller_env);
                        }
                        let Some(dispatch) = heap.eval.primitive_dispatcher else {
                            return Err(RSignal::error(EvalError::TypeError(
                                "primitive dispatcher not installed",
                            )));
                        };
                        // Explicit calls use CALLSPECIAL, including aliases.
                        // In source assignments the compiler evaluates the
                        // indices before invoking the synthetic setter.
                        if matches!(id, p::SUBSET_ASSIGN | p::SUBSET2_ASSIGN)
                            && heap.eval.jit.compiled_operands()
                            && heap
                                .eval
                                .replacement_call
                                .is_none_or(|(setter, _)| setter != call_expr)
                        {
                            heap.eval.jit.execution = jit::Execution::CompiledSetter;
                            return heap.with_cleanup(
                                |heap| heap.eval.jit.execution = jit::Execution::Compiled,
                                |heap| dispatch(heap, interner, id, args, caller_env),
                            );
                        }
                        dispatch(heap, interner, id, args, caller_env)
                    });
                    drop(opaque);
                    if id == p::DOT_CALL
                        && let Err(error) = heap.check_after_dot_call()
                    {
                        Err(error.into())
                    } else {
                        dispatched
                    }
                }
            }
        }
        Some(RObject::Closure { formals, body, env }) => {
            let (formals, body, closure_env) = (*formals, *body, *env);
            apply_closure(
                heap,
                interner,
                formals,
                body,
                closure_env,
                args,
                caller_env,
                call_expr,
                callee,
                None,
            )
        }
        _ => {
            // GNU eval uses error(), so the active closure owns this error.
            // The attempted call never entered a function.
            let context = crate::apply::condition_call(heap, interner);
            set_error_call(heap, interner, context);
            Err(EvalError::NotCallable.into())
        }
    };
    if matches!(result, Err(RSignal::Error(_))) {
        if heap.conditions.error_call == ValueId::NIL {
            attribute_error_call(heap, interner, call_expr);
        }
        // Preserve the offending expression for Error in ..., but never
        // invent a closure frame for a builtin. Use the actual callee so
        // aliases and expression heads work, and shadowing remains visible.
        if heap.conditions.error_call == call_expr
            && let Some(RObject::Primitive(id)) = heap.object(callee)
            && id.is_gnu_primitive()
        {
            heap.conditions.error_before_entry = true;
        }
    }
    result
}

// The innermost visible call claims an unattributed error. Control forms
// and internal bridges leave attribution to an enclosing user call.
#[cold]
#[inline(never)]
pub(super) fn attribute_error_call(heap: &mut Heap, interner: &SymbolInterner, call: ValueId) {
    if let Some(RObject::Language { car, .. }) = heap.object(call)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        let name = interner.symbol_name(*name);
        if name.starts_with(".rbg_")
            || name.starts_with(".rport")
            || matches!(
                name,
                ".Internal"
                    | ".External"
                    | ".External2"
                    | ".External.graphics"
                    | ".C"
                    | ".Call"
                    | ".Fortran"
                    | "{"
                    | "("
                    | "if"
                    | "for"
                    | "while"
                    | "repeat"
                    | "&&"
                    | "||"
                    | "<-"
                    | "="
                    | "<<-"
                    | "function"
                    | "return"
                    | "break"
                    | "next"
            )
        {
            return;
        }
    }
    set_error_call(heap, interner, call);
}

/// Rebuild a language call with its head symbol replaced by `method_name` —
/// matching GNU's S3 method call attribution for native fast paths such as
/// `[.data.frame`, `text.default`, `seq.default`, and `merge.data.frame`.
pub fn rewrite_call_head(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    call: ValueId,
    method_name: &str,
) -> ValueId {
    let Some((cdr, tag)) = (match heap.object(call) {
        Some(RObject::Language { cdr, tag, .. }) => Some((*cdr, *tag)),
        _ => None,
    }) else {
        return call;
    };
    let sym = interner.intern_symbol(method_name);
    let head = heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: head,
        cdr,
        tag,
    })
}

/// Evaluate a synthetic replacement setter call (`fun<-`(`*tmp*`, ..., value))
/// inside complex assignment. When `setter` resolves to a primitive and fails
/// with un-dispatched `error_call == setter`, reattribute `error_call` to the
/// original `assign_call` (e.g. `dim(L0) <- c(1, NA, NA)`) BEFORE signaling
/// condition handlers so `try()`/`tryCatch()` observe GNU's `applydefine` call.
pub fn eval_replacement_setter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    setter: ValueId,
    assign_call: ValueId,
    env_id: ValueId,
) -> EvalResult {
    // A direct invocation needs the same native stack baseline as eval().
    if heap.limits.eval_depth == 0 {
        eval_entry_guard(heap)?;
    }
    let setter_is_primitive = match heap.object(setter) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => crate::env::lookup(heap, env_id, *name)
                .is_some_and(|(_, b)| matches!(heap.object(b.value), Some(RObject::Primitive(_)))),
            _ => false,
        },
        _ => false,
    };
    let eval_frame = heap.eval.eval_roots.frame();
    eval_frame.protect_all(&[setter, assign_call, env_id]);
    with_evaluation(heap, |heap| {
        let result = heap.with_replacement_call(setter, assign_call, |heap| {
            eval_node(heap, interner, setter, env_id)
        });
        if matches!(result, Err(RSignal::Error(_)))
            && setter_is_primitive
            && heap.conditions.error_call == setter
            && assign_call != ValueId::NIL
        {
            heap.conditions.error_call = assign_call;
        }
        super::node::signal_node_error(heap, interner, result, env_id)
    })
}
