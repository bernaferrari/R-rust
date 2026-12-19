#![forbid(unsafe_code)]
//! The `ValueId`-native evaluator core.
//!
//! This module is the seed the evaluator migration grows into: expression
//! dispatch, symbol resolution with promise forcing, closure application
//! with lazy argument promises, and primitive dispatch. It implements GNU
//! R's core evaluation semantics — lazy arguments, promise value caching,
//! positional/named argument matching — for the subset of forms the
//! migration has reached. Everything here is safe Rust over the direct
//! heap; no legacy machinery participates.

pub mod jit;
mod match_call;
mod traceback;
pub use match_call::{MATCH_CALL_FORMALS, match_fixed_arguments, reconstruct_call};
pub use traceback::{ErrorTraceback, TraceFrame, set_error_call, set_error_call_with_frames};

use crate::env;
use crate::heap::{ContextFrame, Heap};
use crate::id::ValueId;
use crate::intern::SymId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// Evaluation failures. Variants carrying `SymId`/`&'static str` describe
/// the failure the way the GNU error surface would; the migration replaces
/// this enum with structured `RSignal` values as control flow lands.
#[derive(Debug, Clone, PartialEq)]
pub enum EvalError {
    /// GNU: "object 'x' not found".
    UnboundVariable(String),
    /// GNU: "could not find function" / object is not callable.
    NotCallable,
    /// GNU: "could not find function \"name\"" — the call-head lookup
    /// skipping non-callable bindings found nothing applicable.
    UnboundFunction(String),
    /// GNU: "missing argument" when a required formal is absent.
    MissingArgument(String),
    /// GNU's classed missing-argument error raised through `get()` —
    /// same message as ordinary forcing, with the getMissingError
    /// subclass condition introspection depends on.
    GetMissingArgument(String),
    /// A promise whose forcing recurses into itself — GNU: circularity.
    RecursiveForcing,
    NodeStackOverflow,
    ExpressionStackOverflow,
    /// The form is outside the migrated subset; shrinks to zero as the
    /// migration completes.
    UnsupportedForm(&'static str),
    /// Operand types do not support the primitive — GNU: "non-numeric
    /// argument to binary operator" and friends.
    TypeError(&'static str),
    /// A user-raised condition through `stop()` — GNU's error objects
    /// carry messages; the migration slice carries the text.
    Condition(String),
    /// An error message owning bytes that are not necessarily valid UTF-8.
    /// GNU's `%s` diagnostics can carry the offending input verbatim; this
    /// variant keeps those bytes intact until condition construction.
    ByteCondition(Vec<u8>),
}

impl EvalError {
    pub(crate) fn dynamic_capacity(&self) -> usize {
        match self {
            Self::Condition(text)
            | Self::UnboundVariable(text)
            | Self::UnboundFunction(text)
            | Self::MissingArgument(text)
            | Self::GetMissingArgument(text) => text.capacity(),
            Self::ByteCondition(bytes) => bytes.capacity(),
            Self::NotCallable
            | Self::RecursiveForcing
            | Self::NodeStackOverflow
            | Self::ExpressionStackOverflow
            | Self::UnsupportedForm(_)
            | Self::TypeError(_) => 0,
        }
    }

    pub fn stack_overflow(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::NodeStackOverflow => Some(("nodeStackOverflowError", "node stack overflow")),
            Self::ExpressionStackOverflow => Some((
                "expressionStackOverflowError",
                "evaluation nested too deeply: infinite recursion / options(expressions=)?",
            )),
            _ => None,
        }
    }
}

/// Control-flow propagation — the pure-Rust replacement for GNU's longjmp
/// context system.
///
/// `return`, `break`, and `next` are not errors: they are control flow
/// values that unwind exactly one construct (the closure body, the loop)
/// and must never be swallowed by error handling. Errors ride the same
/// channel because both unwind evaluation, which is what makes
/// `Result<ValueId, RSignal>` the single evaluation result type the plan
/// specifies — no panics, no catch_unwind.
#[derive(Debug, Clone, PartialEq)]
pub enum RSignal {
    /// `return(value)` unwinding to the target closure/eval frame (`None`
    /// means the immediately enclosing closure, e.g. `UseMethod`).
    Return(ValueId, Option<ValueId>),
    /// `Tailcall(FUN, ...)` unwinding directly to its target closure frame
    /// (bypassing `.Internal(eval())` frames, unlike `return()`).
    Tailcall(ValueId, ValueId),
    /// `break` unwinding to the innermost loop.
    Break(ValueId),
    /// `next` unwinding to the innermost loop iteration.
    Next(ValueId),
    /// GNU's built-in abort restart jumps to the session boundary.
    /// It runs cleanup but must bypass error and condition handlers.
    Abort,
    /// `q()` / `quit()` clean session termination with an exit status code.
    /// Unwinds out of evaluation and bypasses error/condition handlers.
    Quit(i32),
    /// An evaluation error condition.
    Error(EvalError),
    /// `invokeRestart` unwinding to the owning withRestarts frame — the
    /// restart identity and already-evaluated (value, argument tag) pairs.
    RestartInvoke {
        id: u64,
        args: Vec<(ValueId, ValueId)>,
    },
}

/// The single evaluation result type.
pub type EvalResult = Result<ValueId, RSignal>;

impl From<EvalError> for RSignal {
    fn from(error: EvalError) -> RSignal {
        RSignal::Error(error)
    }
}

/// The portable default evaluation stack budget in bytes — the measured
/// native-stack consumption one evaluation may use below its outermost
/// entry before the guard unwinds it. Sized so the floor of embedder
/// thread shapes (512 KiB spawnable threads) survives evaluation with the
/// entry chain and the reserve accounted: embedders on larger threads
/// raise the ceiling for capacity exactly as GNU embedders tune
/// R_CStackLimit, and the depth ceiling above remains the portable
/// capacity contract either way.
#[cfg(not(debug_assertions))]
pub const DEFAULT_EVAL_STACK_BUDGET: usize = 384 * 1024;
/// Debug frames weigh an order of magnitude more — a shallow primitive
/// chain through the base library's wide dispatcher frames measures in
/// the hundreds of KiB — so no small-thread contract can hold in this
/// profile regardless of the budget. The debug default instead gives
/// ordinary evaluation generous headroom while firing well below the
/// platform's smallest realistic thread (the 8 MiB main thread), and the
/// small-thread contract itself is a release-profile property embedders
/// calibrate with `set_eval_stack_budget` exactly as GNU embedders tune
/// R_CStackLimit for their threads.
#[cfg(debug_assertions)]
pub const DEFAULT_EVAL_STACK_BUDGET: usize = 4 * 1024 * 1024;

/// The consumption a single evaluation level can add below the deepest
/// guard check — the chain from one eval entry through call dispatch and
/// closure application down to the next entry, plus the error-unwinding
/// path itself. The guard fires early by exactly this margin so the
/// deepest legal entry can never overflow before its own check runs.
/// The reserve must price the WORST segment's irreducible frame weight,
/// not the average: checkpoint density cannot help because the frames
/// coexist simultaneously. Debug measurements across the conformance
/// corpus show primitive-heavy segments — the sort/stats internal chains
/// — holding 100-150 KiB of simultaneous frame weight per eval-to-eval
/// link, so the debug reserve carries that plus the unwinding slack;
/// release frames slim to a fraction of the debug shapes.
#[cfg(debug_assertions)]
pub const EVAL_STACK_RESERVE: usize = 384 * 1024;
/// Release frames slim to a fraction of the debug shapes, but the
/// reserve still prices three independent costs: the worst single
/// segment (release primitive chains hold single to low-double-digit
/// KiB of simultaneous frame weight), the error-unwinding path below
/// the firing checkpoint, and the platform's measurement imprecision —
/// pthread stack bounds answer in page granularity and can round past
/// the requested size by KiBs, so a smaller reserve would calibrate
/// the firing point against a wall that is not where the measurement
/// placed it.
#[cfg(not(debug_assertions))]
pub const EVAL_STACK_RESERVE: usize = 32 * 1024;

/// Sample the current native-stack watermark — the address of a frame
/// local exactly as GNU's C-stack check reads the stack pointer. Taking
/// the address forces the slot into memory, so the measurement reflects
/// true recursion consumption on every target, wasm's linear-memory
/// shadow stack included. Direction-independent: the magnitude of the
/// delta from the baseline is the consumption either way.
pub(crate) fn stack_watermark() -> usize {
    let probe = 0u8;
    &probe as *const u8 as usize
}

/// The bytes of native stack remaining below the current position on
/// this thread — the total consumption any recursion rooted here may
/// legally use before the guard page. The measurement rides stacker's
/// platform machinery — pthread bounds on unix, the NT thread
/// environment block on Windows, the linear-memory shadow stack on
/// wasm — so the ceiling prices each thread's real extent rather than
/// a profile constant: the conformance corpus on a default 2 MiB
/// spawned thread crashed beneath a 4 MiB debug budget before this
/// measurement existed. Where the platform cannot answer, the
/// embedder's configured budget is the whole contract, exactly as
/// GNU's own R_CStackLimit documentation arranges for the platforms
/// its measurement cannot read.
fn thread_stack_remaining(_probe: usize) -> Option<usize> {
    stacker::remaining_stack()
}

/// Alignment and measurement slack subtracted from the measured thread
/// remainder — the pthread bounds answer in page granularity, frame
/// pressure between the probe site and the deepest checkpoint, and the
/// unwinding margin GNU folds into its own CStackThreshold slack. Small
/// next to the reserve: the reserve already prices the worst single
/// eval-to-eval segment.
pub const EVAL_STACK_THREAD_MARGIN: usize = 8 * 1024;

/// The budget one evaluation may consume below its outermost entry —
/// the host's configured ceiling intersected with what this thread
/// physically has left. GNU's R_CStackLimit arrangement measures the
/// consumption but trusts the embedder's ulimit arithmetic for the
/// ceiling; rport measures the ceiling too, because embedder threads
/// arrive in shapes no profile constant can describe — the conformance
/// corpus on a default 2 MiB spawned thread crashed beneath a 4 MiB
/// debug budget before this measurement existed. Where the platform
/// cannot answer, the configured ceiling stands alone.
pub(crate) fn effective_stack_budget(heap: &Heap) -> usize {
    let configured = heap
        .limits
        .eval_stack_budget
        .unwrap_or(DEFAULT_EVAL_STACK_BUDGET);
    match heap.limits.eval_stack_thread_remaining {
        0 => configured,
        remaining => configured.min(remaining.saturating_sub(EVAL_STACK_THREAD_MARGIN)),
    }
}

/// Native stack left for a bounded traversal below the current call.
/// Outside evaluation a previous statement's watermark and thread bounds
/// are stale. Miri interprets frames and has no native stack to probe.
pub fn traversal_stack_remaining(heap: &Heap) -> usize {
    let budget = if heap.limits.eval_depth > 0 && heap.limits.eval_stack_base != 0 {
        effective_stack_budget(heap)
            .saturating_sub(heap.limits.eval_stack_base.abs_diff(stack_watermark()))
    } else {
        let configured = heap
            .limits
            .eval_stack_budget
            .unwrap_or(DEFAULT_EVAL_STACK_BUDGET);
        let available = if cfg!(miri) {
            None
        } else {
            stacker::remaining_stack()
        };
        match available {
            Some(bytes) => configured.min(bytes.saturating_sub(EVAL_STACK_THREAD_MARGIN)),
            None => configured.min(DEFAULT_EVAL_STACK_BUDGET),
        }
    };
    budget.saturating_sub(EVAL_STACK_RESERVE)
}

/// Measure the host thread's remaining stack into the heap — the outermost
/// checkpoint of a parse or evaluation, where the watermark baseline is
/// also set, so the measured remainder prices exactly the bytes below the
/// same origin the usage measurement reads. Zero means unmeasured: the
/// platform abstains or no outermost checkpoint has run yet.
pub(crate) fn measure_thread_stack_into(heap: &mut Heap) {
    heap.limits.eval_stack_thread_remaining =
        thread_stack_remaining(stack_watermark()).unwrap_or(0);
}

/// The measured-stack guard exactly as GNU's CStackThreshold check: the
/// evaluation's consumption below its outermost entry, bounded before the
/// host thread's guard page rather than after. GNU's exact error text —
/// deep recursion on a small thread errors here ahead of the expressions
/// ceiling precisely as GNU's own smaller-ulimit runs do.
fn eval_stack_guard(heap: &mut Heap) -> Result<(), RSignal> {
    let watermark = stack_watermark();
    if heap.limits.eval_depth == 0 {
        heap.limits.eval_stack_base = watermark;
        // Per-statement high water: the mark measures the evaluation now
        // starting, so capacity instrumentation reads one statement's
        // peak rather than the session's historical maximum.
        heap.limits.eval_stack_high_water = 0;
        // The thread's real remainder prices the ceiling this evaluation
        // may consume — measured here, at the same origin the usage
        // measurement reads, so a 2 MiB embedder thread bounds what a
        // 32 MiB test thread would survive either way.
        measure_thread_stack_into(heap);
    }
    let usage = heap.limits.eval_stack_base.abs_diff(watermark);
    if usage > heap.limits.eval_stack_high_water {
        heap.limits.eval_stack_high_water = usage;
    }
    if usage + EVAL_STACK_RESERVE > effective_stack_budget(heap) {
        return Err(EvalError::NodeStackOverflow.into());
    }
    Ok(())
}

/// Evaluate an expression in an environment.
///
/// Atomic vectors self-evaluate. Symbols resolve through the environment
/// chain, forcing promise bindings. Language nodes are calls: the operator
/// evaluates to a primitive or closure, arguments become promises bound to
/// the closure's formals, and the body evaluates in the application frame.
/// Evaluate one expression node in the given environment — the single
/// recursion point of the tree-walking evaluator. The wrapper carries the
/// depth resource limit: every recursive descent passes through here, so
/// the guard decrements exactly once per frame however the node exits.
pub fn eval(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
) -> EvalResult {
    eval_checked(heap, interner, expr, env_id, None)
}

/// GNU R's default `options(expressions=)` ceiling. This was 500 in
/// historical R releases; contemporary GNU R (including the oracle this
/// implementation tracks) defaults to 5000 and exposes the value through
/// the seeded session options.
pub const DEFAULT_EVAL_DEPTH: usize = 5000;

/// Read the user-facing expressions ceiling exactly as GNU's
/// `options(expressions=)` state, falling back to the contemporary GNU
/// default before package bootstrap seeds the option. Malformed foreign
/// state cannot lower the safety ceiling silently: it reads as the default
/// until the options primitive validates and stores a supported integer.
fn expressions_option_ceiling(heap: &Heap) -> usize {
    heap.eval
        .options
        .iter()
        .find(|(name, _)| name == "expressions")
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Integer(values)) => values.first().copied(),
            _ => None,
        })
        .filter(|value| *value > 0)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_EVAL_DEPTH)
}

fn eval_depth_ceiling(heap: &Heap) -> usize {
    let requested = expressions_option_ceiling(heap);
    match heap.limits.max_eval_depth {
        0 => requested,
        host => host.min(requested),
    }
}

#[inline]
fn eval_cancelled(heap: &Heap) -> bool {
    heap.limits
        .cancellation
        .as_ref()
        .is_some_and(|cell| cell.load(std::sync::atomic::Ordering::Relaxed))
}

#[inline]
fn eval_deadline_exceeded(heap: &Heap) -> bool {
    heap.limits
        .eval_deadline
        .is_some_and(|deadline| web_time::Instant::now() >= deadline)
}

pub(crate) fn eval_entry_guard(heap: &mut Heap) -> Result<(), RSignal> {
    // Cooperative cancellation: the host's token polls at every recursive
    // entry — a relaxed atomic load, nanoseconds against the tree walk —
    // so SIGINT unwinds long evaluation exactly as the legacy world's
    // does. The error text matches the facade's cancellation contract.
    if eval_cancelled(heap) {
        return Err(RSignal::from(EvalError::Condition(
            "operation cancelled".to_string(),
        )));
    }
    // An embedder can tighten the R expression limit. Setting a host
    // maximum must not disable a smaller options(expressions=) limit.
    if heap.limits.eval_depth >= eval_depth_ceiling(heap) {
        return Err(EvalError::ExpressionStackOverflow.into());
    }
    // GNU's measured C-stack ceiling — R_CStackLimit in shape, the host
    // thread's survival in authority. The expressions counter cannot see
    // shape-dependent frame costs (one arithmetic nesting level costs one
    // depth unit but several kilobytes of native stack), so the byte
    // measurement guards what the counter cannot.
    eval_stack_guard(heap)?;
    // The deadline shares the cancellation poll site — one cheap check
    // pair per node against the tree walk's cost.
    if eval_deadline_exceeded(heap) {
        return Err(RSignal::from(EvalError::Condition(
            "evaluation time limit exceeded".to_string(),
        )));
    }
    // The memory cap rides the same poll — payload bytes are the heap's
    // pressure measure exactly as the facade's arena accounting measures
    // the old world's occupancy.
    if let Some(cap) = heap.limits.memory_cap_bytes
        && heap.payload_bytes() > cap
    {
        return Err(RSignal::from(EvalError::Condition(
            "memory limit exceeded".to_string(),
        )));
    }
    if let Some(cap) = heap.limits.node_cap
        && heap.live_count() > cap
    {
        return Err(RSignal::from(EvalError::Condition(
            "arena node limit exceeded".to_string(),
        )));
    }
    Ok(())
}

fn finish_evaluation(heap: &mut Heap, previous_signal: bool, result: EvalResult) -> EvalResult {
    heap.conditions.error_signaled = previous_signal
        || (heap.conditions.error_signaled && matches!(result, Err(RSignal::Error(_))));
    if heap.limits.eval_depth == 1 {
        heap.conditions.error_signaled = false;
    }
    heap.limits.eval_depth -= 1;
    if heap.limits.eval_depth == 0 && heap.modified_constants(result.is_err()) {
        return Err(EvalError::TypeError("compiler constants were modified!").into());
    }
    result
}

// Both execution modes share depth, GC rooting, deadline and cancellation checks.
#[inline]
fn eval_checked(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env_id: ValueId,
    instruction: Option<&jit::Instruction>,
) -> EvalResult {
    eval_entry_guard(heap)?;
    heap.limits.eval_depth += 1;
    // Every active evaluation pair is a root exactly as GNU's RCNTXT
    // expression/environment pair is. The frame owns a clone of the heap's
    // root stack, so safe Rust can keep it open across the mutable heap
    // reborrow below; it closes on normal, error, and panic unwinding.
    let eval_frame = heap.eval.eval_roots.frame();
    eval_frame.protect_all(&[expr, env_id]);
    let previous_signal = std::mem::take(&mut heap.conditions.error_signaled);
    let result = match instruction {
        Some(code) => jit::execute(code, heap, interner, env_id),
        None => eval_node(heap, interner, expr, env_id),
    };
    let result = match result {
        Err(RSignal::Error(error))
            if !heap.conditions.error_signaled && crate::apply::has_condition_handlers(heap) =>
        {
            crate::apply::signal_eval_error(heap, interner, error, env_id)
        }
        other => other,
    };
    finish_evaluation(heap, previous_signal, result)
}

fn eval_node(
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
fn eval_symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    sym: SymId,
    env_id: ValueId,
) -> EvalResult {
    heap.eval.visible = true;
    // A DOTSXP is only consumed by argument forwarding or by forms
    // inspecting syntax. Even a bound, nonempty ... is never a value.
    if interner.symbol_name(sym) == "..." {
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
                    Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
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
                // GNU's ddfindInFrame lattice exactly — a non-positive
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
fn resolve_call_head(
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
    let (expr, env_id, cached) = match heap.object(value) {
        Some(RObject::Promise { expr, env, value }) => (*expr, *env, *value),
        _ => return Ok(value),
    };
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
    let interrupted = heap
        .get(value)
        .is_some_and(|slot| slot.flags.promise_interrupted);
    if let Some(RObject::Promise { value: cached, .. }) = heap.object_mut(value) {
        *cached = ValueId::FORCING;
    }
    // GNU marks the promise before warning, but adds it to the
    // pending-promise stack only once that warning has returned.
    if interrupted {
        heap.evaluator_warning(
            interner,
            "restarting interrupted promise evaluation",
            env_id,
            ValueId::NIL,
        )?;
    }
    let result = if matches!(heap.object(expr), Some(RObject::Bytecode(_))) {
        crate::eval::jit::eval_bytecode(heap, interner, expr, env_id)
    } else {
        eval(heap, interner, expr, env_id)
    };
    if let Some(slot) = heap.get_mut(value)
        && let RObject::Promise {
            value: cached, env, ..
        } = &mut slot.body
    {
        slot.flags.promise_interrupted = result.is_err();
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

/// Registry callers may supply a fresh argument chain with no enclosing
/// language object. Keep the operands and environment live across nested
/// evaluations, including lazy tests and loop-body collection points.
fn control_args(
    heap: &Heap,
    args: ValueId,
    caller_env: ValueId,
) -> (Vec<ValueId>, crate::roots::RootFrame) {
    let roots = heap.eval.eval_roots.frame();
    roots.protect_all(&[args, caller_env]);
    let parts = collect_pairlist(heap, args)
        .into_iter()
        .map(|(expr, _)| expr)
        .collect();
    (parts, roots)
}

/// Root every heap payload an evaluation result carries across a
/// collection point: the Ok value, a `return` unwinding payload, and a
/// restart invocation's already-evaluated argument vector, or a loop
/// jump's target environment. Error conditions hold only Rust strings.
/// Any consumer holding an `EvalResult` in a Rust local across a point
/// where collection can run — a loop safepoint or an on.exit handler
/// chain — roots through this one helper, so the coverage question has
/// exactly one answer.
pub fn protect_eval_result_payload(frame: &crate::roots::RootFrame, outcome: &EvalResult) {
    match outcome {
        Ok(value) => {
            frame.protect(*value);
        }
        Err(RSignal::Return(value, target)) => {
            frame.protect(*value);
            if let Some(t) = target {
                frame.protect(*t);
            }
        }
        Err(RSignal::Tailcall(value, target)) => {
            frame.protect(*value);
            frame.protect(*target);
        }
        Err(RSignal::RestartInvoke { args, .. }) => {
            for &(value, tag) in args {
                frame.protect(value);
                frame.protect(tag);
            }
        }
        Err(RSignal::Break(target) | RSignal::Next(target)) => {
            frame.protect(*target);
        }
        Err(RSignal::Abort | RSignal::Quit(_) | RSignal::Error(_)) => {}
    }
}

/// Run the collector at a loop-iteration boundary when allocation pressure
/// (or an explicit gc request) says a round is due. This is deliberately
/// not arbitrary mid-expression collection: the boundary is a well-defined
/// point where the core evaluator can account for every live control-flow
/// value. Opaque primitive activations veto the round because their Rust
/// locals are not individually inspectable; pressure remains latched and a
/// later transparent boundary (or the statement boundary) collects instead.
///
/// COVERAGE CONTRACT — the narrow milestone this safepoint proves:
/// collection mid-evaluation is sound exactly for *transparent* loops —
/// `while`/`repeat`/`for` bodies evaluated through the core forms below
/// (including nesting through `{`/`if`/closure bodies, which are equally
/// transparent). At the iteration boundary every live value is reachable
/// from the root authorities: the per-node eval frames (expression and
/// environment), the closure-activation frames, the control-flow payload
/// frame below, the for-loop element frame, the heap's intrinsic runtime
/// edges, and the host retained table.
///
/// Loops under a primitive's dynamic extent are NOT covered unless the
/// primitive itself is one of the evaluator-transparent forms. Assignment
/// RHS (`x <- while(...)`) and `lapply(…, function(.) while(...))` evaluate
/// through transparent ports whose iteration state rides scoped root frames
/// exactly as the loop forms' own does. The condition/eval family —
/// `tryCatch(while(...))`, `withCallingHandlers(while(...))`,
/// `withRestarts(while(...))`, and `eval(quote(while(...)))` — is likewise
/// intercepted: their bodies are evaluator recursion, and their handler,
/// restart, condition, and data-mask state rides the intrinsic heap roots
/// plus scoped frames rather than an opaque activation. Every other
/// primitive-driven iteration still evaluates loop bodies while the
/// primitive's own Rust locals are live and uninspectable, so the veto in
/// `opaque_primitive_active` holds collection off for the entire extent.
/// Pressure is latched rather than dropped: the round runs at the first
/// transparent boundary after the extent unwinds, or at the statement
/// boundary exactly as before. Widening coverage into those extents is
/// follow-up work — it requires primitive-by-primitive rooting discipline,
/// not more evaluator machinery.
pub(crate) fn maybe_collect_at_iteration_boundary(heap: &mut Heap, outcome: &EvalResult) {
    if heap.opaque_primitive_active() || !(heap.gc_pressure() || heap.arena.gc_requested) {
        return;
    }
    // Signals crossing the iteration are evaluator-owned Rust values until
    // the match below re-enters the control frame. Root their payloads for
    // the duration of the mark phase; ordinary discarded body results ride
    // the same frame, costing at most one iteration of retention.
    let signal_roots = heap.eval.eval_roots.frame();
    protect_eval_result_payload(&signal_roots, outcome);
    heap.arena.gc_requested = false;
    let empty_stack = crate::roots::RootStack::new();
    let empty_table = crate::roots::RootTable::new();
    let extra = [];
    let roots = crate::gc::RootSet {
        stack: &empty_stack,
        table: &empty_table,
        extra: &extra,
    };
    // Finalizer outcomes route into the heap-owned queue rather than
    // executing here: user code must never run inside the collector's
    // safepoint, and the statement boundary drains exactly as GNU's
    // opportune finalizer points arrange.
    let outcome = crate::gc::collect(heap, &roots);
    heap.arena
        .pending_finalizers
        .extend(outcome.pending_finalizers);
    heap.note_mid_eval_collection();
}

// A bounded session can exhaust its budget in a straight-line block
// before reaching a loop. Discarded values are dead at this boundary.
fn collect_between_statements(heap: &mut Heap) {
    if heap.opaque_primitive_active() {
        return;
    }
    if heap.statement_node_pressure() {
        heap.arena.gc_requested = true;
    }
    if heap.limits.node_cap.is_some()
        || heap.limits.memory_cap_bytes.is_some()
        || heap.arena.gctorture_gap > 0
    {
        maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
    }
}

/// `{ ... }` — sequence evaluation in the same environment, value and
/// visibility of the last expression; empty blocks yield NIL exactly as the
/// primitive implementation this core form replaces.
pub fn brace_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    brace_form_at(heap, interner, args, caller_env, ValueId::NIL)
}

fn brace_form_at(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let (parts, roots) = control_args(heap, args, caller_env);
    eval_block(
        heap,
        interner,
        call_expr,
        &parts,
        &roots,
        |heap, names, &expr| eval(heap, names, expr, caller_env),
    )
}

// A compiled block must expose the same statement locations and collection
// points as the interpreter, including on exits through condition handlers.
fn eval_block<T>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    call_expr: ValueId,
    steps: &[T],
    roots: &crate::roots::RootFrame,
    mut execute: impl FnMut(&mut Heap, &mut SymbolInterner, &T) -> EvalResult,
) -> EvalResult {
    let refs = crate::attrib::get_attrib_public(heap, interner, call_expr, "srcref");
    let previous = heap.eval.current_srcref;
    roots.protect_all(&[previous, call_expr]);
    if let Some(refs) = refs {
        roots.protect(refs);
    }
    for (idx, step) in steps.iter().enumerate() {
        if let Some(RObject::List(items)) = refs.and_then(|id| heap.object(id))
            && let Some(&sr) = items.get(idx + 1)
        {
            heap.eval.current_srcref = sr;
        }
        let result = execute(heap, interner, step);
        if result.is_err() || idx + 1 == steps.len() {
            heap.eval.current_srcref = previous;
            return result;
        }
        collect_between_statements(heap);
    }
    Ok(ValueId::NIL)
}

/// Scalar logical test for callers without a string interner.
pub fn truthy(heap: &Heap, value: ValueId) -> Result<bool, RSignal> {
    condition_truth(heap, None, value)
}

/// GNU's asLogicalNoNA tests length before coercion. Only a logical NA
/// gets the missing-value diagnostic; coercions producing NA are invalid.
fn condition_truth(
    heap: &Heap,
    interner: Option<&SymbolInterner>,
    test: ValueId,
) -> Result<bool, RSignal> {
    use crate::object::{EnvFrame, NA_INTEGER};
    const INVALID: EvalError = EvalError::TypeError("argument is not interpretable as logical");
    let zero = EvalError::TypeError("argument is of length zero");
    if matches!(test, ValueId::NIL | ValueId::EMPTY_ENV) {
        return Err(zero.into());
    }
    let object = heap.object(test).ok_or(INVALID)?;
    // Only 0, 1 or many matters. Do not traverse a long pairlist or
    // materialize an ALTREP vector just to reject a multi-element test.
    let len = match object {
        RObject::Nil => 0,
        RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. } => {
            1 + usize::from(*cdr != ValueId::NIL)
        }
        RObject::Environment { frame, .. } => match frame {
            EnvFrame::Empty => 0,
            EnvFrame::Single(_) => 1,
            EnvFrame::List(bindings) => bindings.as_slice().len(),
            EnvFrame::Hash(bindings) => bindings.entries().take(2).count(),
        },
        _ => crate::altrep::vector_len(object).unwrap_or(1),
    };
    match len {
        0 => return Err(zero.into()),
        1 => {}
        _ => return Err(EvalError::TypeError("the condition has length > 1").into()),
    }
    let object = crate::altrep::read_object(object).ok_or(INVALID)?;
    match object.as_object() {
        RObject::Logical(v) if v[0] == NA_INTEGER => {
            Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into())
        }
        RObject::Logical(v) | RObject::Integer(v) if v[0] != NA_INTEGER => Ok(v[0] != 0),
        RObject::Real(v) if !v[0].is_nan() => Ok(v[0] != 0.0),
        RObject::Complex(v) if !v[0].r.is_nan() && !v[0].i.is_nan() => {
            Ok(v[0].r != 0.0 || v[0].i != 0.0)
        }
        RObject::Raw(v) => Ok(v[0] != 0),
        RObject::String(v) => match interner.map(|names| names.string_text(v[0])) {
            Some("TRUE" | "True" | "true" | "T") => Ok(true),
            Some("FALSE" | "False" | "false" | "F") => Ok(false),
            _ => Err(INVALID.into()),
        },
        _ => Err(INVALID.into()),
    }
}

fn eval_condition(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> Result<bool, RSignal> {
    let value = eval(heap, interner, expr, caller_env)?;
    let test = force_if_promise(heap, interner, value)?;
    condition_truth(heap, Some(interner), test)
}

/// Evaluate only the chosen branch. A false test without an alternative
/// yields invisible NULL.
pub fn if_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("if arity").into());
    }
    if eval_condition(heap, interner, parts[0], caller_env)? {
        eval(heap, interner, parts[1], caller_env)
    } else if parts.len() == 3 {
        eval(heap, interner, parts[2], caller_env)
    } else {
        heap.eval.visible = false;
        Ok(ValueId::NIL)
    }
}

fn invisible_nil(heap: &mut Heap) -> ValueId {
    heap.eval.visible = false;
    ValueId::NIL
}

/// `while (test) body` with collection opportunities after each body
/// evaluation. Test and body results are dead before the safepoint; only
/// control-flow payloads crossing the iteration receive temporary roots.
pub fn while_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("while arity").into());
    }
    let code = jit::program(heap, interner, parts[1], parts[1], jit::Trigger::Loop);
    run_while(
        heap,
        interner,
        caller_env,
        parts[1],
        code.as_deref(),
        |heap, interner| eval_condition(heap, interner, parts[0], caller_env),
    )
}

// A verified bytecode loop shares the evaluator's interrupt, GC and unwind
// boundaries. The condition callback runs inside the loop control frame.
fn run_while(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    body: ValueId,
    code: Option<&jit::Instruction>,
    mut condition: impl FnMut(&mut Heap, &mut SymbolInterner) -> Result<bool, RSignal>,
) -> EvalResult {
    loop {
        // break/next in the test belong to this loop, even when another
        // loop is active in the same environment.
        heap.eval.loop_frames.push(caller_env);
        let outcome = match condition(heap, interner) {
            Ok(true) => Some(eval_checked(heap, interner, body, caller_env, code)),
            Ok(false) => None,
            Err(signal) => Some(Err(signal)),
        };
        heap.eval.loop_frames.pop();
        let Some(outcome) = outcome else {
            return Ok(invisible_nil(heap));
        };
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => return Ok(invisible_nil(heap)),
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// `repeat body` — an unconditional loop; only `break` exits.
pub fn repeat_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 1 {
        return Err(EvalError::UnsupportedForm("repeat arity").into());
    }
    let code = jit::program(heap, interner, parts[0], parts[0], jit::Trigger::Loop);
    loop {
        heap.eval.loop_frames.push(caller_env);
        let outcome = eval_checked(heap, interner, parts[0], caller_env, code.as_deref());
        heap.eval.loop_frames.pop();
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => return Ok(invisible_nil(heap)),
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// GNU's do_for factor coercion: `for` iterates a factor through
/// asCharacterFactor, binding the level labels rather than the codes.
pub(crate) fn factor_as_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    seq: ValueId,
) -> ValueId {
    let is_factor = crate::attrib::get_attrib_public(heap, interner, seq, "class")
        .map(|class| crate::attrib::string_vec(heap, interner, class))
        .is_some_and(|classes| classes.iter().any(|c| c == "factor"));
    let Some(RObject::Integer(codes)) = heap.object(seq).filter(|_| is_factor).cloned() else {
        return seq;
    };
    let levels = crate::attrib::get_attrib_public(heap, interner, seq, "levels")
        .map(|levels| crate::attrib::string_vec(heap, interner, levels))
        .unwrap_or_default();
    let na = interner.intern_string("\0NA");
    let labels = codes
        .iter()
        .map(|&code| {
            if code == crate::object::NA_INTEGER || code < 1 {
                na
            } else {
                levels
                    .get(code as usize - 1)
                    .map_or(na, |label| interner.intern_string(label))
            }
        })
        .collect();
    heap.alloc(RObject::String(labels))
}

/// Copy integer payloads before the body can change the source, boxing
/// elements on demand. Root pending reference elements across iterations.
pub fn for_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (parts, _roots) = control_args(heap, args, caller_env);
    if parts.len() != 3 {
        return Err(EvalError::UnsupportedForm("for arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        _ => return Err(EvalError::TypeError("for variable must be a symbol").into()),
    };
    let seq = eval(heap, interner, parts[1], caller_env)?;
    let seq = force_if_promise(heap, interner, seq)?;
    run_for(
        heap,
        interner,
        caller_env,
        sym,
        seq,
        (parts[2], None),
        |heap, _, element| {
            env::define(heap, caller_env, sym, element)
                .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("for define")))
        },
    )
}

fn run_for(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: SymId,
    seq: ValueId,
    (body, imported): (ValueId, Option<&jit::Instruction>),
    mut bind: impl FnMut(&mut Heap, &mut SymbolInterner, ValueId) -> Result<(), RSignal>,
) -> EvalResult {
    let seq = factor_as_character(heap, interner, seq);
    enum IterationValues {
        Integers(Vec<i32>),
        References(Vec<ValueId>),
    }
    let (elements, len, _reference_roots) = if let Some(RObject::Integer(values)) = heap.object(seq)
    {
        (
            IterationValues::Integers(values.clone()),
            values.len(),
            None,
        )
    } else {
        let elements = sequence_elements(heap, seq).inspect_err(|_| {
            // STARTFOR carries the actual loop call in its constant pool.
            if imported.is_some() {
                set_error_call(heap, interner, body);
            }
        })?;
        let roots = heap.eval.eval_roots.frame();
        for &value in &elements {
            roots.protect(value);
        }
        let len = elements.len();
        (IterationValues::References(elements), len, Some(roots))
    };
    if len == 0 || imported.is_some() {
        bind(heap, interner, ValueId::NIL)?;
    }
    let compiled = if imported.is_none() {
        jit::program(heap, interner, body, body, jit::Trigger::Loop)
    } else {
        None
    };
    let code = imported.or(compiled.as_deref());
    let mut progress = if let (Some(code), IterationValues::Integers(values)) = (code, &elements) {
        let progress = jit::run_integer_loop(code, heap, interner, caller_env, sym, values);
        if progress.completed != 0 {
            maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
        }
        progress
    } else {
        jit::IntegerLoopProgress::default()
    };
    for index in progress.completed..len {
        let element = match &elements {
            IterationValues::Integers(values) => heap.alloc(RObject::Integer(vec![values[index]])),
            IterationValues::References(values) => values[index],
        };
        bind(heap, interner, element)?;
        heap.eval.loop_frames.push(caller_env);
        let outcome = match progress.interrupt.take() {
            Some(interrupt) => Err(interrupt),
            None => eval_checked(heap, interner, body, caller_env, code),
        };
        heap.eval.loop_frames.pop();
        maybe_collect_at_iteration_boundary(heap, &outcome);
        match outcome {
            Err(RSignal::Break(target)) if target == caller_env => break,
            Err(RSignal::Next(target)) if target == caller_env => continue,
            other => {
                let _ = other?;
            }
        }
    }
    Ok(invisible_nil(heap))
}

/// Explode a vector into per-element length-one vectors — what for-loop
/// iteration binds. List elements pass through unboxed, exactly GNU.
pub fn sequence_elements(heap: &mut Heap, seq: ValueId) -> Result<Vec<ValueId>, RSignal> {
    let elements: Vec<RObject> = match heap.object(seq) {
        Some(RObject::Real(values)) => values.iter().map(|v| RObject::Real(vec![*v])).collect(),
        Some(RObject::Integer(values)) => {
            values.iter().map(|v| RObject::Integer(vec![*v])).collect()
        }
        Some(RObject::Logical(values)) => {
            values.iter().map(|v| RObject::Logical(vec![*v])).collect()
        }
        Some(RObject::String(values)) => values.iter().map(|v| RObject::String(vec![*v])).collect(),
        Some(RObject::Complex(values)) => {
            values.iter().map(|v| RObject::Complex(vec![*v])).collect()
        }
        Some(RObject::Raw(values)) => values.iter().map(|v| RObject::Raw(vec![*v])).collect(),
        Some(RObject::List(elements) | RObject::Expression(elements)) => {
            return Ok(elements.clone());
        }
        Some(RObject::Pairlist { .. }) => {
            let mut out = Vec::new();
            let mut cursor = seq;
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                let (car, cdr) = (*car, *cdr);
                // A cyclic pairlist cannot represent a finite sequence.
                if out.len() >= heap.live_count() {
                    return Err(EvalError::TypeError("invalid for() loop sequence").into());
                }
                out.push(car);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            return Ok(out);
        }
        Some(RObject::Nil) | None => return Ok(Vec::new()),
        _ => {
            return Err(EvalError::TypeError("invalid for() loop sequence").into());
        }
    };
    Ok(elements.into_iter().map(|body| heap.alloc(body)).collect())
}

/// GNU evaluates an active binding as a zero-argument call in the global
/// environment, for both symbol values and function-position lookup.
fn read_active_binding(heap: &mut Heap, interner: &mut SymbolInterner, fun: ValueId) -> EvalResult {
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
    for _ in 0..env::MAX_CHAIN_DEPTH {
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
    }
    Ok(None)
}

/// Dots forwarding exactly as GNU: a bare `...` argument splices the
/// caller's dots pairlist into the call, promises carried intact so
/// downstream forcing shares the original cells. This machinery lives
/// outside the call frame because its vectors and rebuild walk are cold —
/// almost no call sites mention `...` — and the tree-walking recursion
/// descends through the frame that would otherwise reserve their slots on
/// every level.
#[inline(never)]
fn splice_dots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> ValueId {
    let dots_sym = interner.intern_symbol("...");
    // Rebuild the chain: ordinary cells copy through, `...` cells
    // expand into the visible dots in order.
    let mut source: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..MAX_LIST_LENGTH {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                source.push((*car, *tag));
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
    let mut spliced = false;
    for (car, tag) in source {
        if matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if *name == dots_sym) {
            if let Some(cells) = dots_cells(heap, interner, caller_env) {
                for (cell_car, cell_tag) in cells {
                    expanded.push((cell_car, cell_tag));
                }
                spliced = true;
            }
        } else {
            expanded.push((car, tag));
        }
    }
    if spliced {
        let mut rebuilt = ValueId::NIL;
        for (car, tag) in expanded.iter().rev() {
            rebuilt = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: rebuilt,
                tag: *tag,
            });
        }
        rebuilt
    } else {
        args
    }
}

/// Whether this argument pairlist carries a bare `...` cell — the cheap
/// scan that keeps the splice machinery cold.
fn args_have_dots(heap: &Heap, interner: &SymbolInterner, args: ValueId) -> bool {
    let mut cursor = args;
    for _ in 0..MAX_LIST_LENGTH {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => {
                if matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
                {
                    return true;
                }
                if *cdr == ValueId::NIL {
                    return false;
                }
                cursor = *cdr;
            }
            _ => return false,
        }
    }
    false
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
                // ports preserve the registry lattice byte-for-byte.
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
                    // Replace/restore keeps nested primitive dispatches exact.
                    let saved_call = heap.eval.primitive_call;
                    heap.eval.primitive_call = call_expr;
                    let saved_special = heap.eval.special_internal_env;
                    let internal = if id == crate::primitive_ids::INTERNAL {
                        let name = internal_name(heap, interner, args);
                        // The internal specials in GNU names.c (eval code
                        // ending in 10) evaluate operands in the interpreter,
                        // even when their wrapper is compiled. Do not change
                        // the lookup mode of nested or forwarded closures.
                        heap.eval.special_internal_env = matches!(
                            name,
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
                        )
                        .then_some(caller_env);
                        name
                    } else {
                        None
                    };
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
                        roots.protect_all(&[saved_call, call_expr, args, caller_env]);
                    }
                    let opaque = (!transparent).then(|| heap.enter_opaque_primitive());
                    let dispatched = match heap.eval.primitive_dispatcher {
                        Some(dispatch) => dispatch(heap, interner, id, args, caller_env),
                        None => Err(RSignal::Error(EvalError::TypeError(
                            "primitive dispatcher not installed",
                        ))),
                    };
                    drop(opaque);
                    heap.eval.special_internal_env = saved_special;
                    heap.eval.primitive_call = saved_call;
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
fn attribute_error_call(heap: &mut Heap, interner: &SymbolInterner, call: ValueId) {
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
    let setter_is_primitive = match heap.object(setter) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => crate::env::lookup(heap, env_id, *name)
                .is_some_and(|(_, b)| matches!(heap.object(b.value), Some(RObject::Primitive(_)))),
            _ => false,
        },
        _ => false,
    };
    heap.limits.eval_depth += 1;
    let eval_frame = heap.eval.eval_roots.frame();
    eval_frame.protect_all(&[setter, assign_call, env_id]);
    let previous_signal = std::mem::take(&mut heap.conditions.error_signaled);
    let outer = heap.eval.replacement_call.replace((setter, assign_call));
    let result = eval_node(heap, interner, setter, env_id);
    heap.eval.replacement_call = outer;
    if matches!(result, Err(RSignal::Error(_)))
        && setter_is_primitive
        && heap.conditions.error_call == setter
        && assign_call != ValueId::NIL
    {
        heap.conditions.error_call = assign_call;
    }
    let result = match result {
        Err(RSignal::Error(error))
            if !heap.conditions.error_signaled && crate::apply::has_condition_handlers(heap) =>
        {
            crate::apply::signal_eval_error(heap, interner, error, env_id)
        }
        other => other,
    };
    finish_evaluation(heap, previous_signal, result)
}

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
#[allow(clippy::too_many_arguments)]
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
#[allow(clippy::too_many_arguments)]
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
fn apply_closure(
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
#[allow(clippy::too_many_arguments)]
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
    let call_srcref = heap.eval.current_srcref;
    heap.eval.contexts.push(ContextFrame {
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
        srcref: call_srcref,
    });
    // eval.c::applyClosure saves the call site in the context. A closure
    // without source must not attribute its body to that outer statement.
    heap.eval.current_srcref =
        crate::attrib::get_attrib_public(heap, interner, closure_id, "srcref")
            .unwrap_or(ValueId::NIL);
    // The closure boundary absorbs a `return` signal — exactly one frame
    // of unwinding — while break/next/errors propagate outward.
    // .addCondHands installs local handlers for this activation only.
    // Restore the previous depth before unwinding on every R signal.
    let handler_depth = heap.conditions.calling_handlers.len();
    let code = jit::program(heap, interner, closure_id, body, jit::Trigger::Closure);
    let result = eval_checked(heap, interner, body, frame, code.as_deref());
    heap.conditions.calling_handlers.truncate(handler_depth);
    let final_result = finish_closure_activation(heap, interner, frame, result);
    heap.eval.current_srcref = call_srcref;
    heap.eval.contexts.pop();
    final_result
}

fn return_value_for_frame(outcome: &EvalResult, frame: ValueId) -> Option<ValueId> {
    match outcome {
        Ok(value) => Some(*value),
        Err(RSignal::Return(value, None)) => Some(*value),
        Err(RSignal::Return(value, Some(target))) if *target == frame => Some(*value),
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
    if let Some(handlers) = heap.eval.exit_handlers.remove(&frame) {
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
        heap.eval.exiting_frames.push(frame);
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
        let mut outcome = result;
        heap.eval.exit_return_value = return_value_for_frame(&outcome, frame);
        // Visibility captured at the in-flight handler return — Some only
        // while the winning outcome is a handler-raised return, reset the
        // moment any later non-return signal supersedes it.
        let mut handler_return_visible: Option<bool> = None;
        for handler in handlers {
            let _pending = heap.hold_pending_error(&mut outcome);
            if let Err(signal) = eval(heap, interner, handler, frame) {
                // Any signal a handler raises supersedes the in-flight
                // outcome exactly as GNU's retargeting jumps: a later
                // return masks a body error, a later error masks an
                // earlier return, and the remaining handlers still run to
                // completion before the final outcome unwinds — endcontext
                // re-entering around each intermediate jump. The new
                // payload joins the rooted set before the next handler can
                // trigger a collection.
                handler_return_visible = match &signal {
                    RSignal::Return(_, None) => Some(heap.eval.visible),
                    RSignal::Return(_, Some(target)) if *target == frame => Some(heap.eval.visible),
                    RSignal::Tailcall(_, target) if *target == frame => Some(heap.eval.visible),
                    _ => None,
                };
                outcome = Err(signal);
                heap.eval.exit_return_value = return_value_for_frame(&outcome, frame);
                protect_eval_result_payload(&handler_roots, &outcome);
            }
        }
        heap.eval.exiting_frames.pop();
        heap.eval.exit_handlers.remove(&frame);
        heap.eval.exit_return_value = saved_exit_return_value;
        heap.eval.visible = handler_return_visible.unwrap_or(body_visible);
        return match outcome {
            Err(RSignal::Return(value, None)) => Ok(value),
            Err(RSignal::Return(value, Some(target))) if target == frame => Ok(value),
            Err(RSignal::Tailcall(value, target)) if target == frame => Ok(value),
            other => other,
        };
    }
    match result {
        Err(RSignal::Return(value, None)) => Ok(value),
        Err(RSignal::Return(value, Some(target))) if target == frame => Ok(value),
        Err(RSignal::Tailcall(value, target)) if target == frame => Ok(value),
        other => other,
    }
}

/// GNU match.c's argument matching and binding lattice — the fat,
/// non-recursive half of closure application. Exact tags first across
/// every non-dots formal, partial prefix matching over unmatched pre-dots
/// formals only, positional filling last; supplied arguments become
/// promises in the caller's environment, defaults promises in the
/// application frame. Returns the supplied lattice and argument count the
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
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("frame define")))?;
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
    // Collect supplied arguments: (optional name, expr) in order.
    let arg_list = collect_args(heap, args);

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
    // capture and the S3 supplied lattice exactly as GNU's single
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
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("frame define")))?;
    }

    // Dots capture: every argument matching left unconsumed joins the
    // pairlist as a promise in the caller's environment, tags preserved
    // exactly as GNU — forwarding and introspection both read this.
    if dots_position.is_some() {
        let mut dots = ValueId::NIL;
        let cells: Vec<(usize, Option<SymId>, ValueId)> = arg_list
            .iter()
            .enumerate()
            .filter(|(index, _)| used_args[*index] == 0)
            .map(|(index, (name, expr))| (index, *name, *expr))
            .collect();
        for (index, name, _) in cells.iter().rev() {
            let promise = promises[*index];
            let tag = match name {
                Some(sym) => heap.alloc(RObject::Symbol {
                    name: *sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                }),
                None => ValueId::NIL,
            };
            dots = heap.alloc(RObject::Pairlist {
                car: promise,
                cdr: dots,
                tag,
            });
        }
        if let Some(head) = heap.get_mut(dots) {
            head.flags.dots = true;
        } else {
            dots = ValueId::MISSING;
        }
        env::define(heap, frame, dots_sym, dots)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("dots define")))?;
    }

    // The supplied lattice exactly as GNU's rematching arrangement —
    // original tags and caller order over the invocation's own promises,
    // UseMethod forwarding these rather than the generic's frame.
    let mut supplied = ValueId::NIL;
    let cells = collect_pairlist(heap, args);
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
        new_promise(heap, expr, caller_env)
    }
}

/// Flatten a pairlist chain into its cells in order, each as (car, tag).
fn collect_pairlist(heap: &Heap, mut cursor: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    for _ in 0..MAX_LIST_LENGTH {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                cells.push((*car, *tag));
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    cells
}

/// Collect the formals pairlist into (name, default) pairs.
fn collect_formals(heap: &Heap, formals: ValueId) -> Vec<(SymId, ValueId)> {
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
fn collect_args(heap: &Heap, args: ValueId) -> Vec<(Option<SymId>, ValueId)> {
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

/// Defensive ceiling for chain walking — real argument and formals lists
/// are tens of cells, never thousands.
const MAX_LIST_LENGTH: usize = 100_000;

/// Parse `..N` symbol names into their 1-based dots position.
pub fn parse_dotdot_index(label: &str) -> Option<usize> {
    let digits = label.strip_prefix("..")?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Force the Nth dots element visible from an environment — the shared
/// core of `..N`, `...elt`, and forwarding exactly as GNU's promise chain.
pub fn dots_elt(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
    index: usize,
) -> Option<ValueId> {
    let dots_sym = interner.intern_symbol("...");
    let (_, binding) = env::lookup(heap, env_id, dots_sym)?;
    let mut cursor = binding.value;
    let mut position = 1usize;
    for _ in 0..MAX_LIST_LENGTH {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, .. }) => {
                if position == index {
                    return force_if_promise(heap, interner, *car).ok();
                }
                position += 1;
                if *cdr == ValueId::NIL {
                    return None;
                }
                cursor = *cdr;
            }
            _ => return None,
        }
    }
    None
}

/// Read the raw dots pairlist visible from an environment — forwarding
/// splices these cells exactly as GNU's promise-preserving expansion.
/// Non-DOTSXP values bound to `...` (e.g. `NULL`, numeric) are skipped
/// when `inherits` is true, matching GNU R 4.6+ `R_findDotsEnv` (PR#18928).
pub fn dots_cells_in(
    heap: &Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
    inherits: bool,
) -> Option<Vec<(ValueId, ValueId)>> {
    let dots_sym = interner.intern_symbol("...");
    let mut cur_env = env_id;
    for _ in 0..10_000 {
        if let Some(binding) = env::lookup_in_frame(heap, cur_env, dots_sym) {
            if binding.value == ValueId::MISSING {
                return Some(Vec::new());
            }
            if matches!(heap.object(binding.value), Some(RObject::Pairlist { .. })) {
                let mut cells = Vec::new();
                let mut cursor = binding.value;
                for _ in 0..MAX_LIST_LENGTH {
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, tag }) => {
                            cells.push((*car, *tag));
                            if *cdr == ValueId::NIL {
                                return Some(cells);
                            }
                            cursor = *cdr;
                        }
                        _ => return Some(cells),
                    }
                }
                return Some(cells);
            }
        }
        if !inherits {
            return None;
        }
        match heap.object(cur_env) {
            Some(RObject::Environment { enclos, .. }) if *enclos != ValueId::EMPTY_ENV => {
                cur_env = *enclos;
            }
            _ => return None,
        }
    }
    None
}

/// Read the raw dots pairlist visible from an environment (inheriting).
pub fn dots_cells(
    heap: &Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
) -> Option<Vec<(ValueId, ValueId)>> {
    dots_cells_in(heap, interner, env_id, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::altrep::CompactSeq;
    use crate::object::AltrepProvider;
    use std::rc::Rc;

    #[test]
    fn lookup_errors_admit_the_source_symbol_before_copying() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let label = "名".repeat(128);
        let sym = names.intern_symbol(&label);
        let env = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let denied = Err(RSignal::Error(EvalError::TypeError(
            "memory limit exceeded",
        )));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len() - 1);
        assert_eq!(eval_symbol(&mut heap, &mut names, sym, env), denied);
        assert_eq!(
            resolve_call_head(&mut heap, &mut names, env, sym, ValueId::NO_CALL),
            denied
        );
        heap.limits.memory_cap_bytes = None;
        env::define(&mut heap, env, sym, ValueId::MISSING).unwrap();
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len() - 1);
        assert_eq!(eval_symbol(&mut heap, &mut names, sym, env), denied);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len());
        assert_eq!(
            eval_symbol(&mut heap, &mut names, sym, env),
            Err(RSignal::Error(EvalError::MissingArgument(label)))
        );
    }

    #[test]
    fn expression_limit_respects_both_session_and_embedder() {
        let mut heap = Heap::new();
        let limit = heap.alloc(RObject::Integer(vec![40]));
        heap.eval.options.push(("expressions".into(), limit));
        for (host, expected) in [(0, 40), (1000, 40), (25, 25)] {
            heap.limits.max_eval_depth = host;
            assert_eq!(eval_depth_ceiling(&heap), expected);
        }
    }

    #[test]
    fn altrep_vectors_self_evaluate_like_dense_vectors() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(1, 3).expect("valid test sequence"));
        let id = heap.alloc(RObject::Altrep(provider));
        heap.eval.visible = false;

        assert_eq!(eval(&mut heap, &mut interner, id, ValueId::NIL), Ok(id));

        assert!(
            heap.eval.visible,
            "self-evaluating atoms are visible exactly as dense vectors"
        );
        assert!(
            matches!(heap.object(id), Some(RObject::Altrep(_))),
            "evaluation returns the representation object; it must not force expansion"
        );
    }
}
