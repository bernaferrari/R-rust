//! Evaluation stack/depth guards, cancellation, deadline, memory/node limits,
//! and mid-evaluation garbage-collection safepoints.

use super::*;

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
    if cfg!(miri) {
        None
    } else {
        stacker::remaining_stack()
    }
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
    let budget = if cfg!(miri) {
        heap.limits
            .eval_stack_budget
            .unwrap_or(DEFAULT_EVAL_STACK_BUDGET)
            .min(DEFAULT_EVAL_STACK_BUDGET)
    } else if heap.limits.eval_depth > 0 && heap.limits.eval_stack_base != 0 {
        effective_stack_budget(heap)
            .saturating_sub(heap.limits.eval_stack_base.abs_diff(stack_watermark()))
    } else {
        let configured = heap
            .limits
            .eval_stack_budget
            .unwrap_or(DEFAULT_EVAL_STACK_BUDGET);
        match stacker::remaining_stack() {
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
pub(super) fn eval_stack_guard(heap: &mut Heap) -> Result<(), RSignal> {
    if cfg!(miri) {
        // Miri interprets frames without a contiguous native stack, so address
        // deltas between locals are meaningless; keep explicit budget checks
        // and let `eval_depth_ceiling` enforce recursion depth.
        if EVAL_STACK_RESERVE > effective_stack_budget(heap) {
            return Err(EvalError::NodeStackOverflow.into());
        }
        return Ok(());
    }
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
    // Only remember the slot. Re-read the value at every entry and check
    // the key because options can be removed or reordered during evaluation.
    let options = &heap.eval.options;
    let index = &heap.eval.expressions_index;
    options
        .get(index.get())
        .filter(|(name, _)| name == "expressions")
        .or_else(|| {
            let pos = options.iter().position(|(name, _)| name == "expressions")?;
            index.set(pos);
            options.get(pos)
        })
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Integer(values)) => values.first().copied(),
            _ => None,
        })
        .filter(|value| *value > 0)
        .map(|value| value as usize)
        .unwrap_or(DEFAULT_EVAL_DEPTH)
}

pub(super) fn eval_depth_ceiling(heap: &Heap) -> usize {
    let requested = expressions_option_ceiling(heap);
    match heap.limits.max_eval_depth {
        0 => requested,
        host => host.min(requested),
    }
}

#[inline]
pub(super) fn eval_cancelled(heap: &Heap) -> bool {
    heap.limits
        .cancellation
        .as_ref()
        .is_some_and(|cell| cell.load(std::sync::atomic::Ordering::Relaxed))
}

#[inline]
pub(super) fn eval_deadline_exceeded(heap: &Heap) -> bool {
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

/// Both ordinary nodes and synthetic replacement setters own one level
/// of evaluation. Only a propagating R error carries a new signal flag
/// into the caller. The outermost evaluation also checks constants.
#[inline]
pub(super) fn with_evaluation(
    heap: &mut Heap,
    body: impl FnOnce(&mut Heap) -> EvalResult,
) -> EvalResult {
    let depth = heap.limits.eval_depth;
    let execution = heap.eval.jit.execution;
    let previous_signal = std::mem::take(&mut heap.conditions.error_signaled);
    heap.limits.eval_depth += 1;
    let (result, signaled) = heap.with_cleanup(
        |heap| {
            heap.limits.eval_depth = depth;
            heap.eval.jit.execution = execution;
            heap.conditions.error_signaled = depth != 0 && previous_signal;
        },
        |heap| {
            let result = body(heap);
            (result, heap.conditions.error_signaled)
        },
    );
    if depth == 0 {
        if heap.modified_constants(result.is_err()) {
            return Err(EvalError::TypeError("compiler constants were modified!").into());
        }
    } else if signaled && matches!(result, Err(RSignal::Error(_))) {
        heap.conditions.error_signaled = true;
    }
    result
}

/// Registry callers may supply a fresh argument chain with no enclosing
/// language object. Keep the operands and environment live across nested
/// evaluations, including lazy tests and loop-body collection points.
pub(super) fn control_args(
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
            if *target != ValueId::NO_TARGET {
                frame.protect(*target);
            }
        }
        Err(RSignal::Tailcall(value, target)) => {
            frame.protect(*value);
            frame.protect(*target);
        }
        Err(RSignal::RestartInvoke(invoke)) => {
            for &(value, tag) in &invoke.args {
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
pub(super) fn collect_between_statements(heap: &mut Heap) {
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
