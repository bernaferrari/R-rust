//! Core expression evaluation, symbol resolution, call-head lookup,
//! and call-by-need promise forcing.

use super::*;

/// Evaluate a subexpression in the current execution context. Lazy
/// arguments keep the context of their call site until they are forced.
pub fn eval(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
) -> EvalResult {
    eval_expression(
        heap,
        interner,
        expr,
        env_id,
        Origin::Source {
            compiled: heap.eval.jit.compiled_operands(),
        },
    )
}

/// Evaluate dynamically supplied source, independent of the calling code.
pub fn eval_dynamic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
) -> EvalResult {
    eval_checked(heap, interner, expr, env_id, None)
}

// The JIT dispatches some operations through ordinary evaluator code.
// Those operands retain compiled source attribution without an instruction.
enum Origin<'a> {
    Source { compiled: bool },
    Instruction(&'a jit::Instruction),
}

impl Origin<'_> {
    fn execution(&self) -> jit::Execution {
        match self {
            Self::Source { compiled: false } => jit::Execution::Interpreted,
            Self::Source { compiled: true } | Self::Instruction(_) => jit::Execution::Compiled,
        }
    }
}

// Both execution modes share depth, GC rooting, deadline and cancellation checks.
#[inline]
pub(super) fn eval_checked(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
    instruction: Option<&jit::Instruction>,
) -> EvalResult {
    let origin = instruction.map_or(Origin::Source { compiled: false }, Origin::Instruction);
    eval_expression(heap, interner, expr, env_id, origin)
}

/// GNU compiles the whole loop. A sequence or test may have no separate
/// instruction, as may the body of a loop inside a compiled closure.
pub(super) fn eval_loop_part(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
    instruction: Option<&jit::Instruction>,
) -> EvalResult {
    let compiled = heap.eval.jit.compiled_operands() || heap.eval.jit.compiles_loops();
    let origin = instruction.map_or(Origin::Source { compiled }, Origin::Instruction);
    eval_expression(heap, interner, expr, env_id, origin)
}

#[inline]
fn eval_expression(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
    origin: Origin<'_>,
) -> EvalResult {
    eval_entry_guard(heap)?;
    // Every active evaluation pair is a root exactly as GNU's RCNTXT
    // expression/environment pair is. The frame owns a clone of the heap's
    // root stack, so safe Rust can keep it open across the mutable heap
    // reborrow below; it closes on normal, error, and panic unwinding.
    let eval_frame = heap.eval.eval_roots.frame();
    eval_frame.protect(expr);
    eval_frame.protect(env_id);
    with_evaluation(heap, |heap| {
        heap.eval.jit.execution = origin.execution();
        let result = match origin {
            Origin::Instruction(code) => jit::execute(code, heap, interner, env_id),
            Origin::Source { .. } => eval_node(heap, interner, expr, env_id),
        };
        signal_node_error(heap, interner, result, env_id)
    })
}

pub(super) fn signal_node_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: EvalResult,
    env_id: ValueId,
) -> EvalResult {
    match result {
        Err(RSignal::Error(error))
            if !heap.conditions.error_signaled && crate::apply::has_condition_handlers(heap) =>
        {
            crate::apply::signal_eval_error(heap, interner, *error, env_id)
        }
        other => other,
    }
}

pub(super) fn eval_node(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
) -> EvalResult {
    if expr == ValueId::NIL {
        // The canonical NULL has no heap slot. Like the atomic
        // constants below it starts a fresh, visible evaluation.
        heap.eval.visible = true;
        return Ok(ValueId::NIL);
    }
    // GNU's golden-locked behavior exactly: a missing argument forced
    // through dots forwarding materializes as logical TRUE — the
    // regression suite's eval-etc all.equal(X, list(TRUE)) codifies it.
    if expr == ValueId::MISSING {
        return Ok(heap.alloc(RObject::Logical(vec![1])));
    }
    let body = match heap.object(expr) {
        Some(body) => body,
        None => return Err(EvalError::UnsupportedForm("dangling expression handle").into()),
    };
    match body {
        // Atomic vectors and scalars self-evaluate.
        RObject::Nil
        | RObject::Logical(_)
        | RObject::Integer(_)
        | RObject::Real(_)
        | RObject::Complex(_)
        | RObject::String(_)
        | RObject::Raw(_)
        | RObject::Primitive(_)
        | RObject::Bytecode(_)
        | RObject::External(_)
        | RObject::Altrep(_)
        | RObject::S4Object => {
            // Self-evaluating atoms are always visible — GNU's rule.
            heap.eval.visible = true;
            Ok(expr)
        }
        RObject::Symbol { name, .. } => {
            let sym = *name;
            eval_symbol(heap, interner, sym, env_id)
        }
        RObject::Promise { .. } => force_if_promise(heap, interner, expr),
        RObject::Language { car, cdr, .. } => {
            let (car, cdr) = (*car, *cdr);
            eval_language(heap, interner, car, cdr, env_id, expr)
        }
        RObject::List(_) | RObject::Expression(_) => Ok(expr),
        RObject::Pairlist { .. } | RObject::Closure { .. } | RObject::Environment { .. } => {
            // Closures and environments self-evaluate as values; pairlists
            // only appear as call structure, never as evaluable expressions.
            Ok(expr)
        }
        RObject::WeakRef { .. } => Err(EvalError::UnsupportedForm("weakref evaluation").into()),
    }
}

/// GNU getLexicalCall attributes symbol lookup failures to the frame
/// evaluating a symbol, even when another function forced the promise.
fn lexical_error_call(heap: &Heap, env_id: ValueId) -> ValueId {
    heap.eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == env_id)
        .map(|ctx| ctx.call)
        .filter(|&call| call != ValueId::NIL)
        .unwrap_or(ValueId::NO_CALL)
}

/// A directly evaluated missing operand has no formal argument name.
/// Attribute it to the lexical caller just like a missing symbol lookup.
pub fn unnamed_missing_argument(
    heap: &mut Heap,
    interner: &SymbolInterner,
    env: ValueId,
) -> RSignal {
    let call = lexical_error_call(heap, env);
    set_error_call(heap, interner, call);
    EvalError::MissingArgument(String::new()).into()
}

/// Symbol resolution exactly as the evaluator's single arm arranges —
/// outlined so the lookup and active-binding machinery's slots weigh only
/// the symbol evaluations that need them, never the dispatch frame every
/// recursion level shares.
pub(super) fn eval_symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    sym: SymId,
    env_id: ValueId,
) -> EvalResult {
    heap.eval.visible = true;
    // A DOTSXP is only consumed by argument forwarding or by forms
    // inspecting syntax. Even a bound, nonempty ... is never a value.
    if interner.is_dots(sym) {
        let context = crate::apply::condition_call(heap, interner);
        let call = if context == ValueId::NIL {
            ValueId::NO_CALL
        } else {
            context
        };
        set_error_call(heap, interner, call);
        return Err(EvalError::TypeError("'...' used in an incorrect context").into());
    }
    match env::lookup(heap, env_id, sym) {
        Some((_, binding)) => {
            // GNU eval()'s SYMSXP arm: any symbol bound directly to
            // R_MissingArg (a defaultless unsupplied formal, or a value
            // such as `x <- quote(expr=)`) is a missing-argument error;
            // a promise whose value is the missing arg is not. The
            // empty-name symbol is R_MissingArg itself in GNU.
            let is_missing_arg = binding.value == ValueId::MISSING
                || matches!(heap.object(binding.value),
                    Some(RObject::Symbol { name, .. }) if interner.is_empty_symbol(*name));
            if is_missing_arg && !binding.active {
                let call = lexical_error_call(heap, env_id);
                set_error_call(heap, interner, call);
                return Err(RSignal::from(EvalError::MissingArgument(
                    crate::diagnostic::checked_message(heap, ["", interner.symbol_name(sym), ""])?,
                )));
            }
            if binding.active {
                read_active_binding(heap, interner, binding.value)
            } else {
                force_if_promise(heap, interner, binding.value)
            }
        }
        None => {
            let label = interner.symbol_name(sym);
            // `..N` reads the Nth dots element directly — GNU's
            // positional dots access resolved at lookup time.
            if let Some(index) = parse_dotdot_index(label) {
                // GNU's ddfindInFrame behavior exactly — a non-positive
                // index, an absent dots context, and a short dots list
                // each carry their own diagnostic exactly as envir.c
                // arranges.
                if index == 0 {
                    return Err(RSignal::from(EvalError::Condition(format!(
                        "indexing '...' with non-positive index {index}"
                    ))));
                }
                let dots_sym = interner.intern_symbol("...");
                let dots_present = env::lookup(heap, env_id, dots_sym)
                    .map(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .unwrap_or(false);
                return match dots_elt(heap, interner, env_id, index) {
                    Some(value) => Ok(value),
                    None if !dots_present => Err(RSignal::from(EvalError::Condition(format!(
                        "..{index} used in an incorrect context, no ... to look in"
                    )))),
                    None => {
                        let noun = if index == 1 { "element" } else { "elements" };
                        Err(RSignal::from(EvalError::Condition(format!(
                            "the ... list contains fewer than {index} {noun}"
                        ))))
                    }
                };
            }
            let call = lexical_error_call(heap, env_id);
            set_error_call(heap, interner, call);
            Err(RSignal::from(EvalError::UnboundVariable(
                crate::diagnostic::checked_message(heap, ["", label, ""])?,
            )))
        }
    }
}

/// The failed lookup names the offending call, but execution never
/// entered it. Keep the active callers for the traceback in both the
/// interpreter and threaded code.
pub(super) fn resolve_call_head(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    sym: SymId,
    expr: ValueId,
) -> EvalResult {
    if let Some(function) = lookup_callable(heap, interner, env, sym)? {
        return Ok(function);
    }
    if heap.conditions.error_call == ValueId::NIL {
        set_error_call(heap, interner, expr);
        heap.conditions.error_before_entry = true;
    }
    let name = crate::diagnostic::checked_message(heap, ["", interner.symbol_name(sym), ""])?;
    Err(EvalError::UnboundFunction(name).into())
}

/// Language-node evaluation — the call dispatch half of the evaluator's
/// recursion, outlined exactly as the symbol arm is.
fn eval_language(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    car: ValueId,
    cdr: ValueId,
    env_id: ValueId,
    expr: ValueId,
) -> EvalResult {
    // GNU's findFun: a symbolic call head resolves through function
    // lookup, which skips non-callable bindings — a variable named
    // `names` never shadows the primitive in function position.
    let callee = match heap.object(car) {
        Some(RObject::Symbol { name, .. }) => {
            resolve_call_head(heap, interner, env_id, *name, expr)?
        }
        _ => eval(heap, interner, car, env_id)?,
    };
    call(heap, interner, callee, cdr, env_id, expr)
}

/// Force a value if it is a promise, otherwise return it unchanged.
///
/// Promise forcing caches the result in the promise's value field — the
/// heart of R's call-by-need. A promise whose value is the unbound sentinel
/// has never been forced; one mid-forcing is detected through the
/// reentrancy marker and reported as circular.
pub fn unwrap_bytecode_expr(heap: &Heap, expr: ValueId) -> ValueId {
    match heap.object(expr) {
        Some(RObject::Bytecode(chunk)) => chunk.constants.first().copied().unwrap_or(expr),
        _ => expr,
    }
}

pub fn force_if_promise(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let Some(slot) = heap.get(value) else {
        return Ok(value);
    };
    let RObject::Promise {
        expr,
        env: env_id,
        value: cached,
    } = slot.body
    else {
        return Ok(value);
    };
    let flags = slot.flags;
    if cached == ValueId::FORCING {
        // The reentrancy marker: this promise is already being forced
        // further up the stack.
        return Err(EvalError::RecursiveForcing.into());
    }
    if cached != ValueId::UNBOUND {
        return Ok(cached);
    }
    // Keep the promise and its environment alive through the retry
    // warning as well as evaluation. A handler can itself force promises,
    // invoke a restart, or reach a collection point.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    if let Some(RObject::Promise { value: cached, .. }) = heap.object_mut(value) {
        *cached = ValueId::FORCING;
    }
    // GNU marks PRSEEN = 1 (ValueId::FORCING) before emitting the warning,
    // and installs the pending-promise unwind record only after that warning
    // returns. If a warning handler jumps out (e.g. tryCatch(..., warning=)),
    // the promise intentionally remains FORCING (tested by 1235_evaluation_edges).
    if flags.promise_interrupted() {
        heap.evaluator_warning(
            interner,
            "restarting interrupted promise evaluation",
            env_id,
            ValueId::NIL,
        )?;
    }
    let result = if expr == ValueId::MISSING
        || matches!(heap.object(expr), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
    {
        Err(unnamed_missing_argument(heap, interner, env_id))
    } else if matches!(heap.object(expr), Some(RObject::Bytecode(_))) {
        crate::eval::jit::eval_bytecode(heap, interner, expr, env_id)
    } else {
        eval_expression(
            heap,
            interner,
            expr,
            env_id,
            Origin::Source {
                compiled: flags.compiled_promise(),
            },
        )
    };
    if let Some(slot) = heap.get_mut(value)
        && let RObject::Promise {
            value: cached, env, ..
        } = &mut slot.body
    {
        slot.flags.set_promise_interrupted(result.is_err());
        if let Ok(forced) = &result {
            *cached = *forced;
            // Only the expression (substitute) and cached result survive.
            *env = ValueId::NIL;
        } else {
            *cached = ValueId::UNBOUND;
        }
    }
    result
}

/// Allocate an unforced promise — what argument passing and lazy assignment
/// create.
pub fn new_promise(heap: &mut Heap, expr: ValueId, env: ValueId) -> ValueId {
    heap.alloc(RObject::Promise {
        expr,
        env,
        value: ValueId::UNBOUND,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failing_warning(
        _heap: &mut Heap,
        _interner: &mut SymbolInterner,
        _text: &str,
        _env: ValueId,
        _call: ValueId,
    ) -> Result<(), RSignal> {
        Err(EvalError::Condition("warning escalated to error".into()).into())
    }

    #[test]
    fn interrupted_promise_keeps_forcing_when_warning_errors() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        heap.eval.warning_dispatcher = Some(failing_warning);
        let expr = heap.alloc(RObject::Integer(vec![1]));
        let promise = new_promise(&mut heap, expr, ValueId::EMPTY_ENV);
        if let Some(slot) = heap.get_mut(promise) {
            slot.flags.set_promise_interrupted(true);
        }
        assert!(force_if_promise(&mut heap, &mut interner, promise).is_err());
        let slot = heap.get(promise).expect("promise remains live");
        assert!(slot.flags.promise_interrupted());
        assert!(matches!(
            slot.body,
            RObject::Promise {
                value: ValueId::FORCING,
                ..
            }
        ));
    }

    #[test]
    fn eval_depth_restores_on_panic_unwind() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let before = heap.limits.eval_depth;
        fn panicking_warning(
            _heap: &mut Heap,
            _interner: &mut SymbolInterner,
            _text: &str,
            _env: ValueId,
            _call: ValueId,
        ) -> Result<(), RSignal> {
            panic!("synthetic panic");
        }
        heap.eval.warning_dispatcher = Some(panicking_warning);
        let env_id = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let sym = interner.intern_symbol("boom");
        let expr = heap.alloc(RObject::Integer(vec![1]));
        let promise = new_promise(&mut heap, expr, env_id);
        if let Some(slot) = heap.get_mut(promise) {
            slot.flags.set_promise_interrupted(true);
        }
        env::define(&mut heap, env_id, sym, promise).unwrap();
        let sym_obj = heap.install_symbol_object(sym, ValueId::NIL, ValueId::NIL);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            eval(&mut heap, &mut interner, sym_obj, env_id)
        }));
        assert!(caught.is_err());
        assert_eq!(heap.limits.eval_depth, before);
        assert!(!heap.conditions.error_signaled);
    }
}
