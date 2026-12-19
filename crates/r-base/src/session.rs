//! The productized new-world evaluation session: parse → eval → print as
//! one self-contained pipeline with zero legacy-world involvement.
//!
//! `Session` owns the generational heap, the symbol interner, and the
//! bootstrapped global environment; `eval_script` reproduces GNU's script
//! semantics exactly — every visible top-level result auto-prints, NULL
//! never prints, deferred warnings flush after each expression's output
//! exactly as the REPL end-of-task discipline pins.

use r_core::env;
use r_core::eval::{EvalError, RSignal, eval};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::parser::{ParseError, parse_native_expressions};

/// Until the host takes the text, it may remain live across traceback
/// construction, boundary collection and finalizers.
struct ProjectedError {
    text: std::borrow::Cow<'static, str>,
    _charge: Option<r_core::heap::DiagnosticCharge>,
}

impl ProjectedError {
    fn literal(text: &'static str) -> Self {
        Self {
            text: std::borrow::Cow::Borrowed(text),
            _charge: None,
        }
    }

    fn denied(heap: &mut Heap) -> Self {
        heap.deny_uncaught_error();
        Self {
            text: std::borrow::Cow::Borrowed("Error: memory limit exceeded\n"),
            _charge: None,
        }
    }

    fn owned(text: String, charge: r_core::heap::DiagnosticCharge) -> Self {
        Self {
            text: std::borrow::Cow::Owned(text),
            _charge: Some(charge),
        }
    }
}

/// A script evaluation failure — parse errors surface upstream-rendered,
/// evaluation errors as the evaluator's structured conditions.
#[derive(Debug)]
pub enum SessionError {
    Parse(ParseError),
    Eval(RSignal),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Parse(error) => write!(f, "{error}"),
            SessionError::Eval(error) => write!(f, "{error:?}"),
        }
    }
}

// Return an admitted source buffer by move whenever possible. Only the
// formatted and escaped cases need additional storage alongside the source.
fn project_signal(
    heap: &mut Heap,
    signal: RSignal,
    source: Option<r_core::heap::DiagnosticCharge>,
) -> ProjectedError {
    use r_core::diagnostic::{
        checked_escape_diagnostic_bytes, checked_message, missing_argument, unbound_function,
        unbound_variable,
    };
    use std::borrow::Cow;
    let transfer = |text| ProjectedError {
        text: Cow::Owned(text),
        _charge: source,
    };
    let rendered = match signal {
        RSignal::Error(EvalError::Condition(text)) => return transfer(text),
        RSignal::Error(EvalError::ByteCondition(bytes)) => match String::from_utf8(bytes) {
            Ok(text) => return transfer(text),
            Err(error) => checked_escape_diagnostic_bytes(heap, error.as_bytes()),
        },
        RSignal::Error(EvalError::UnboundVariable(name)) => {
            checked_message(heap, unbound_variable(&name))
        }
        RSignal::Error(EvalError::UnboundFunction(name)) => {
            checked_message(heap, unbound_function(&name))
        }
        RSignal::Error(EvalError::MissingArgument(name) | EvalError::GetMissingArgument(name)) => {
            checked_message(heap, missing_argument(&name))
        }
        RSignal::Error(EvalError::UnsupportedForm(form)) => {
            checked_message(heap, ["unsupported form: ", form, ""])
        }
        RSignal::Error(EvalError::TypeError(text)) => return ProjectedError::literal(text),
        other => Ok(render_eval_error(&other)),
    };
    rendered
        .and_then(|text| {
            let charge = heap.reserve_diagnostic(text.capacity())?;
            Ok(ProjectedError::owned(text, charge))
        })
        .unwrap_or_else(|_| ProjectedError::literal("memory limit exceeded"))
}

#[derive(Default)]
struct FinalizerErrors {
    lines: Vec<ProjectedError>,
    storage: Option<r_core::heap::DiagnosticCharge>,
    denied: usize,
}

impl FinalizerErrors {
    // At most one error per queued finalizer. Reserve lazily, so successful
    // drains never allocate a diagnostic table. Failure cannot stop cleanup.
    fn admit_table(&mut self, heap: &mut Heap, count: usize) -> Result<(), EvalError> {
        heap.check_allocation(count, size_of::<ProjectedError>())?;
        let mut lines = Vec::new();
        lines
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        let charge = heap.reserve_diagnostic(lines.capacity() * size_of::<ProjectedError>())?;
        self.lines = lines;
        self.storage = Some(charge);
        Ok(())
    }

    fn record(&mut self, heap: &mut Heap, count: usize, signal: RSignal) {
        let mut outcome = Err(signal);
        let source = heap.hold_pending_error(&mut outcome);
        if self.denied != 0 || (self.storage.is_none() && self.admit_table(heap, count).is_err()) {
            self.denied += 1;
            return;
        }
        let message = project_signal(heap, outcome.expect_err("finalizer failed"), source);
        let line = r_core::diagnostic::checked_message(
            heap,
            ["Error in finalizer: ", &message.text, "\n"],
        )
        .and_then(|text| {
            let charge = heap.reserve_diagnostic(text.capacity())?;
            Ok(ProjectedError::owned(text, charge))
        })
        .unwrap_or_else(|_| ProjectedError::literal(Self::DENIED));
        self.lines.push(line);
    }

    const DENIED: &'static str = "Error in finalizer: memory limit exceeded\n";

    fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines
            .iter()
            .map(|line| line.text.as_ref())
            .chain(std::iter::repeat_n(Self::DENIED, self.denied))
    }
}

/// The nonfatal diagnostics one boundary finalizer drain produced. Output
/// written by the finalizers themselves stays in the heap output buffer;
/// these are the channels GNU separates from user output.
#[derive(Default)]
struct FinalizerDrain {
    errors: FinalizerErrors,
    warnings: Option<String>,
}

/// Validate the entire input before executing it. R reads keep.source
/// at each top-level boundary, including after options() in this input.
/// Only a mid-script change needs a second syntax tree. Both versions
/// stay rooted across evaluation, finalizers, and task callbacks.
struct Script<'a> {
    source: &'a str,
    initial: Vec<ValueId>,
    with_source: bool,
    alternate: Option<Vec<ValueId>>,
    roots: r_core::roots::RootFrame,
}

impl<'a> Script<'a> {
    fn keep_source(session: &mut Session) -> bool {
        crate::primitives::lookup_option(&session.heap, &mut session.interner, "keep.source")
            .is_some_and(|id| r_core::prim::logical_scalar(&session.heap, id))
    }

    fn parse(session: &mut Session, source: &str, keep: bool) -> Result<Vec<ValueId>, ParseError> {
        let heap = &mut session.heap;
        let interner = &mut session.interner;
        if !keep {
            return parse_native_expressions(source, heap, interner);
        }
        let lines = source.split('\n').map(str::to_owned).collect::<Vec<_>>();
        let file = crate::primitives::make_srcfilecopy(heap, interner, "", &lines, false, source);
        let mut parser = r_core::parser::Parser::new(source, heap, interner);
        parser.set_srcfile(file);
        parser.parse_top_level_expressions()
    }

    fn from_parsed(
        session: &mut Session,
        source: &'a str,
        initial: Vec<ValueId>,
        with_source: bool,
    ) -> Self {
        let roots = session.heap.eval.eval_roots.frame();
        for &expr in &initial {
            roots.protect(expr);
        }
        Self {
            source,
            initial,
            with_source,
            alternate: None,
            roots,
        }
    }

    fn new(session: &mut Session, source: &'a str) -> Result<Self, ParseError> {
        let with_source = Self::keep_source(session);
        let initial = Self::parse(session, source, with_source)?;
        Ok(Self::from_parsed(session, source, initial, with_source))
    }

    // The evaluator has returned. The result, saved closures and pending
    // conditions have their own roots. Only future expressions still need
    // protection from the script itself during boundary collection.
    fn finish_expression(&mut self, index: usize) {
        let expr = std::mem::replace(&mut self.initial[index], ValueId::NIL);
        self.roots.retire(index, expr);
        if let Some(alternate) = &mut self.alternate
            && let Some(slot) = alternate.get_mut(index)
        {
            let expr = std::mem::replace(slot, ValueId::NIL);
            self.roots.retire(self.initial.len() + index, expr);
        }
    }

    fn expression(&mut self, session: &mut Session, index: usize) -> Result<ValueId, ParseError> {
        if Self::keep_source(session) == self.with_source {
            return Ok(self.initial[index]);
        }
        if self.alternate.is_none() {
            // Literal diagnostics were scheduled by the initial parse.
            let pending = std::mem::take(&mut session.heap.conditions.parse_warning_schedule);
            let parsed = Self::parse(session, self.source, !self.with_source);
            session.heap.conditions.parse_warning_schedule = pending;
            let mut alternate = parsed?;
            let consumed = index.min(alternate.len());
            alternate[..consumed].fill(ValueId::NIL);
            for &expr in &alternate {
                self.roots.protect(expr);
            }
            self.alternate = Some(alternate);
        }
        self.alternate
            .as_ref()
            .and_then(|exprs| exprs.get(index))
            .copied()
            .ok_or_else(|| ParseError("inconsistent source expression spans".to_string(), None))
    }
}

/// The new-world interpreter session — the unit of runtime embedding the
/// host facade migrates onto.
#[non_exhaustive]
pub struct Session {
    pub heap: r_core::heap::Runtime,
    pub interner: SymbolInterner,
    /// The user workspace — evaluation environment for every top-level
    /// expression, enclosed by the primitive-carrying base environment.
    pub global_env: ValueId,
    /// Exit status captured when `q()` / `quit()` terminated evaluation.
    last_quit_status: Option<i32>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

// Trusted startup sources need the same stack for installation and for
// independent namespace verification. Leave user evaluation limits intact.
fn with_bootstrap_stack<T>(run: impl FnOnce() -> T) -> T {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const STACK: usize = r_core::eval::DEFAULT_EVAL_STACK_BUDGET * 2;
        stacker::maybe_grow(STACK / 2, STACK, run)
    }
    #[cfg(target_arch = "wasm32")]
    run()
}

impl Session {
    pub fn new() -> Self {
        let mut heap = Heap::new();
        // The dispatch inversion exactly as the DAG requires: eval in
        // r-core applies primitives without a static reference upward.
        r_core::eval::jit::install_base_dispatch(&mut heap, crate::primitives::call_primitive);
        heap.eval.warning_dispatcher = Some(crate::primitives::signal_warning_with_call);
        heap.eval.primitive_lookup = Some(crate::primitives::primitive_id_for_name);
        let mut interner = SymbolInterner::new();
        let global_env = with_bootstrap_stack(|| bootstrap_env(&mut heap, &mut interner));
        let mut session = Self {
            heap,
            interner,
            global_env,
            last_quit_status: None,
        };
        // Bootstrap evaluates the bundled R sources outside the normal
        // statement boundary. Reclaim their temporary allocations before
        // the first user request inherits the configured arena limits.
        session.heap.arena.gc_requested = true;
        session
            .boundary_maintenance(ValueId::NIL, &[])
            .expect("bootstrap runs without resource limits");
        session
    }

    /// Grant process access to this trusted native script session.
    /// A virtual filesystem or host path policy still forbids access.
    pub fn enable_host_process_capabilities(&mut self) {
        self.heap.io.enable_host_process_capabilities();
    }

    /// Consume the exit status recorded by `q()` / `quit()`, if any.
    pub fn take_quit_status(&mut self) -> Option<i32> {
        self.last_quit_status.take()
    }

    /// Boundary maintenance after one top-level expression — the safe
    /// point where no evaluator locals exist, so the root set is exactly
    /// the session's reachable state. Collection runs when pressured or
    /// whenever admission caps are configured; the sticky budget flags
    /// then decide whether the expression answered over budget. The
    /// flags clear here so one transgression poisons exactly one
    /// expression, never the session.
    fn boundary_maintenance(&mut self, value: ValueId, pending: &[ValueId]) -> Result<(), String> {
        // An error that reached the top level leaves no raising call
        // behind — the channel belongs to the error in flight only.
        self.heap.conditions.error_call = r_core::id::ValueId::NIL;
        self.heap.conditions.error_traceback = Default::default();
        self.heap.conditions.error_before_entry = false;
        let pressured = self.heap.gc_pressure() || self.heap.arena.gc_requested;
        self.heap.arena.gc_requested = false;
        let capped =
            self.heap.limits.memory_cap_bytes.is_some() || self.heap.limits.node_cap.is_some();
        let memory_tripped = self.heap.limits.memory_cap_tripped;
        let nodes_tripped = self.heap.limits.node_cap_tripped;
        self.heap.limits.memory_cap_tripped = false;
        self.heap.limits.node_cap_tripped = false;
        if pressured || capped {
            let mut extra: Vec<ValueId> = Vec::new();
            extra.push(self.global_env);
            // The value roots only when it survives — a budget-tripped
            // expression discards its result, and rooting it here would
            // defeat the very reclaim recovery depends on.
            if !memory_tripped && !nodes_tripped {
                extra.push(value);
            }
            // Parsed-but-unevaluated expressions are live roots held in
            // the caller's Rust local — invisible to the collector, so
            // the boundary must preserve them explicitly or the rest of
            // the script is freed mid-evaluation.
            extra.extend(pending.iter().copied());
            let stack = r_core::roots::RootStack::new();
            let table = r_core::roots::RootTable::default();
            let roots = r_core::gc::RootSet {
                stack: &stack,
                table: &table,
                extra: &extra,
            };
            let outcome = r_core::gc::collect(&mut self.heap, &roots);
            self.heap
                .arena
                .pending_finalizers
                .extend(outcome.pending_finalizers);
        }
        if memory_tripped {
            return Err("memory limit exceeded".to_string());
        }
        if nodes_tripped {
            return Err("arena node limit exceeded".to_string());
        }
        Ok(())
    }

    /// Drain the heap-owned finalizer queue at a statement boundary. The
    /// collector only discovers and queues these entries; user code runs
    /// here, never inside mark/sweep. Every queued closure and key is
    /// rooted for the whole drain so a collection triggered by an earlier
    /// finalizer cannot sweep a later finalizer's argument. Weakref fields
    /// are cleared before invocation exactly as GNU arranges, making the
    /// exactly-once guarantee independent of errors or resurrection.
    fn drain_pending_finalizers(&mut self, mut shutdown: Option<&mut FullEval>) -> FinalizerDrain {
        if self.heap.arena.pending_finalizers.is_empty() {
            return FinalizerDrain::default();
        }
        let queued = std::mem::take(&mut self.heap.arena.pending_finalizers);
        let mut records = Vec::new();
        for (weakref, finalizer) in queued {
            let key = match self.heap.object(weakref) {
                Some(r_core::object::RObject::WeakRef { key, .. }) => *key,
                _ => ValueId::NIL,
            };
            // Snapshot and disarm every queued weakref before the first
            // invocation. Otherwise an allocating finalizer could collect
            // mid-drain, rediscover a later dead key, and queue a duplicate
            // while that entry is still only a Rust local here.
            if let Some(r_core::object::RObject::WeakRef {
                key: weakref_key,
                value,
                finalizer: weakref_finalizer,
                ..
            }) = self.heap.object_mut(weakref)
            {
                *weakref_key = ValueId::NIL;
                *value = ValueId::NIL;
                *weakref_finalizer = ValueId::NIL;
            }
            self.heap.release_weakref_registration(weakref);
            records.push((weakref, finalizer, key));
        }

        let drain_roots = self.heap.eval.eval_roots.frame();
        for (weakref, finalizer, key) in &records {
            drain_roots.protect(*weakref);
            drain_roots.protect(*finalizer);
            drain_roots.protect(*key);
        }

        let mut errors = FinalizerErrors::default();
        let count = records.len();
        for (_weakref, finalizer, key) in records {
            let closure = match self.heap.object(finalizer) {
                Some(r_core::object::RObject::Closure { formals, body, env }) => {
                    (*formals, *body, *env)
                }
                _ => continue,
            };
            // GNU invokes the finalizer as `f(key)` in the global
            // environment. The pairlist carries the key as an unevaluated
            // argument expression; environments self-evaluate, so ordinary
            // promise discipline passes the object itself without a second
            // evaluation channel.
            let args = self.heap.alloc(r_core::object::RObject::Pairlist {
                car: key,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            drain_roots.protect(args);
            let result = if shutdown.is_some() {
                // R invokes the closure itself as the head of an anonymous
                // call. Keeping that call also gives sys.call() and the
                // normal error composer the actual callback signature.
                let call = drain_roots.protect(self.heap.alloc(RObject::Language {
                    car: finalizer,
                    cdr: args,
                    tag: ValueId::NIL,
                }));
                eval(&mut self.heap, &mut self.interner, call, self.global_env)
            } else {
                r_core::eval::apply_closure_public(
                    &mut self.heap,
                    &mut self.interner,
                    closure.0,
                    closure.1,
                    closure.2,
                    args,
                    self.global_env,
                )
            };
            if let Err(signal) = result {
                if let Some(full) = shutdown.as_deref_mut() {
                    // A contained error precedes the next callback's output.
                    // No further user code runs until its bytes are delivered.
                    let (signal, _charge) = self.hold_uncaught(signal);
                    let diagnostic = self.compose_uncaught_error(&signal);
                    append_capture_to_full(full, self.take_output_capture());
                    full.append_diagnostic(&diagnostic.text, &mut self.heap.io);
                    if let Some(warnings) = self.take_finalizer_warnings() {
                        full.append_diagnostic("In addition: ", &mut self.heap.io);
                        full.append_diagnostic(&warnings, &mut self.heap.io);
                    }
                } else {
                    errors.record(&mut self.heap, count, signal);
                }
                self.heap.conditions.error_call = ValueId::NIL;
                self.heap.conditions.error_traceback = Default::default();
                self.heap.conditions.error_before_entry = false;
            }
        }
        drop(drain_roots);

        FinalizerDrain {
            errors,
            warnings: self.take_finalizer_warnings(),
        }
    }

    fn take_finalizer_warnings(&mut self) -> Option<String> {
        if self.heap.conditions.pending_warnings.is_empty() {
            None
        } else {
            let pending = std::mem::take(&mut self.heap.conditions.pending_warnings);
            save_last_warning(&mut self.heap, &mut self.interner, &pending);
            Some(format_warning_block(&pending, self.heap.warning_limit()))
        }
    }

    /// GNU's R_RunExitFinalizers equivalent: at session teardown every
    /// still-armed `onexit = TRUE` registration runs newest-registration-
    /// first through the same exactly-once, error-contained drain the
    /// collector uses. Returns the merged finalizer output and contained
    /// diagnostics; hosts decide what their teardown output channel is.
    pub fn run_exit_finalizers(&mut self) -> String {
        self.run_exit_finalizers_full().output
    }

    /// Drain shutdown callbacks into ordered native stdout and stderr lanes.
    /// A callback error is visible but cannot fail the user's script.
    pub fn run_exit_finalizers_full(&mut self) -> FullEval {
        // Discard any projections left behind by a text-only evaluation.
        drop(self.take_output_capture());
        let queued = self.heap.armed_exit_finalizers_newest_first();
        for (weakref, _key, finalizer) in queued {
            self.heap
                .arena
                .pending_finalizers
                .push((weakref, finalizer));
        }
        let mut full = FullEval::default();
        let drain = self.drain_pending_finalizers(Some(&mut full));
        append_capture_to_full(&mut full, self.take_output_capture());
        if let Some(warnings) = drain.warnings {
            full.append_diagnostic(&warnings, &mut self.heap.io);
        }
        if self.heap.modified_constants(true) {
            full.append_diagnostic(
                "ERROR: compiler constants were modified!\n",
                &mut self.heap.io,
            );
        }
        full
    }

    /// Drain finalizers into the merged output contract used by eval_script
    /// and eval_value. Nonfatal finalizer errors precede the grouped
    /// finalizer warnings, matching GNU's observed stderr ordering.
    fn drain_finalizers_into_output(&mut self) {
        let drain = self.drain_pending_finalizers(None);
        for line in drain.errors.lines() {
            self.heap.io.output.push_str(line);
        }
        if let Some(warnings) = drain.warnings {
            self.heap.io.output.push_str(&warnings);
        }
    }

    /// Take the statement's console capture in both representations. The
    /// text lane is the long-standing embedder projection; the byte lane is
    /// authoritative for native Rprintf output that need not be valid UTF-8.
    fn take_output_capture(&mut self) -> OutputCapture {
        let io = &mut self.heap.io;
        OutputCapture {
            stdout: std::mem::take(&mut io.output),
            stdout_bytes: std::mem::take(&mut io.output_bytes),
            messages: std::mem::take(&mut io.message_output),
            transcript: std::mem::take(&mut io.transcript),
            transcript_bytes: std::mem::take(&mut io.transcript_bytes),
            message_ranges: io
                .message_ranges
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default(),
        }
    }

    /// Drain finalizers into the comprehensive stream contract. Finalizer
    /// stdout remains stdout; contained errors and warnings are nonfatal
    /// stderr diagnostics rather than evaluation failure.
    fn drain_finalizers_into_full(&mut self, full: &mut FullEval) {
        let drain = self.drain_pending_finalizers(None);
        append_capture_to_full(full, self.take_output_capture());
        for line in drain.errors.lines() {
            full.append_diagnostic(line, &mut self.heap.io);
        }
        if let Some(warnings) = drain.warnings {
            full.append_diagnostic(&warnings, &mut self.heap.io);
        }
    }

    /// The composed uncaught-error text of the most recent boundary
    /// failure — GNU's geterrmessage arrangement exactly, the host
    /// rendering the bytes verbatim exactly as Rscript's stderr does.
    pub fn uncaught_error_text(&self) -> Option<&str> {
        self.heap.uncaught_error_text()
    }

    /// Whether a non-interactive top-level error returns control to the
    /// script instead of halting it — GNU main.c's catch.script.errors gate.
    fn catch_script_errors_enabled(&mut self) -> bool {
        crate::primitives::lookup_option(&self.heap, &mut self.interner, "catch.script.errors")
            .and_then(|value| match self.heap.object(value) {
                Some(RObject::Logical(values)) => values.first().copied(),
                _ => None,
            })
            .is_some_and(|value| value != 0 && value != r_core::object::NA_INTEGER)
    }

    /// Evaluate a configured `options("error")` handler at a non-interactive
    /// top-level error boundary, matching GNU R's `errors.c` handler dispatch.
    /// Returns `None` when no handler is set, `Some(Some(status))` when the
    /// handler invoked `q()`, and `Some(None)` when the handler completed and
    /// script execution should continue to the next top-level expression.
    fn run_error_option_handler(
        &mut self,
        full: &mut FullEval,
        pending: &[ValueId],
    ) -> Option<Option<i32>> {
        let handler = crate::primitives::lookup_option(&self.heap, &mut self.interner, "error")?;
        if handler == ValueId::NIL {
            return None;
        }
        let outcome = match self.heap.object(handler).cloned() {
            Some(RObject::Closure { .. } | RObject::Primitive(_)) => {
                let call = self.heap.alloc(RObject::Language {
                    car: handler,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                eval(&mut self.heap, &mut self.interner, call, self.global_env)
            }
            Some(RObject::Expression(items)) => {
                let mut last = Ok(ValueId::NIL);
                for item in items {
                    last = eval(&mut self.heap, &mut self.interner, item, self.global_env);
                    if last.is_err() {
                        break;
                    }
                }
                last
            }
            _ => eval(&mut self.heap, &mut self.interner, handler, self.global_env),
        };
        let _ = self.boundary_maintenance(ValueId::NIL, pending);
        append_capture_to_full(full, self.take_output_capture());
        self.drain_finalizers_into_full(full);
        match outcome {
            Err(RSignal::Quit(status)) => Some(Some(status)),
            _ => Some(None),
        }
    }

    /// The source signal belongs to this runtime until it is returned
    /// to the host. On denial drop its dynamic text before running cleanup.
    fn hold_uncaught(
        &mut self,
        signal: RSignal,
    ) -> (RSignal, Option<r_core::heap::DiagnosticCharge>) {
        let mut outcome = Err(signal);
        let charge = self.heap.hold_pending_error(&mut outcome);
        (outcome.expect_err("an error remains an error"), charge)
    }

    fn compose_uncaught_error(&mut self, signal: &RSignal) -> ProjectedError {
        // abort and quit are jumps to top level, not conditions. Hosts still
        // receive status/exit-code handling with no R error or traceback.
        if matches!(signal, RSignal::Abort | RSignal::Quit(_)) {
            return ProjectedError {
                text: std::borrow::Cow::Borrowed(""),
                _charge: None,
            };
        }
        self.try_compose_uncaught_error(signal)
            .unwrap_or_else(|_| ProjectedError::denied(&mut self.heap))
    }

    /// GNU's verrorcall_dflt composition exactly: an uncaught error
    /// renders `Error in <deparse1s> : <message>` when a raising call
    /// attached — the one-line deparse at cutoff sixty exactly as
    /// deparse1s arranges — and bare `Error: <message>` when none did
    /// or call.=FALSE deliberately settled NO_CALL. The LONGWARN
    /// discipline wraps the message onto its own indented line whenever
    /// the header and first message line together exceed seventy-five
    /// columns exactly as the oracle's errbuf arranges.
    ///
    /// The composition is byte-oriented end to end exactly as GNU's
    /// errbuf arrangement: the message bytes truncate through the
    /// Rvsnprintf budget lattice before the width measure, invalid bytes
    /// poison the multibyte width scan exactly as mbstowcs failure
    /// arranges, and the composed bytes land back in the session errbuf
    /// where geterrmessage reads them. The returned text is the host
    /// Unicode projection of those bytes — invalid bytes escape as
    /// literal `\xNN` sequences rather than replacement characters.
    fn try_compose_uncaught_error(
        &mut self,
        signal: &RSignal,
    ) -> Result<ProjectedError, EvalError> {
        use r_core::diagnostic::{
            checked_message, missing_argument, unbound_function, unbound_variable,
        };
        use std::borrow::Cow;
        if self.heap.conditions.error_traceback.denied() {
            return Err(EvalError::TypeError("memory limit exceeded"));
        }
        let message_bytes: Cow<'_, [u8]> = match signal {
            RSignal::Error(EvalError::ByteCondition(bytes)) => Cow::Borrowed(bytes),
            RSignal::Error(EvalError::Condition(text)) => Cow::Borrowed(text.as_bytes()),
            RSignal::Error(EvalError::TypeError(text)) => Cow::Borrowed(text.as_bytes()),
            RSignal::Error(EvalError::UnboundVariable(name)) => {
                Cow::Owned(checked_message(&self.heap, unbound_variable(name))?.into_bytes())
            }
            RSignal::Error(EvalError::UnboundFunction(name)) => {
                Cow::Owned(checked_message(&self.heap, unbound_function(name))?.into_bytes())
            }
            RSignal::Error(
                EvalError::MissingArgument(name) | EvalError::GetMissingArgument(name),
            ) => Cow::Owned(checked_message(&self.heap, missing_argument(name))?.into_bytes()),
            RSignal::Error(EvalError::UnsupportedForm(form)) => Cow::Owned(
                checked_message(&self.heap, ["unsupported form: ", form, ""])?.into_bytes(),
            ),
            RSignal::Error(EvalError::NotCallable) => {
                Cow::Borrowed(r_core::diagnostic::NOT_CALLABLE.as_bytes())
            }
            RSignal::Error(EvalError::RecursiveForcing) => {
                Cow::Borrowed(r_core::diagnostic::RECURSIVE_FORCING.as_bytes())
            }
            RSignal::Error(error) if let Some((_, message)) = error.stack_overflow() => {
                Cow::Borrowed(message.as_bytes())
            }
            _ => Cow::Owned(render_eval_error(signal).into_bytes()),
        };
        let formatted = match &message_bytes {
            Cow::Borrowed(_) => None,
            Cow::Owned(bytes) => Some(self.heap.reserve_diagnostic(bytes.capacity())?),
        };
        let call = self.heap.conditions.error_call;
        // GNU's prebuilt stack conditions carry no call. Deparsing a deeply
        // nested error call here could exhaust the stack after the guard ran.
        let bare = matches!(signal, RSignal::Error(error) if error.stack_overflow().is_some())
            || call == ValueId::NIL
            || call == ValueId::NO_CALL;
        // errors.c renders the condition through Rvsnprintf with the
        // warning.length budget before attaching the call. In the default
        // 1000-byte arrangement the formatted message keeps exactly 991
        // bytes: warning.length + 1, less the nine-byte "Error in " head,
        // less snprintf's NUL byte. Truncation is byte-oriented; the
        // multibyte tail strip runs only when the content genuinely
        // overflowed the buffer exactly as Rvsnprintf_mbcs arranges.
        let warning_length =
            crate::primitives::lookup_option(&self.heap, &mut self.interner, "warning.length")
                .and_then(|value| match self.heap.object(value) {
                    Some(RObject::Integer(v)) => v.first().copied(),
                    _ => None,
                })
                .unwrap_or(1000)
                .clamp(100, 8170) as usize;
        let msg_len = warning_length.min(8192) + 1;
        let head_len = if bare { 7 } else { 9 };
        let size = msg_len.saturating_sub(head_len);
        let message = self
            .heap
            .io
            .native_encoding
            .printf_prefix(&message_bytes, size);
        let deparsed = if bare {
            String::new()
        } else {
            // A denied call rendering must follow the same memory fallback
            // as a denied message. Preserve the conventional ellipsis for
            // recursive or otherwise unprintable calls.
            match r_core::print::try_deparse_with_control(
                &self.heap,
                &self.interner,
                call,
                r_core::print::DEFAULT_DEPARSE_OPTS,
            ) {
                Ok(text) => text,
                Err(
                    error @ EvalError::TypeError(
                        "memory limit exceeded" | "allocation is too large",
                    ),
                ) => return Err(error),
                Err(_) => "...".into(),
            }
        };
        let call_charge = self.heap.reserve_diagnostic(deparsed.capacity())?;
        let dcall_text = deparsed.split('\n').next().unwrap_or("");
        let first = message.split(|&b| b == b'\n').next().unwrap_or_default();
        let wrap = !bare
            && 14
                + r_core::diagnostic::gnu_diagnostic_width(dcall_text.as_bytes())
                + r_core::diagnostic::gnu_diagnostic_width(first)
                > 75;
        // R_ConciseTraceback joins the errbuf only when showErrorCalls
        // affirms exactly as errors.c gates the append; the option
        // defaults affirmative exactly as GNU's startup arrangement.
        let show_calls =
            crate::primitives::lookup_option(&self.heap, &mut self.interner, "showErrorCalls")
                .and_then(|value| match self.heap.object(value) {
                    Some(RObject::Logical(v)) => v.first().copied(),
                    _ => None,
                })
                .map(|v| v != 0 && v != r_core::object::NA_INTEGER)
                .unwrap_or(true);
        // GNU prints a quoted method in the diagnostic, but the
        // concise traceback uses the underlying symbol name.
        let error_head = match self.heap.object(call) {
            Some(RObject::Language { car, .. }) => match self.heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => Some(self.interner.symbol_name(*name)),
                Some(RObject::Closure { .. } | RObject::Language { .. }) => Some("<Anonymous>"),
                _ => None,
            },
            _ => None,
        }
        .unwrap_or_else(|| {
            dcall_text
                .split(|c: char| c == '(' || c.is_whitespace())
                .next()
                .unwrap_or("")
        });
        let traceback = &self.heap.conditions.error_traceback;
        let heads = || traceback.names(&self.interner);
        let append_head = !self.heap.conditions.error_before_entry
            && !error_head.is_empty()
            && heads().next_back() != Some(error_head)
            && !traceback.calls().any(|(frame, _)| frame == call);
        let trace = !bare && show_calls && heads().next().is_some() && !heads().eq([error_head]);
        // Count and write exactly the same pieces. In particular, never
        // clone the entire traceback or allocate a joined copy of it.
        let emit = |write: &mut dyn FnMut(&[u8])| {
            if bare {
                write(b"Error: ");
            } else {
                write(b"Error in ");
                write(dcall_text.as_bytes());
                write(b" : ");
                if wrap {
                    write(b"\n  ");
                }
            }
            write(message);
            if !message.ends_with(b"\n") {
                write(b"\n");
            }
            if trace {
                write(b"Calls: ");
                for (i, entry) in heads().enumerate() {
                    if i > 0 {
                        write(b" -> ");
                    }
                    write(entry.as_bytes());
                }
                if append_head {
                    write(b" -> ");
                    write(error_head.as_bytes());
                }
                write(b"\n");
            }
        };
        let mut len = 0usize;
        emit(&mut |bytes| len = len.saturating_add(bytes.len()));
        self.heap.check_allocation(len, 1)?;
        let mut composed = Vec::new();
        composed
            .try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        self.heap.check_allocation(composed.capacity(), 1)?;
        emit(&mut |bytes| composed.extend_from_slice(bytes));
        let raw_charge = self.heap.reserve_diagnostic(composed.capacity())?;
        let rendered = match String::from_utf8(composed) {
            Ok(text) => {
                let _ = self
                    .heap
                    .retain_uncaught_error(Some(text.as_bytes()), &text);
                ProjectedError::owned(text, raw_charge)
            }
            Err(error) => {
                let text = r_core::diagnostic::checked_escape_diagnostic_bytes(
                    &self.heap,
                    error.as_bytes(),
                )?;
                let display_charge = self.heap.reserve_diagnostic(text.capacity())?;
                let _ = self
                    .heap
                    .retain_uncaught_error(Some(error.as_bytes()), &text);
                drop(error);
                drop(raw_charge);
                ProjectedError::owned(text, display_charge)
            }
        };
        drop(deparsed);
        drop(call_charge);
        drop(message_bytes);
        drop(formatted);
        self.publish_traceback();
        Ok(rendered)
    }

    fn publish_traceback(&mut self) {
        let Some(base) = self.heap.packages.base_env_id else {
            return;
        };
        let len = self.heap.conditions.error_traceback.calls().count();
        if len == 0
            || self
                .heap
                .check_allocation(len, size_of::<(ValueId, ValueId)>())
                .is_err()
        {
            return;
        }
        let mut entries = Vec::new();
        if entries.try_reserve_exact(len).is_err() {
            return;
        }
        let Ok(_charge) = self
            .heap
            .reserve_diagnostic(entries.capacity() * size_of::<(ValueId, ValueId)>())
        else {
            return;
        };
        entries.extend(self.heap.conditions.error_traceback.calls());
        if let Ok(tb) = crate::primitives::build_traceback_pairlist(
            &mut self.heap,
            &mut self.interner,
            &entries,
        ) {
            let tb_sym = self.interner.intern_symbol(".Traceback");
            let _ = env::define_unlocked_internal(&mut self.heap, base, tb_sym, tb);
        }
    }

    fn render_parse_error(&mut self, error: &ParseError) -> ProjectedError {
        let project = |heap: &mut Heap| -> Result<ProjectedError, EvalError> {
            let _source = heap.reserve_diagnostic(error.0.capacity())?;
            let text = r_core::diagnostic::checked_message(heap, ["Error: ", &error.0, "\n"])?;
            let charge = heap.reserve_diagnostic(text.capacity())?;
            let _ = heap.retain_uncaught_error(None, &text);
            Ok(ProjectedError::owned(text, charge))
        };
        project(&mut self.heap).unwrap_or_else(|_| ProjectedError::denied(&mut self.heap))
    }

    fn run_task_callbacks(&mut self, expr: ValueId, value: ValueId, ok: bool, visible: bool) {
        if self.heap.eval.task_callbacks.is_empty() {
            return;
        }
        let callbacks = self.heap.eval.task_callbacks.clone();
        let saved_visible = self.heap.eval.visible;
        let quote_sym = self.interner.intern_symbol("quote");
        let quote_id = self.heap.alloc(RObject::Symbol {
            name: quote_sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let wrap_quote = |heap: &mut Heap, arg: ValueId| -> ValueId {
            let tail = heap.alloc(RObject::Pairlist {
                car: arg,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            heap.alloc(RObject::Language {
                car: quote_id,
                cdr: tail,
                tag: ValueId::NIL,
            })
        };
        let ok_val = self.heap.alloc(RObject::Logical(vec![i32::from(ok)]));
        let vis_val = self.heap.alloc(RObject::Logical(vec![i32::from(visible)]));
        let mut to_remove = Vec::new();
        for cb in callbacks {
            let mut arg_list = vec![
                wrap_quote(&mut self.heap, expr),
                wrap_quote(&mut self.heap, value),
                ok_val,
                vis_val,
            ];
            if let Some(data) = cb.data {
                arg_list.push(wrap_quote(&mut self.heap, data));
            }
            let mut cdr = ValueId::NIL;
            for arg in arg_list.into_iter().rev() {
                cdr = self.heap.alloc(RObject::Pairlist {
                    car: arg,
                    cdr,
                    tag: ValueId::NIL,
                });
            }
            let call = self.heap.alloc(RObject::Language {
                car: cb.func,
                cdr,
                tag: ValueId::NIL,
            });
            match eval(&mut self.heap, &mut self.interner, call, self.global_env) {
                Ok(res) => {
                    let keep = match self.heap.object(res) {
                        Some(RObject::Logical(v)) => v.first().copied().unwrap_or(0) == 1,
                        _ => false,
                    };
                    if !keep {
                        to_remove.push(cb.id);
                    }
                }
                Err(_) => {
                    to_remove.push(cb.id);
                }
            }
        }
        if !to_remove.is_empty() {
            self.heap
                .eval
                .task_callbacks
                .retain(|cb| !to_remove.contains(&cb.id));
        }
        self.heap.eval.visible = saved_visible;
    }

    /// GNU's PrintValueEnv arrangement exactly: functions and classed
    /// objects print through the print generic — PrintObjectS3 binding
    /// the value as x in a mask environment parented to the evaluation
    /// environment and evaluating print(x) there, user print methods
    /// dispatching through the enclosing chain exactly as UseMethod
    /// arranges. Everything else prints structurally, the PrintValueRec
    /// fast path GNU reserves for unclassed values.
    fn auto_print_value(&mut self, value: ValueId) -> Result<(), RSignal> {
        let object_bit = r_core::attrib::get_attrib(&self.heap, &self.interner, value, "class")
            .is_some()
            || matches!(
                self.heap.object(value),
                Some(RObject::Closure { .. })
                    | Some(RObject::Primitive(_))
                    | Some(RObject::S4Object)
            );
        // GNU's PrintValueEnv never bypasses PrintDispatch: even an
        // unclassed root prints its nested elements through the print()
        // recursion exactly as PrintGenericVector's per-element
        // PrintDispatch arranges. The structural fast path is therefore
        // sound only for unattributed atomic vectors, whose storage can
        // hold no nested classed object at any depth.
        let atomic_plain = !object_bit
            && matches!(
                self.heap.object(value),
                Some(RObject::Logical(_))
                    | Some(RObject::Integer(_))
                    | Some(RObject::Real(_))
                    | Some(RObject::String(_))
                    | Some(RObject::Complex(_))
                    | Some(RObject::Raw(_))
            )
            && self
                .heap
                .get(value)
                .is_some_and(|slot| slot.attrib == ValueId::NIL);
        if atomic_plain {
            let text = r_core::print::format_value(&self.heap, &self.interner, value);
            self.heap.emit(&text);
            self.heap.emit("\n");
            return Ok(());
        }
        // GNU's PrintLanguage: unattributed call objects print through
        // deparse without showAttributes (SIMPLEDEPARSE + keepInteger/NA).
        if !object_bit
            && matches!(self.heap.object(value), Some(RObject::Language { .. }))
            && self
                .heap
                .get(value)
                .is_some_and(|slot| slot.attrib == ValueId::NIL)
        {
            let text = r_core::print::deparse_with_width_control(
                &self.heap,
                &self.interner,
                value,
                true,
                60,
                r_core::print::KEEPINTEGER | r_core::print::KEEPNA | r_core::print::NICE_NAMES,
            );
            self.heap.emit(&text);
            self.heap.emit("\n");
            return Ok(());
        }
        // GNU's PrintObjectS4: when an S4 object is auto-printed and methods
        // dispatch is active, invoke methods::show(value) rather than base::print.
        if self.heap.get(value).is_some_and(|slot| slot.flags.s4)
            && !self.heap.eval.methods_dispatch_disabled
            && let Some(&methods_ns) = self.heap.packages.package_registry.get("methods")
        {
            let show_sym = self.interner.intern_symbol("show");
            if let Some(binding) = r_core::env::lookup_in_frame(&self.heap, methods_ns, show_sym) {
                let show_fun = r_core::eval::force_if_promise(
                    &mut self.heap,
                    &mut self.interner,
                    binding.value,
                )?;
                if matches!(self.heap.object(show_fun), Some(RObject::Closure { .. })) {
                    let roots = self.heap.eval.eval_roots.frame();
                    roots.protect(show_fun);
                    roots.protect(value);
                    let obj_sym = self.interner.intern_symbol("object");
                    let mask = roots.protect(r_core::env::new_environment(
                        &mut self.heap,
                        self.global_env,
                    ));
                    r_core::env::define(&mut self.heap, mask, obj_sym, value)
                        .map_err(|_| EvalError::UnboundVariable("object".to_string()))?;
                    let obj_ref = roots.protect(self.heap.alloc(RObject::Symbol {
                        name: obj_sym,
                        value: ValueId::UNBOUND,
                        internal: ValueId::NIL,
                    }));
                    let node = roots.protect(self.heap.alloc(RObject::Pairlist {
                        car: obj_ref,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    }));
                    let call = roots.protect(self.heap.alloc(RObject::Language {
                        car: show_fun,
                        cdr: node,
                        tag: ValueId::NIL,
                    }));
                    r_core::eval::eval(&mut self.heap, &mut self.interner, call, mask)?;
                    return Ok(());
                }
            }
        }
        // PrintObjectS3's mask arrangement lives in the printing lattice so
        // every auto-printing host uses the same base-generic invocation.
        crate::primitives::printing::print_value_through_base_print(
            &mut self.heap,
            &mut self.interner,
            value,
            self.global_env,
        )?;
        Ok(())
    }

    /// evaluate in order against the shared global environment, visible
    /// results auto-print, and deferred warnings flush after each
    /// expression's output. The first error aborts the remaining script.
    /// Returns the accumulated standard output.
    pub fn eval_script(&mut self, source: &str) -> Result<String, SessionError> {
        let mut script = match Script::new(self, source) {
            Ok(expressions) => expressions,
            Err(error) => {
                // Parse failures are uncaught call-less conditions in GNU:
                // Rscript renders the parser's exact diagnostic after the
                // bare `Error: ` prefix rather than the host's generic
                // evaluation-failure fallback.
                self.render_parse_error(&error);
                return Err(SessionError::Parse(error));
            }
        };
        for expr_index in 0..script.initial.len() {
            let expr = script.expression(self, expr_index).map_err(|error| {
                self.render_parse_error(&error);
                SessionError::Parse(error)
            })?;
            let value = match eval(&mut self.heap, &mut self.interner, expr, self.global_env) {
                Ok(value) => value,
                Err(RSignal::Quit(status)) => {
                    self.last_quit_status = Some(status);
                    let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                    self.drain_finalizers_into_output();
                    if status == 0 {
                        break;
                    }
                    return Err(SessionError::Eval(RSignal::Quit(status)));
                }
                Err(signal) => {
                    // The uncaught composition precedes the maintenance
                    // clear exactly as GNU's errbuf arrangement renders
                    // before the jump — error_call still naming the
                    // raising frame.
                    let (signal, _source) = self.hold_uncaught(signal);
                    self.compose_uncaught_error(&signal);
                    // The error path still collects — reclaiming the
                    // unwound garbage is what lets the next expression
                    // admit again after a budget failure. Finalizer cleanup
                    // is contained exactly as on the success path and never
                    // replaces the statement's own error.
                    let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                    self.drain_finalizers_into_output();
                    return Err(SessionError::Eval(signal));
                }
            };
            // Printing and finalizers can change visibility. Keep the result of eval.
            let visible = self.heap.eval.visible;
            script.finish_expression(expr_index);
            if let Err(text) = self.boundary_maintenance(value, &script.initial) {
                self.drain_finalizers_into_output();
                return Err(SessionError::Eval(RSignal::from(EvalError::Condition(
                    text,
                ))));
            }
            // GNU updates `.Last.value` in baseenv after each top-level
            // expression completes.
            self.heap.set_last_value(&mut self.interner, value);
            // Primitive writes (cat/print/writeLines) and auto-printed
            // values interleave in evaluation order exactly as GNU's
            // stdout does — both append to the one output buffer.
            if visible && let Err(signal) = self.auto_print_value(value) {
                let (signal, _source) = self.hold_uncaught(signal);
                self.compose_uncaught_error(&signal);
                let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                self.drain_finalizers_into_output();
                return Err(SessionError::Eval(signal));
            }
            // Parse-time literal warnings keyed to this expression join
            // the deferred channel exactly as GNU's per-expression
            // attachment arranges.
            if !self.heap.conditions.parse_warning_schedule.is_empty() {
                let mut remaining = Vec::new();
                for (idx, message) in
                    std::mem::take(&mut self.heap.conditions.parse_warning_schedule)
                {
                    if idx == expr_index {
                        self.heap.defer_warning((message, None));
                    } else {
                        remaining.push((idx, message));
                    }
                }
                self.heap.conditions.parse_warning_schedule = remaining;
            }
            // Deferred warnings flush at end-of-task exactly as GNU's
            // REPL — after the visible result prints.
            if !self.heap.conditions.pending_warnings.is_empty() {
                let pending = std::mem::take(&mut self.heap.conditions.pending_warnings);
                save_last_warning(&mut self.heap, &mut self.interner, &pending);
                self.heap
                    .io
                    .output
                    .push_str(&format_warning_block(&pending, self.heap.warning_limit()));
            }
            // Finalizers are boundary cleanup after the statement's own
            // value printing and warning flush, so their output never
            // interleaves backwards into effects the statement already
            // completed. Any warnings or contained errors they produce are
            // drained inside this helper rather than left for a later task.
            self.drain_finalizers_into_output();
            self.run_task_callbacks(expr, value, true, visible);
        }
        Ok(self.take_output_capture().stdout)
    }

    /// Evaluate R source and return the final expression's value handle —
    /// the host facade's `eval_result` entry point. Output accumulation
    /// follows the script contract exactly as `eval_script`; the caller
    /// reads the heap state directly for the value snapshot.
    pub fn eval_value(&mut self, source: &str) -> Result<ValueId, SessionError> {
        let mut script = Script::new(self, source).map_err(|error| {
            self.render_parse_error(&error);
            SessionError::Parse(error)
        })?;
        let mut last = ValueId::NIL;
        for index in 0..script.initial.len() {
            let expr = script.expression(self, index).map_err(|error| {
                self.render_parse_error(&error);
                SessionError::Parse(error)
            })?;
            last = match eval(&mut self.heap, &mut self.interner, expr, self.global_env) {
                Ok(value) => value,
                Err(RSignal::Quit(status)) => {
                    self.last_quit_status = Some(status);
                    let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                    self.drain_finalizers_into_output();
                    if status == 0 {
                        return Ok(ValueId::NIL);
                    }
                    return Err(SessionError::Eval(RSignal::Quit(status)));
                }
                Err(signal) => {
                    let (signal, _source) = self.hold_uncaught(signal);
                    self.compose_uncaught_error(&signal);
                    let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                    self.drain_finalizers_into_output();
                    return Err(SessionError::Eval(signal));
                }
            };
            script.finish_expression(index);
            if let Err(text) = self.boundary_maintenance(last, &script.initial) {
                self.drain_finalizers_into_output();
                return Err(SessionError::Eval(RSignal::from(EvalError::Condition(
                    text,
                ))));
            }
            self.heap.set_last_value(&mut self.interner, last);
            self.drain_finalizers_into_output();
        }
        Ok(last)
    }

    /// Replay native bytes in emission order. A flush at every stream
    /// change preserves that order when both descriptors share a sink.
    pub fn eval_to_streams(
        &mut self,
        source: &str,
        stdout: &mut impl std::io::Write,
        stderr: &mut impl std::io::Write,
    ) -> std::io::Result<bool> {
        self.heap.io.message_ranges = Some(Vec::new());
        let full = self.eval_full(source);
        self.heap.io.message_ranges = None;
        let mut cursor = 0;
        for range in full.stderr_ranges.into_iter().flatten() {
            stdout.write_all(&full.output_bytes[cursor..range.start])?;
            stdout.flush()?;
            cursor = range.end;
            stderr.write_all(&full.output_bytes[range])?;
            stderr.flush()?;
        }
        stdout.write_all(&full.output_bytes[cursor..])?;
        stdout.flush()?;
        Ok(full.error.is_none())
    }

    // A failing auto-print is still part of this statement. Compose the
    // error while its call is available, then clear the in-flight state
    // before catch.script.errors can resume the next expression.
    fn report_statement_error(
        &mut self,
        full: &mut FullEval,
        signal: &RSignal,
        pending: &[ValueId],
    ) -> ProjectedError {
        let composed = self.compose_uncaught_error(signal);
        let _ = self.boundary_maintenance(ValueId::NIL, pending);
        append_capture_to_full(full, self.take_output_capture());
        self.drain_finalizers_into_full(full);
        full.append_diagnostic(&composed.text, &mut self.heap.io);
        if !self.heap.conditions.pending_warnings.is_empty() {
            let warnings = std::mem::take(&mut self.heap.conditions.pending_warnings);
            save_last_warning(&mut self.heap, &mut self.interner, &warnings);
            if !matches!(signal, RSignal::Abort) {
                full.append_diagnostic("In addition: ", &mut self.heap.io);
            }
            full.append_warnings(&warnings, self.heap.warning_limit(), &mut self.heap.io);
        }
        // Teardown allocations (finalizers, warning storage) belong to the
        // already-failing statement and must not poison the next expression.
        self.heap.limits.memory_cap_tripped = false;
        self.heap.limits.node_cap_tripped = false;
        composed
    }

    /// Evaluate R source into the comprehensive result the host facade
    /// consumes: per-expression output chunks join stdout exactly as GNU's
    /// Rscript, deferred warnings and the final error render onto stderr,
    /// and both streams interleave chronologically in `output`. The first
    /// error aborts the remaining script with output-so-far preserved.
    pub fn eval_full(&mut self, source: &str) -> FullEval {
        self.heap.io.output_bytes_emitted = 0;
        self.heap.io.output_capture_truncated = false;
        let mut full = FullEval {
            stderr_ranges: self.heap.io.message_ranges.as_ref().map(|_| Vec::new()),
            ..FullEval::default()
        };
        let mut script = match Script::new(self, source) {
            Ok(expressions) => expressions,
            Err(error) => {
                full.append_diagnostic(&self.render_parse_error(&error).text, &mut self.heap.io);
                self.heap.limits.memory_cap_tripped = false;
                self.heap.limits.node_cap_tripped = false;
                full.error = Some(error.0);
                return full;
            }
        };
        for expr_index in 0..script.initial.len() {
            let expr = match script.expression(self, expr_index) {
                Ok(id) => id,
                Err(error) => {
                    full.append_diagnostic(
                        &self.render_parse_error(&error).text,
                        &mut self.heap.io,
                    );
                    self.heap.limits.memory_cap_tripped = false;
                    self.heap.limits.node_cap_tripped = false;
                    full.error = Some(error.0);
                    return full;
                }
            };
            // Parse-time literal warnings keyed to this expression join
            // the deferred channel exactly as GNU's per-expression
            // attachment arranges.
            if !self.heap.conditions.parse_warning_schedule.is_empty() {
                let mut remaining = Vec::new();
                for (idx, message) in
                    std::mem::take(&mut self.heap.conditions.parse_warning_schedule)
                {
                    if idx == expr_index {
                        self.heap.defer_warning((message, None));
                    } else {
                        remaining.push((idx, message));
                    }
                }
                self.heap.conditions.parse_warning_schedule = remaining;
            }
            match eval(&mut self.heap, &mut self.interner, expr, self.global_env) {
                Ok(value) => {
                    // Printing and finalizers can change visibility. Keep the result of eval.
                    let visible = self.heap.eval.visible;
                    script.finish_expression(expr_index);
                    if let Err(text) = self.boundary_maintenance(value, &script.initial) {
                        append_capture_to_full(&mut full, self.take_output_capture());
                        self.drain_finalizers_into_full(&mut full);
                        self.heap.limits.memory_cap_tripped = false;
                        self.heap.limits.node_cap_tripped = false;
                        let line = format!("Error: {text}\n");
                        full.append_diagnostic(&line, &mut self.heap.io);
                        full.error = Some(text);
                        return full;
                    }
                    self.heap.set_last_value(&mut self.interner, value);
                    // Primitive writes accumulate in the output buffer; the
                    // auto-printed value joins them before the chunk is
                    // lifted — the interleave is evaluation order exactly.
                    let print_signal = if visible {
                        self.auto_print_value(value).err()
                    } else {
                        None
                    };
                    if let Some(signal) = print_signal {
                        let (signal, _source) = self.hold_uncaught(signal);
                        let composed =
                            self.report_statement_error(&mut full, &signal, &script.initial);
                        if !matches!(signal, RSignal::Abort | RSignal::Quit(_))
                            && let Some(quit_status) =
                                self.run_error_option_handler(&mut full, &script.initial)
                        {
                            if let Some(status) = quit_status {
                                full.quit_status = Some(status);
                                self.last_quit_status = Some(status);
                                return full;
                            }
                            continue;
                        }
                        if self.catch_script_errors_enabled() {
                            continue;
                        }
                        full.error = Some(composed.text.into_owned());
                        return full;
                    }
                    append_capture_to_full(&mut full, self.take_output_capture());
                    if !self.heap.conditions.pending_warnings.is_empty() {
                        let pending = std::mem::take(&mut self.heap.conditions.pending_warnings);
                        save_last_warning(&mut self.heap, &mut self.interner, &pending);
                        full.append_warnings(
                            &pending,
                            self.heap.warning_limit(),
                            &mut self.heap.io,
                        );
                    }
                    // The statement's output and deferred-warning task are
                    // complete before finalizer cleanup runs. Its stdout and
                    // nonfatal diagnostics join the streams after those
                    // effects rather than rewriting their ordering.
                    self.drain_finalizers_into_full(&mut full);
                    self.run_task_callbacks(expr, value, true, visible);
                    append_capture_to_full(&mut full, self.take_output_capture());
                    full.value = Some(value);
                    full.visible = visible;
                }
                Err(RSignal::Quit(status)) => {
                    let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                    append_capture_to_full(&mut full, self.take_output_capture());
                    if !self.heap.conditions.pending_warnings.is_empty() {
                        let pending = std::mem::take(&mut self.heap.conditions.pending_warnings);
                        save_last_warning(&mut self.heap, &mut self.interner, &pending);
                        full.append_warnings(
                            &pending,
                            self.heap.warning_limit(),
                            &mut self.heap.io,
                        );
                    }
                    self.drain_finalizers_into_full(&mut full);
                    self.heap.limits.memory_cap_tripped = false;
                    self.heap.limits.node_cap_tripped = false;
                    full.quit_status = Some(status);
                    self.last_quit_status = Some(status);
                    return full;
                }
                Err(signal) => {
                    let (signal, source) = self.hold_uncaught(signal);
                    self.report_statement_error(&mut full, &signal, &script.initial);
                    if !matches!(signal, RSignal::Abort | RSignal::Quit(_))
                        && let Some(quit_status) =
                            self.run_error_option_handler(&mut full, &script.initial)
                    {
                        if let Some(status) = quit_status {
                            full.quit_status = Some(status);
                            self.last_quit_status = Some(status);
                            return full;
                        }
                        continue;
                    }
                    // GNU's non-interactive REPL jumps back to top level after
                    // rendering the error. catch.script.errors=TRUE keeps the
                    // session alive for the next input instead of halting the
                    // script (main.c check_session_exit).
                    if self.catch_script_errors_enabled() {
                        continue;
                    }
                    // Transfer owned text to the caller. The session only
                    // retains the independently admitted diagnostic above.
                    let text = project_signal(&mut self.heap, signal, source)
                        .text
                        .into_owned();
                    self.heap.limits.memory_cap_tripped = false;
                    self.heap.limits.node_cap_tripped = false;
                    full.error = Some(text);
                    return full;
                }
            }
        }
        if self.heap.io.output_capture_truncated {
            // The capture marker joins stdout and both transcript lanes
            // exactly as the facade appends it — output the runtime dropped
            // on the embedder's behalf is announced, never silent.
            let marker = "\n[captured console output truncated by runtime limit]";
            self.heap.io.stream_fragment(false, marker.as_bytes());
            full.stdout.push_str(marker);
            full.stdout_bytes.extend_from_slice(marker.as_bytes());
            full.output.push_str(marker);
            full.output_bytes.extend_from_slice(marker.as_bytes());
            full.emission_output.push_str(marker);
        }
        full
    }

    /// Evaluate a raw script byte stream matching GNU `Rscript`: when the file
    /// contains non-UTF-8 inline data (such as Latin-1 lines read by
    /// `readLines(n = ...)`) or reads inline from `stdin()`, parse one
    /// complete top-level chunk at a time while exposing the live byte cursor
    /// to `stdin()`. Plain UTF-8 scripts without inline stdin reads delegate
    /// directly to `eval_full`.
    pub fn eval_full_bytes(&mut self, bytes: &[u8]) -> FullEval {
        if let Ok(source) = std::str::from_utf8(bytes)
            && !source.contains("readLines()")
            && !source.contains("readLines(n")
            && !source.contains("readLines(stdin")
        {
            return self.eval_full(source);
        }
        let previous = self
            .heap
            .io
            .script_stdin
            .replace(r_core::heap::ScriptStdin {
                bytes: bytes.to_vec(),
                cursor: 0,
            });
        let full = self.eval_full_bytes_streaming();
        self.heap.io.script_stdin = previous;
        full
    }

    fn eval_full_bytes_streaming(&mut self) -> FullEval {
        self.heap.io.output_bytes_emitted = 0;
        self.heap.io.output_capture_truncated = false;
        let mut full = FullEval {
            stderr_ranges: self.heap.io.message_ranges.as_ref().map(|_| Vec::new()),
            ..FullEval::default()
        };
        while let Some((start, total_len)) = self
            .heap
            .io
            .script_stdin
            .as_ref()
            .map(|s| (s.cursor, s.bytes.len()))
        {
            if start >= total_len {
                break;
            }
            let mut end = start;
            let (chunk_text, parsed_exprs, with_source) = loop {
                end = match self
                    .heap
                    .io
                    .script_stdin
                    .as_ref()
                    .and_then(|s| s.bytes[end..].iter().position(|&b| b == b'\n'))
                {
                    Some(offset) => end + offset + 1,
                    None => total_len,
                };
                let chunk_bytes = self
                    .heap
                    .io
                    .script_stdin
                    .as_ref()
                    .map(|s| s.bytes[start..end].to_vec())
                    .unwrap_or_default();
                let chunk_text = match String::from_utf8(chunk_bytes) {
                    Ok(text) => text,
                    Err(err) => {
                        if self.heap.io.native_encoding != r_core::locale::NativeEncoding::Utf8 {
                            err.into_bytes().into_iter().map(char::from).collect()
                        } else {
                            let parse_err =
                                ParseError("unexpected invalid token".to_string(), None);
                            full.append_diagnostic(
                                &self.render_parse_error(&parse_err).text,
                                &mut self.heap.io,
                            );
                            full.error = Some(parse_err.0);
                            return full;
                        }
                    }
                };
                let with_source = Script::keep_source(self);
                let saved_warnings = self.heap.conditions.parse_warning_schedule.len();
                match Script::parse(self, &chunk_text, with_source) {
                    Ok(exprs) => break (chunk_text, exprs, with_source),
                    Err(error) if error.is_incomplete() && end < total_len => {
                        self.heap
                            .conditions
                            .parse_warning_schedule
                            .truncate(saved_warnings);
                        continue;
                    }
                    Err(error) => {
                        full.append_diagnostic(
                            &self.render_parse_error(&error).text,
                            &mut self.heap.io,
                        );
                        self.heap.limits.memory_cap_tripped = false;
                        self.heap.limits.node_cap_tripped = false;
                        full.error = Some(error.0);
                        return full;
                    }
                }
            };
            if let Some(stdin) = self.heap.io.script_stdin.as_mut() {
                stdin.cursor = end;
            }
            if parsed_exprs.is_empty() {
                continue;
            }
            let mut script = Script::from_parsed(self, &chunk_text, parsed_exprs, with_source);
            for expr_index in 0..script.initial.len() {
                let expr = match script.expression(self, expr_index) {
                    Ok(id) => id,
                    Err(error) => {
                        full.append_diagnostic(
                            &self.render_parse_error(&error).text,
                            &mut self.heap.io,
                        );
                        self.heap.limits.memory_cap_tripped = false;
                        self.heap.limits.node_cap_tripped = false;
                        full.error = Some(error.0);
                        return full;
                    }
                };
                if !self.heap.conditions.parse_warning_schedule.is_empty() {
                    let mut remaining = Vec::new();
                    for (idx, message) in
                        std::mem::take(&mut self.heap.conditions.parse_warning_schedule)
                    {
                        if idx == expr_index {
                            self.heap.defer_warning((message, None));
                        } else {
                            remaining.push((idx, message));
                        }
                    }
                    self.heap.conditions.parse_warning_schedule = remaining;
                }
                match eval(&mut self.heap, &mut self.interner, expr, self.global_env) {
                    Ok(value) => {
                        let visible = self.heap.eval.visible;
                        script.finish_expression(expr_index);
                        if let Err(text) = self.boundary_maintenance(value, &script.initial) {
                            append_capture_to_full(&mut full, self.take_output_capture());
                            self.drain_finalizers_into_full(&mut full);
                            self.heap.limits.memory_cap_tripped = false;
                            self.heap.limits.node_cap_tripped = false;
                            let line = format!("Error: {text}\n");
                            full.append_diagnostic(&line, &mut self.heap.io);
                            full.error = Some(text);
                            return full;
                        }
                        self.heap.set_last_value(&mut self.interner, value);
                        let print_signal = if visible {
                            self.auto_print_value(value).err()
                        } else {
                            None
                        };
                        if let Some(signal) = print_signal {
                            let (signal, _source) = self.hold_uncaught(signal);
                            let composed =
                                self.report_statement_error(&mut full, &signal, &script.initial);
                            if !matches!(signal, RSignal::Abort | RSignal::Quit(_))
                                && let Some(quit_status) =
                                    self.run_error_option_handler(&mut full, &script.initial)
                            {
                                if let Some(status) = quit_status {
                                    full.quit_status = Some(status);
                                    self.last_quit_status = Some(status);
                                    return full;
                                }
                                continue;
                            }
                            if self.catch_script_errors_enabled() {
                                continue;
                            }
                            full.error = Some(composed.text.into_owned());
                            return full;
                        }
                        append_capture_to_full(&mut full, self.take_output_capture());
                        if !self.heap.conditions.pending_warnings.is_empty() {
                            let pending_warn =
                                std::mem::take(&mut self.heap.conditions.pending_warnings);
                            save_last_warning(&mut self.heap, &mut self.interner, &pending_warn);
                            full.append_warnings(
                                &pending_warn,
                                self.heap.warning_limit(),
                                &mut self.heap.io,
                            );
                        }
                        self.drain_finalizers_into_full(&mut full);
                        self.run_task_callbacks(expr, value, true, visible);
                        append_capture_to_full(&mut full, self.take_output_capture());
                        full.value = Some(value);
                        full.visible = visible;
                    }
                    Err(RSignal::Quit(status)) => {
                        let _ = self.boundary_maintenance(ValueId::NIL, &script.initial);
                        append_capture_to_full(&mut full, self.take_output_capture());
                        if !self.heap.conditions.pending_warnings.is_empty() {
                            let pending_warn =
                                std::mem::take(&mut self.heap.conditions.pending_warnings);
                            save_last_warning(&mut self.heap, &mut self.interner, &pending_warn);
                            full.append_warnings(
                                &pending_warn,
                                self.heap.warning_limit(),
                                &mut self.heap.io,
                            );
                        }
                        self.drain_finalizers_into_full(&mut full);
                        self.heap.limits.memory_cap_tripped = false;
                        self.heap.limits.node_cap_tripped = false;
                        full.quit_status = Some(status);
                        self.last_quit_status = Some(status);
                        return full;
                    }
                    Err(signal) => {
                        let (signal, source) = self.hold_uncaught(signal);
                        self.report_statement_error(&mut full, &signal, &script.initial);
                        if !matches!(signal, RSignal::Abort | RSignal::Quit(_))
                            && let Some(quit_status) =
                                self.run_error_option_handler(&mut full, &script.initial)
                        {
                            if let Some(status) = quit_status {
                                full.quit_status = Some(status);
                                self.last_quit_status = Some(status);
                                return full;
                            }
                            continue;
                        }
                        if self.catch_script_errors_enabled() {
                            continue;
                        }
                        let text = project_signal(&mut self.heap, signal, source)
                            .text
                            .into_owned();
                        self.heap.limits.memory_cap_tripped = false;
                        self.heap.limits.node_cap_tripped = false;
                        full.error = Some(text);
                        return full;
                    }
                }
            }
        }
        if self.heap.io.output_capture_truncated {
            let marker = "\n[captured console output truncated by runtime limit]";
            self.heap.io.stream_fragment(false, marker.as_bytes());
            full.stdout.push_str(marker);
            full.stdout_bytes.extend_from_slice(marker.as_bytes());
            full.output.push_str(marker);
            full.output_bytes.extend_from_slice(marker.as_bytes());
            full.emission_output.push_str(marker);
        }
        full
    }
}

struct OutputCapture {
    stdout: String,
    stdout_bytes: Vec<u8>,
    messages: String,
    transcript: String,
    transcript_bytes: Vec<u8>,
    message_ranges: Vec<std::ops::Range<usize>>,
}

fn append_capture_to_full(full: &mut FullEval, capture: OutputCapture) {
    let base = full.output_bytes.len();
    if let Some(ranges) = &mut full.stderr_ranges {
        ranges.extend(
            capture
                .message_ranges
                .into_iter()
                .map(|range| base + range.start..base + range.end),
        );
    }
    full.stdout.push_str(&capture.stdout);
    full.stdout_bytes.extend_from_slice(&capture.stdout_bytes);
    full.stderr.push_str(&capture.messages);
    full.output.push_str(&capture.transcript);
    full.output_bytes
        .extend_from_slice(&capture.transcript_bytes);
    full.emission_output.push_str(&capture.transcript);
}

impl FullEval {
    fn append_warnings(
        &mut self,
        pending: &[(Vec<u8>, Option<String>)],
        limit: usize,
        io: &mut r_core::heap::IoState,
    ) {
        // Keep one listener event and one diagnostic range per warning
        // block. Render into the capped transcript itself so a listener
        // never sees an isolated header and we need no second raw buffer.
        let start = self.output_bytes.len();
        let mut clipped = false;
        visit_warning_block(pending, limit, |piece| {
            if !clipped {
                let before = self.output_bytes.len();
                self.capture_diagnostic_bytes(piece, io);
                clipped = self.output_bytes.len() - before != piece.len();
            }
        });
        self.publish_diagnostic(start, io);
    }

    fn append_diagnostic(&mut self, text: &str, io: &mut r_core::heap::IoState) {
        let start = self.output_bytes.len();
        self.capture_diagnostic_bytes(text.as_bytes(), io);
        self.publish_diagnostic(start, io);
    }

    fn capture_diagnostic_bytes(&mut self, text: &[u8], io: &mut r_core::heap::IoState) {
        // Deferred warnings, finalizer diagnostics and uncaught errors
        // bypass emit_message. Charge them to the same capture ceiling
        // before copying them into the three diagnostic lanes.
        let mut end = text.len();
        if let Some(cap) = io.output_byte_cap {
            let remaining = cap.saturating_sub(io.output_bytes_emitted);
            if end > remaining {
                io.output_capture_truncated = true;
                end = remaining;
                if let Ok(valid) = std::str::from_utf8(text) {
                    end = valid.floor_char_boundary(end);
                }
            }
        }
        if end == 0 {
            return;
        }
        io.output_bytes_emitted = io.output_bytes_emitted.saturating_add(end);
        self.output_bytes.extend_from_slice(&text[..end]);
    }

    fn publish_diagnostic(&mut self, start: usize, io: &mut r_core::heap::IoState) {
        let text = &self.output_bytes[start..];
        if text.is_empty() {
            return;
        }
        io.stream_fragment(true, text);
        let display = String::from_utf8_lossy(text);
        self.stderr.push_str(&display);
        self.output.push_str(&display);
        if let Some(ranges) = &mut self.stderr_ranges {
            ranges.push(start..self.output_bytes.len());
        }
    }
}

/// The comprehensive evaluation result the host facade consumes —
/// separated stdout/stderr streams, the chronological interleave, the
/// final value handle, and the rendered error when evaluation failed.
#[derive(Debug, Default)]
pub struct FullEval {
    stderr_ranges: Option<Vec<std::ops::Range<usize>>>,
    /// print/cat/auto-print output — Rscript's stdout exactly.
    pub stdout: String,
    /// Byte-exact stdout for native hosts. This equals `stdout` for valid
    /// UTF-8 output and preserves invalid Rprintf bytes the String lane cannot.
    pub stdout_bytes: Vec<u8>,
    /// Warning and error rendering — Rscript's stderr exactly.
    pub stderr: String,
    /// Every emission in chronological order — the console transcript.
    pub output: String,
    /// Byte-exact chronological transcript parallel to `output`. Native
    /// Rscript transcripts are byte streams; invalid native bytes survive
    /// here while the String lane projects them lossily for embedders.
    pub output_bytes: Vec<u8>,
    /// User emissions in chronological order — stdout plus uncaptured
    /// message() output — without warning/error diagnostic rendering.
    /// Machine-compared host contracts use this lane when messages are part
    /// of the behavior under test but deferred warning presentation is not.
    pub emission_output: String,
    /// The final expression's value when evaluation completed.
    pub value: Option<ValueId>,
    /// Whether the final expression answered visibly — export admission
    /// applies to visible results only, since an invisible value crosses
    /// the boundary as nothing the host was meant to inspect.
    pub visible: bool,
    /// GNU-rendered error text when evaluation aborted. Like the output
    /// streams, this buffer belongs to the caller and can outlive Session.
    pub error: Option<String>,
    /// Exit status requested by `q()` / `quit()`, when evaluation exited via
    /// clean session termination rather than falling off the end of input.
    pub quit_status: Option<i32>,
}

/// Store the flushed warning batch into `baseenv()[["last.warning"]]` as a
/// named list of call expressions (names = warning messages), matching GNU's
/// `PrintWarnings()` so `warnings()` and `summary(warnings())` observe them.
pub(crate) fn save_last_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pending: &[(Vec<u8>, Option<String>)],
) {
    let Some(base_env) = heap.packages.base_env_id else {
        return;
    };
    let mut calls = Vec::with_capacity(pending.len());
    let mut msg_names = Vec::with_capacity(pending.len());
    for (msg, call_text) in pending {
        let call_val = call_text
            .as_deref()
            .and_then(|src| {
                r_core::parser::parse_native_expressions(src, heap, interner)
                    .ok()
                    .and_then(|exprs| exprs.into_iter().next())
            })
            .unwrap_or(ValueId::NIL);
        calls.push(call_val);
        msg_names.push(interner.intern_bytes_marked(msg, r_core::intern::EncMark::Unknown));
    }
    let list_val = heap.alloc(RObject::List(calls));
    let names_val = heap.alloc(RObject::String(msg_names));
    let names_sym = interner.intern_symbol("names");
    let names_tag = heap.alloc(RObject::Symbol {
        name: names_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let attrib_pair = heap.alloc(RObject::Pairlist {
        car: names_val,
        cdr: ValueId::NIL,
        tag: names_tag,
    });
    if let Some(slot) = heap.get_mut(list_val) {
        slot.attrib = attrib_pair;
    }
    let lw_sym = interner.intern_symbol("last.warning");
    let _ = r_core::env::define_unlocked_internal(heap, base_env, lw_sym, list_val);
}

/// Pure text consumers use the same projection as the console. Native
/// hosts consume the byte slices directly through FullEval.
pub(crate) fn format_warning_block(pending: &[(Vec<u8>, Option<String>)], limit: usize) -> String {
    let mut block = String::new();
    visit_warning_block(pending, limit, |bytes| {
        block.push_str(&String::from_utf8_lossy(bytes))
    });
    block
}

/// Render borrowed fragments without building a second message-sized buffer.
fn visit_warning_block(
    pending: &[(Vec<u8>, Option<String>)],
    limit: usize,
    mut emit: impl FnMut(&[u8]),
) {
    if pending.len() > 10 {
        if pending.len() >= limit {
            emit(format!("There were {limit} or more warnings (use warnings() to see the first {limit})\n").as_bytes());
        } else {
            emit(
                format!(
                    "There were {} warnings (use warnings() to see them)\n",
                    pending.len()
                )
                .as_bytes(),
            );
        }
        return;
    }
    let single = pending.len() == 1;
    emit(if single {
        b"Warning message:\n"
    } else {
        b"Warning messages:\n"
    });
    for (i, (text, call)) in pending.iter().enumerate() {
        if !single {
            emit(format!("{}: ", i + 1).as_bytes());
        }
        if let Some(call) = call {
            let first_line = text.iter().position(|&b| b == b'\n').unwrap_or(text.len());
            let overhead = if single { 6 } else { 10 };
            emit(b"In ");
            emit(call.as_bytes());
            emit(if overhead + call.len() + first_line > 75 {
                b" :\n  "
            } else {
                b" : "
            });
        }
        emit(text);
        emit(if call.is_some() { b"\n" } else { b" \n" });
    }
}

/// GNU's error text for one evaluation failure — the message body without
/// the "Error" prefix, exactly as `stop()` users and the runtime produce it.
pub fn render_eval_error(signal: &RSignal) -> String {
    match signal {
        RSignal::Abort => "execution aborted".to_string(),
        RSignal::Quit(_) => "session quit".to_string(),
        RSignal::Error(error) if let Some((_, message)) = error.stack_overflow() => {
            message.to_string()
        }
        RSignal::Error(r_core::eval::EvalError::UnboundVariable(name)) => {
            r_core::diagnostic::unbound_variable(name).concat()
        }
        RSignal::Error(r_core::eval::EvalError::UnboundFunction(name)) => {
            r_core::diagnostic::unbound_function(name).concat()
        }
        RSignal::Error(r_core::eval::EvalError::NotCallable) => {
            r_core::diagnostic::NOT_CALLABLE.to_string()
        }
        RSignal::Error(r_core::eval::EvalError::MissingArgument(name))
        | RSignal::Error(r_core::eval::EvalError::GetMissingArgument(name)) => {
            r_core::diagnostic::missing_argument(name).concat()
        }
        RSignal::Error(r_core::eval::EvalError::RecursiveForcing) => {
            r_core::diagnostic::RECURSIVE_FORCING.to_string()
        }
        RSignal::Error(r_core::eval::EvalError::UnsupportedForm(form)) => {
            format!("unsupported form: {form}")
        }
        RSignal::Error(r_core::eval::EvalError::TypeError(message)) => message.to_string(),
        RSignal::Error(r_core::eval::EvalError::Condition(message)) => message.clone(),
        RSignal::Error(r_core::eval::EvalError::ByteCondition(bytes)) => {
            // The host projection escapes invalid bytes explicitly exactly
            // as the printing lattice arranges — replacement characters
            // would destroy the offending input the diagnostic exists to
            // show.
            r_core::diagnostic::escape_diagnostic_bytes(bytes)
        }
        // Control-flow signals reaching top level are evaluator bugs in
        // disguise; surface them readably rather than panicking.
        other => format!("{other:?}"),
    }
}

/// Materialize the byte resources of the baked installation into the
/// session filesystem. The store is write-through when browser mode is
/// disabled, so these entries are readable through exactly the paths
/// system.file reports without making the host temporary library pretend
/// to contain GNU's base packages.
fn provision_baked_package_files(heap: &mut Heap) {
    // The runtime's own resources share the browser-file store exactly as
    // reads hit those paths through vfile, but they are not host-imported
    // files — the provenance keys let the host file-management contract
    // enumerate only the embedder's own files while R-level directory
    // listing reconstructs the union.
    for &(package, description) in crate::assets::BAKED_PACKAGES {
        let key = format!(
            "{}/{package}/DESCRIPTION",
            crate::assets::BAKED_LIBRARY_ROOT
        );
        heap.io
            .browser_files
            .insert(key.clone(), description.as_bytes().to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
    // These installed directories are empty in the pinned build. They
    // cannot be reconstructed from the file keys as other directories are.
    for package in ["stats", "utils"] {
        let root = crate::assets::BAKED_LIBRARY_ROOT.trim_start_matches('/');
        heap.io
            .browser_directories
            .insert(format!("{root}/{package}/doc"));
    }
    for &(package, resource, bytes) in crate::assets::BAKED_PACKAGE_FILES {
        let key = format!("{}/{package}/{resource}", crate::assets::BAKED_LIBRARY_ROOT);
        heap.io.browser_files.insert(key.clone(), bytes.to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
    for &(resource, bytes) in crate::assets::R_HOME_FILES {
        let key = format!("{}/{resource}", crate::assets::R_HOME_ROOT);
        heap.io.browser_files.insert(key.clone(), bytes.to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
}

/// GNU's startup environment flags exactly: only the literal value "yes"
/// enables the package-source retention knobs. Browser sessions have no
/// process environment, so the wasm lane uses the unset default.
fn startup_env_flag(name: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = name;
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var(name).is_ok_and(|value| value == "yes")
    }
}

/// GNU's environment structure: primitives live in a base environment
/// exactly as package:base; user code evaluates in a globalenv whose
/// enclosure chain reaches base — ls() sees only user bindings and
/// definitions never pollute the base frame.
pub fn bootstrap_env(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    use crate::primitives::primitive_id_for_name;
    provision_baked_package_files(heap);
    let base = env::new_environment(heap, ValueId::EMPTY_ENV);
    for &name in crate::primitives::primitive_names() {
        let sym = interner.intern_symbol(name);
        let prim = primitive_id_for_name(name).expect("mapped primitive");
        let object = heap.alloc(RObject::Primitive(prim));
        env::define(heap, base, sym, object).expect("define primitive");
    }
    // GNU's reserved typed-NA constants — bindings in base exactly as
    // GNU's base namespace carries them.
    let na_int = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
    let sym = interner.intern_symbol("NA_integer_");
    env::define(heap, base, sym, na_int).expect("NA_integer_");
    let na_real = heap.alloc(RObject::Real(vec![f64::from_bits(
        r_core::object::NA_REAL_BITS,
    )]));
    let sym = interner.intern_symbol("NA_real_");
    env::define(heap, base, sym, na_real).expect("NA_real_");
    let pi_val = heap.alloc(RObject::Real(vec![std::f64::consts::PI]));
    let sym = interner.intern_symbol("pi");
    env::define(heap, base, sym, pi_val).expect("pi");
    // letters and LETTERS — GNU's base constants exactly.
    let lower: Vec<_> = (b'a'..=b'z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let letters_val = heap.alloc(RObject::String(lower));
    let sym = interner.intern_symbol("letters");
    env::define(heap, base, sym, letters_val).expect("letters");
    let upper: Vec<_> = (b'A'..=b'Z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let upper_val = heap.alloc(RObject::String(upper));
    let sym = interner.intern_symbol("LETTERS");
    env::define(heap, base, sym, upper_val).expect("LETTERS");
    let lib_str = interner.intern_string(crate::assets::BAKED_LIBRARY_ROOT);
    let lib_val = heap.alloc(RObject::String(vec![lib_str]));
    let lib_sym = interner.intern_symbol(".Library");
    env::define(heap, base, lib_sym, lib_val).expect(".Library");
    // GNU's startup options exactly as R's initialization seeds them —
    // the scalar defaults every session carries before the first
    // options() call, with .Options bound in base as their object form.
    if heap.eval.options.is_empty() {
        let keep_source_pkgs = startup_env_flag("R_KEEP_PKG_SOURCE") as i32;
        let keep_parse_data_pkgs = startup_env_flag("R_KEEP_PKG_PARSE_DATA") as i32;
        let mut seeded: Vec<(String, ValueId)> = Vec::new();
        for (key, value) in [
            ("width", RObject::Real(vec![80.0])),
            ("deparse.cutoff", RObject::Integer(vec![60])),
            ("digits", RObject::Integer(vec![7])),
            ("ts.eps", RObject::Real(vec![1e-5])),
            ("warn", RObject::Integer(vec![0])),
            ("warnPartialMatchArgs", RObject::Logical(vec![0])),
            ("warnPartialMatchDollar", RObject::Logical(vec![0])),
            ("warnPartialMatchAttr", RObject::Logical(vec![0])),
            ("scipen", RObject::Integer(vec![0])),
            ("timeout", RObject::Real(vec![60.0])),
            ("echo", RObject::Logical(vec![1])),
            ("verbose", RObject::Logical(vec![0])),
            ("expressions", RObject::Integer(vec![5000])),
            ("max.print", RObject::Integer(vec![99999])),
            ("warning.length", RObject::Integer(vec![1000])),
            ("nwarnings", RObject::Integer(vec![50])),
            ("keep.source", RObject::Logical(vec![0])),
            ("keep.source.pkgs", RObject::Logical(vec![keep_source_pkgs])),
            ("keep.parse.data", RObject::Logical(vec![1])),
            (
                "keep.parse.data.pkgs",
                RObject::Logical(vec![keep_parse_data_pkgs]),
            ),
            ("stringsAsFactors", RObject::Logical(vec![0])),
            ("useFancyQuotes", RObject::Logical(vec![1])),
            ("show.error.messages", RObject::Logical(vec![1])),
            ("catch.script.errors", RObject::Logical(vec![0])),
            ("showErrorCalls", RObject::Logical(vec![1])),
            ("showWarnCalls", RObject::Logical(vec![0])),
            ("check.bounds", RObject::Logical(vec![0])),
            ("show.coef.Pvalues", RObject::Logical(vec![1])),
            ("show.signif.stars", RObject::Logical(vec![1])),
            ("add.smooth", RObject::Logical(vec![1])),
        ] {
            let id = heap.alloc(value);
            seeded.push((key.to_string(), id));
        }
        for (key, text) in [
            ("prompt", "> "),
            ("continue", "+ "),
            ("na.action", "na.omit"),
            ("OutDec", "."),
            ("matprod", "default"),
        ] {
            let id = heap.alloc(RObject::String(vec![interner.intern_string(text)]));
            seeded.push((key.to_string(), id));
        }
        heap.eval.options = seeded;
    }
    // .GlobalEnv resolves to the user environment itself — the global
    // exactly as GNU's top-level reference. GNU creates it through
    // R_NewHashedEnv(R_BaseEnv, 0), so its bindings enumerate in PJW
    // hash-bucket order rather than frame order.
    let user = env::new_hashed_environment(heap, base, 0);
    // The serialization codec recognizes both identities — closures
    // capture them by value and the wire carries them as pseudo-
    // references exactly as GNU's globalenv/baseenv items.
    heap.packages.global_env_id = Some(user);
    heap.packages.base_env_id = Some(base);
    sync_dot_options(heap, interner);
    let genv_sym = interner.intern_symbol(".GlobalEnv");
    env::define(heap, base, genv_sym, user).expect(".GlobalEnv");
    // version and R.version share one list object — identical() over
    // them is TRUE exactly as GNU's aliased constants.
    {
        let info = crate::primitives::version_info(heap, interner).expect("named version list");
        let class = heap.alloc(RObject::String(vec![interner.intern_string("simple.list")]));
        let version_list = r_core::prim::copy_with_attrib(heap, interner, info, "class", class)
            .expect("classed version list");
        let vsym = interner.intern_symbol("version");
        env::define(heap, base, vsym, version_list).expect("version");
        let rsym = interner.intern_symbol("R.version");
        env::define(heap, base, rsym, version_list).expect("R.version");
        let version_string = heap.alloc(RObject::String(vec![
            interner.intern_string(r_core::compatibility_target::VERSION_STRING),
        ]));
        let vssym = interner.intern_symbol("R.version.string");
        env::define(heap, base, vssym, version_string).expect("R.version.string");
    }
    let na_str = heap.alloc(RObject::String(vec![interner.intern_string("\0NA")]));
    let sym = interner.intern_symbol("NA_character_");
    env::define(heap, base, sym, na_str).expect("NA_character_");

    // GNU keeps two distinct base environments: package:base/baseenv() is
    // the terminal search-path exports environment, while the base namespace
    // is the lexical parent of every package imports frame. They bind the
    // same implementation objects but are not identical environments. Seed
    // the namespace with the primitive/constant frame assembled above; the
    // base R fragments then install primarily here and are copied into
    // baseenv after bootstrap's wrappers complete.
    let base_namespace = env::new_environment(heap, user);
    for sym in env::frame_symbols(heap, base) {
        if let Some(binding) = env::lookup_in_frame(heap, base, sym) {
            let _ = env::define(heap, base_namespace, sym, binding.value);
        }
    }
    heap.packages.base_namespace_id = Some(base_namespace);

    register_baked_packages(heap, interner, base);
    attach_default_packages(heap, interner, base, user);
    populate_rlevel_namespaces(heap, interner);
    install_internal_wrappers(heap, interner);
    // The public ls and objects aliases share a compiled GNU closure.
    // Decode directly because file.path and readRDS themselves depend on
    // bootstrap wrappers. The namespace must exist before decoding its env.
    let (ls, _) = r_core::gnuser::decode_rds(
        heap,
        interner,
        include_bytes!("assets/packages/base/ls.rds"),
        base_namespace,
        &crate::primitives::primitive_id_for_name,
    )
    .expect("pinned base ls closure must decode");
    for name in ["ls", "objects"] {
        env::define(heap, base_namespace, interner.intern_symbol(name), ls)
            .expect("base namespace must admit the pinned ls closure");
    }
    // zzz.R's compatibility source spells the boot-time placeholder as
    // baseenv(); after the genuine namespace exists, both visible bindings
    // name the namespace object exactly as GNU's .BaseNamespaceEnv does.
    if let Some(base_namespace) = heap.packages.base_namespace_id {
        let sym = interner.intern_symbol(".BaseNamespaceEnv");
        let _ = env::define(heap, base_namespace, sym, base_namespace);
    }
    sync_base_namespace_to_baseenv(heap);
    crate::packages::refresh_package_imports(heap, interner);
    crate::packages::refresh_s3_method_tables(heap, interner, base);
    crate::packages::refresh_attached_package_environments(heap, interner, base);
    crate::packages::remove_rehomed_primitive_base_bindings(heap, interner, base);
    crate::packages::install_registered_native_symbols(heap, interner);

    // GNU starts with the default package namespaces loaded, but stats4 and
    // tools are dormant until loadNamespace/::/library asks for them. Their
    // predecoded object graphs remain identity-stable in namespace_runtime;
    // only the user-visible loaded registry is deferred.
    for package in ["stats4", "tools"] {
        heap.packages.package_registry.remove(package);
    }
    let canonical = [
        "compiler",
        "graphics",
        "utils",
        "grDevices",
        "stats",
        "datasets",
        "methods",
        "base",
    ];
    let mut order: Vec<String> = canonical
        .iter()
        .filter(|name| heap.packages.package_registry.contains_key(**name))
        .map(|name| (*name).to_string())
        .collect();
    for name in heap.packages.package_registry.keys() {
        if !order.iter().any(|known| known == name) {
            order.push(name.clone());
        }
    }
    order.retain(|name| heap.packages.package_registry.contains_key(name));
    heap.packages.loaded_namespace_order = order;
    crate::packages::seal_namespace_environments(heap, base);
    r_graphics::sync_device_bindings(heap, interner);
    user
}

/// Copy the base namespace's binding values into package:base. GNU keeps
/// independent binding cells in the two environments while the values are
/// the same implementation objects; copying values, not environments,
/// preserves exactly that observable identity lattice.
fn sync_base_namespace_to_baseenv(heap: &mut Heap) {
    let Some(base_namespace) = heap.packages.base_namespace_id else {
        return;
    };
    let Some(base) = heap.packages.base_env_id else {
        return;
    };
    for sym in env::frame_symbols(heap, base_namespace) {
        if let Some(binding) = env::lookup_in_frame(heap, base_namespace, sym) {
            let _ = env::define(heap, base, sym, binding.value);
        }
    }
}

/// GNU's .Internal-wrapped base functions are genuine closures in the base
/// namespace — rep_len is function(x, length.out) .Internal(rep_len(x,
/// length.out)) exactly as base/R/rep.R arranges, which is why formals,
/// body, and environment introspection all answer. The pure world installs
/// the same wrappers over its primitive dispatch: evaluation reaches the
/// primitive through .Internal's direct table resolution, so the wrapper
/// costs exactly one frame — matching GNU, where calling the closure is
/// the frame discipline too.
fn install_internal_wrappers(heap: &mut Heap, interner: &mut SymbolInterner) {
    use r_core::eval::eval;
    use r_core::parser::parse_native_expressions;
    const WRAPPERS: &str = concat!("rep_len <- function(x, length.out) .Internal(rep_len(x, length.out))
rep.int <- function(x, times) .Internal(rep.int(x, times))
identical <- function(x, y, num.eq = TRUE, single.NA = TRUE, attrib.as.set = TRUE, ignore.bytecode = TRUE, ignore.environment = FALSE, ignore.srcref = TRUE, extptr.as.ref = FALSE)
    .Internal(identical(x, y, num.eq, single.NA, attrib.as.set, ignore.bytecode, ignore.environment, ignore.srcref, extptr.as.ref))
file.path <- function(..., fsep = \"/\") .Internal(file.path(list(...), fsep))
loadNamespace <- function(package, lib.loc = NULL, keep.source = getOption(\"keep.source.pkgs\"), partial = FALSE, versionCheck = NULL)
    .Internal(rportLoadNamespace(package, lib.loc, versionCheck))
getNamespaceVersion <- function(ns) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) c(version = as.character(getRversion()))
    else ns[[\".__NAMESPACE__.\"]][[\"spec\"]][\"version\"]
}
suppressPackageStartupMessages <- function(expr)
    withCallingHandlers(expr, packageStartupMessage = function(c) {
        r <- findRestart(\"muffleMessage\")
        if (!is.null(r)) invokeRestart(r)
    })
attachNamespace <- function(ns, pos = 2L, ...) {
    res <- .Internal(rportAttachNamespace(ns, pos))
    pkg <- if (is.character(ns)) ns[1L] else environmentName(ns)
    if (isNamespaceLoaded(\"methods\") && !identical(pkg, \"methods\") && paste0(\"package:\", pkg) %in% search()) {
        env <- as.environment(paste0(\"package:\", pkg))
        tryCatch(methods::cacheMetaData(env, TRUE, searchWhere = env), error = function(e) NULL)
    }
    invisible(res)
}
loadedNamespaces <- function() .Internal(rportLoadedNamespaces())
isNamespaceLoaded <- function(name) .Internal(rportIsNamespaceLoaded(name))
", include_str!("assets/library.R"), "
identity <- function(x) x
dontCheck <- identity
cbind <- function(..., deparse.level = 1) .Internal(cbind(deparse.level, ...))
rbind <- function(..., deparse.level = 1) .Internal(rbind(deparse.level, ...))
summary <- function(object, ...) UseMethod(\"summary\")
plot <- function(x, y, ...) if (is.object(x)) UseMethod(\"plot\") else if (missing(y)) .Internal(plot(x, ...)) else .Internal(plot(x, y, ...))
print.AsIs <- function(x, ...) {
    cl <- oldClass(x)
    oldClass(x) <- cl[cl != \"AsIs\"]
    NextMethod(\"print\")
    invisible(x)
}
print.default <- function(x, digits = NULL, quote = TRUE, na.print = NULL, print.gap = NULL, right = FALSE, max = NULL, width = NULL, useSource = TRUE, ...) {
    missings <- c(missing(digits), missing(quote), missing(na.print), missing(print.gap), missing(right), missing(max), missing(width), missing(useSource))
    if (isS4(x) && .isMethodsDispatchOn() && all(missings) && length(list(...)) == 0L) {
        methods::show(x)
        return(invisible(x))
    }
    args <- pairlist(digits = digits, quote = quote, na.print = na.print, print.gap = print.gap, right = right, max = max, width = width, useSource = useSource, ...)
    .Internal(print.default(x, args, missings))
}
source <- function(file, local = FALSE, ..., keep.source = getOption(\"keep.source\")) {
    envir <- if (isTRUE(local)) parent.frame() else local
    if (!missing(file) && inherits(file, \"connection\")) {
        lines <- readLines(file, warn = FALSE)
        sf <- if (isTRUE(keep.source)) srcfilecopy(summary(file)$description, lines) else NULL
        parsed <- parse(text = lines, keep.source = isTRUE(keep.source), srcfile = sf)
        target <- if (is.environment(envir)) envir else .GlobalEnv
        res <- list(value = NULL, visible = FALSE)
        for (i in seq_along(parsed)) {
            res <- withVisible(eval(parsed[[i]], envir = target))
        }
        return(invisible(res))
    }
    if (missing(file)) {
        .Internal(source(local = envir, ..., keep.source = keep.source))
    } else {
        .Internal(source(file = file, local = envir, ..., keep.source = keep.source))
    }
}
environmentIsLocked <- function(env) .Internal(environmentIsLocked(env))
lockEnvironment <- function(env, bindings = FALSE) .Internal(lockEnvironment(env, bindings))
lockBinding <- function(sym, env) .Internal(lockBinding(sym, env))
unlockBinding <- function(sym, env) .Internal(unlockBinding(sym, env))
bindingIsLocked <- function(sym, env) .Internal(bindingIsLocked(sym, env))
makeActiveBinding <- function(sym, fun, env) .Internal(makeActiveBinding(sym, fun, env))
bindingIsActive <- function(sym, env) .Internal(bindingIsActive(sym, env))
activeBindingFunction <- function(sym, env) {
    if (is.character(sym)) sym <- as.name(sym)
    .Internal(activeBindingFunction(sym, env))
}
reg.finalizer <- function(e, f, onexit = FALSE) .Internal(reg.finalizer(e, f, onexit))
");
    let Some(base) = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
    else {
        return;
    };
    let Ok(expressions) = parse_native_expressions(WRAPPERS, heap, interner) else {
        return;
    };
    for expr in &expressions {
        let _ = eval(heap, interner, *expr, base);
    }
    if let Some(utils) = find_namespace_frame(heap, interner, "utils")
        && let Ok(expressions) = parse_native_expressions(
            "packageVersion <- function(pkg, lib.loc = NULL) package_version(.Internal(rportPackageVersion(pkg, lib.loc)))",
            heap,
            interner,
        )
    {
        for expression in expressions {
            let _ = eval(heap, interner, expression, utils);
        }
    }
    // GNU's pbeta is a stats-namespace closure exactly as the package
    // export arranges — the wrapper activation carrying the user's call
    // so warnings signaled inside attribute to it verbatim. The stats
    // attachment shadows base in the search chain exactly as GNU, so the
    // wrapper installs where resolution lands.
    const STATS_WRAPPERS: &str = "pbeta <- function(q, shape1, shape2, ncp = 0, lower.tail = TRUE, log.p = FALSE) .Internal(pbeta(q, shape1, shape2, ncp = ncp, lower.tail = lower.tail, log.p = log.p))
pbinom <- function(q, size, prob, lower.tail = TRUE, log.p = FALSE) .Call(C_pbinom, q, size, prob, lower.tail, log.p)
";
    if let Some(stats) = find_namespace_frame(heap, interner, "stats")
        && let Ok(exprs) = parse_native_expressions(STATS_WRAPPERS, heap, interner)
    {
        for expr in &exprs {
            let _ = eval(heap, interner, *expr, stats);
        }
        if let Some(attached) = heap
            .packages
            .namespace_runtime
            .get("stats")
            .and_then(|rt| rt.attached_env)
        {
            for name in ["pbeta", "pbinom"] {
                let sym = interner.intern_symbol(name);
                if let Some(binding) = env::lookup_in_frame(heap, stats, sym) {
                    let _ = env::define(heap, attached, sym, binding.value);
                }
            }
        }
    }
}

/// Resolve a registered package's namespace frame exactly as the
/// namespace registry arranges — absent packages answer nothing.
fn find_namespace_frame(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    name: &str,
) -> Option<ValueId> {
    heap.packages.package_registry.get(name).copied()
}

/// GNU populates package namespaces with R-level closures defined in the
/// package's own sources — modifyList, most of stats modeling, the print
/// methods. The pure world evaluates the pinned per-package R sources into
/// their namespace environments exactly as GNU's lazy-load installation
/// does: each definition binds in the namespace and closures capture it as
/// their enclosure, so namespace-internal references resolve namespace-first
/// exactly as GNU. Evaluation is best-effort at bootstrap — a definition
/// whose primitives are unimplemented stays absent, mirroring the
/// unimplemented-export surface exactly as the primitive remainder does.
fn populate_rlevel_namespaces(heap: &mut Heap, interner: &mut SymbolInterner) {
    use r_core::eval::eval;
    use r_core::parser::parse_native_expressions;
    // Base functions install into the base environment itself exactly as
    // GNU's base R sources do; package functions install into their
    // namespace environments.
    for (package, source) in crate::assets::namespace_sources() {
        let target = if package == "base" {
            heap.packages
                .base_namespace_id
                .or(heap.packages.base_env_id)
        } else {
            // Packages outside the baked-export set — compiler carries no
            // baked manifest — still install their namespace exactly as
            // GNU's load registration does: fresh frame enclosing base,
            // registered under the package name so :: resolution finds it.
            match heap.packages.package_registry.get(package).copied() {
                some @ Some(_) => some,
                None => {
                    let Some(base) = heap.packages.base_env_id else {
                        continue;
                    };
                    let namespace = r_core::env::new_environment(heap, base);
                    heap.register_loaded_namespace(package, namespace);
                    Some(namespace)
                }
            }
        };
        let Some(namespace) = target else {
            continue;
        };
        if package == "stats" {
            let roots = heap.eval.eval_roots.frame();
            let loader = roots
                .protect(heap.alloc(RObject::Primitive(crate::primitives::LAZY_PACKAGE_VARIABLE)));
            let pkg_str =
                roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("stats")])));
            for &(name, _, _) in crate::assets::STATS_LAZY_BINDINGS {
                let sym = interner.intern_symbol(name);
                let promise = crate::packages::make_lazy_variable_promise_shared(
                    heap, interner, loader, pkg_str, name, namespace,
                );
                let _ = env::define(heap, namespace, sym, promise);
            }
        }
        let Ok(expressions) = parse_native_expressions(source.as_ref(), heap, interner) else {
            continue;
        };
        for expr in &expressions {
            let _ = eval(heap, interner, *expr, namespace);
        }
        if package == "compiler" {
            // src/library/compiler/NAMESPACE. Private opcode tables and
            // compiler state stay in the closure environment, never on
            // the attached search path or the public :: surface.
            let exports = env::new_environment(heap, ValueId::EMPTY_ENV);
            for name in [
                "cmpfun",
                "cmpfile",
                "loadcmp",
                "compile",
                "disassemble",
                "enableJIT",
                "compilePKGS",
                "getCompilerOption",
                "setCompilerOptions",
            ] {
                let sym = interner.intern_symbol(name);
                if env::lookup_in_frame(heap, namespace, sym).is_some() {
                    let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
                    env::define(heap, exports, sym, target).expect("fresh compiler export");
                }
            }
            let runtime = heap
                .packages
                .namespace_runtime
                .entry(package.to_owned())
                .or_default();
            runtime.namespace_env = Some(namespace);
            runtime.exports_env = Some(exports);
        }
    }
}

/// The pinned baked-package export manifests, decoded and resolved at
/// bootstrap: every package namespace binds the exports the pinned
/// metadata declares, resolved against the base environment's bindings
/// exactly as GNU's namespace population links package code — the pure
/// world carries the implementations as base primitives, so population
/// is a name-linking pass with no code loading. Names without a base
/// binding belong to the unimplemented remainder and stay absent until
/// the primitive lands, exactly mirroring GNU's undefined-export error
/// surface at use time rather than at attach time.
fn register_baked_packages(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) {
    // Baked packages with conversion lazy databases install their real
    // namespace object lattice here. The lazy promises are deliberately in
    // place before the legacy R-level fragment pass below: those fragments
    // still overwrite the same names exactly as the current flat bootstrap
    // arrangement requires, while every otherwise missing GNU binding now
    // has its database-backed definition.
    let lexical_base = heap.packages.base_namespace_id.unwrap_or(base);
    crate::packages::initialize_baked_package_namespaces(heap, interner, lexical_base);
    crate::packages::link_primitive_namespace_bindings(heap, interner, base);
    // The registry names the base namespace, not package:base. GNU's
    // asNamespace("base") is deliberately distinct from baseenv(); the two
    // environments share implementation objects but have different lexical
    // parents and search-path roles.
    heap.register_loaded_namespace("base", lexical_base);
    let datasets = env::new_environment(heap, lexical_base);
    let attached = env::new_environment(heap, base);
    let info = env::new_environment(heap, ValueId::EMPTY_ENV);
    let name = heap.alloc(RObject::String(vec![interner.intern_string("datasets")]));
    let path = crate::packages::builtin_package_path(heap, interner, "datasets");
    let _ = env::define(heap, info, interner.intern_symbol("spec"), name);
    let _ = env::define(heap, info, interner.intern_symbol("path"), path);
    let _ = env::define(
        heap,
        datasets,
        interner.intern_symbol(".__NAMESPACE__."),
        info,
    );
    crate::packages::name_package_attachment(heap, interner, attached, datasets, "datasets");
    // GNU's lazydata arrangement exactly — every pinned dataset lives in
    // the namespace's lazydata metadata environment (accessible via :: and
    // via package:datasets attachment), NOT directly in the datasets
    // namespace frame (so datasets:::swiss errors as GNU requires).
    let lazydata = env::new_environment(heap, ValueId::EMPTY_ENV);
    let _ = env::define(heap, info, interner.intern_symbol("lazydata"), lazydata);
    for (object, _, _) in crate::datasets::OBJECTS {
        let promise = crate::packages::make_lazy_variable_promise(
            heap, interner, "datasets", object, datasets,
        );
        let sym = interner.intern_symbol(object);
        let _ = env::define(heap, lazydata, sym, promise);
        let _ = env::define(heap, attached, sym, promise);
    }
    heap.register_loaded_namespace("datasets", datasets);
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("datasets".into())
        .or_default();
    runtime.namespace_env = Some(datasets);
    runtime.attached_env = Some(attached);
    runtime.lazydata_env = Some(lazydata);
}

/// Attach the printed name exactly as GNU's environment naming — the
/// attribute chain search() reads when reporting the path.
fn name_environment(heap: &mut Heap, interner: &mut SymbolInterner, target: ValueId, label: &str) {
    let name_sym = interner.intern_symbol("name");
    let name_val = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
    let tag_obj = heap.alloc(RObject::Symbol {
        name: name_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let chain = heap.alloc(RObject::Pairlist {
        car: name_val,
        cdr: ValueId::NIL,
        tag: tag_obj,
    });
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = chain;
    }
}

/// GNU's default search path exactly as Rscript assembles it: the six
/// standard packages pre-attached between .GlobalEnv and base, with the
/// Autoloads environment ahead of base. Namespaces chain through their
/// enclosure slots in attachment order — the pure world's namespaces are
/// the attached environments directly, since implementations live in
/// base and attachment is a name-resolution shell either way.
fn attach_default_packages(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    user: ValueId,
) {
    let order = [
        "stats",
        "graphics",
        "grDevices",
        "utils",
        "datasets",
        "methods",
    ];
    let autoloads = env::new_environment(heap, base);
    name_environment(heap, interner, autoloads, "Autoloads");
    // GNU binds `.AutoloadEnv` in base to the exact "Autoloads" environment
    // attached ahead of base on the search path.
    let autoload_sym = interner.intern_symbol(".AutoloadEnv");
    let _ = env::define(heap, base, autoload_sym, autoloads);
    // Link base-ward: each package's enclosure is the next environment
    // down the chain exactly as GNU's attach ordering arranges.
    let mut chain_envs: Vec<ValueId> = Vec::new();
    for package in order {
        let attached = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.attached_env)
            .or_else(|| heap.packages.package_registry.get(package).copied());
        if let Some(ns) = attached {
            chain_envs.push(ns);
        }
    }
    chain_envs.push(autoloads);
    chain_envs.push(base);
    // user -> stats -> graphics -> ... -> methods -> Autoloads -> base
    let mut head = user;
    for window in chain_envs.windows(2) {
        let (env, next) = (window[0], window[1]);
        if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(env) {
            *enclos = next;
        }
        let _ = head;
        head = env;
    }
    if let Some(first) = chain_envs.first()
        && let Some(RObject::Environment { enclos, .. }) = heap.object_mut(user)
    {
        *enclos = *first;
    }
}

/// `.Options` — GNU's object form of the live options store, rebound in
/// baseenv after every mutation exactly as do_options arranges.
pub fn sync_dot_options(heap: &mut Heap, interner: &mut SymbolInterner) {
    let items: Vec<ValueId> = heap.eval.options.iter().map(|(_, v)| *v).collect();
    let names: Vec<r_core::intern::InternedStr> = heap
        .eval
        .options
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let result = heap.alloc(RObject::List(items));
    let names_vec = heap.alloc(RObject::String(names));
    let named = r_core::prim::copy_with_attrib(heap, interner, result, "names", names_vec)
        .unwrap_or(result);
    if let Some(base) = heap.packages.base_env_id {
        let sym = interner.intern_symbol(".Options");
        let _ = env::define_unlocked_internal(heap, base, sym, named);
    }
    if let Some(base_namespace) = heap.packages.base_namespace_id {
        let sym = interner.intern_symbol(".Options");
        let _ = env::define_unlocked_internal(heap, base_namespace, sym, named);
    }
}

#[cfg(test)]
mod tests {
    use super::Session;

    #[test]
    fn abort_restart_unwinds_without_signalling_an_error_and_leaves_session_usable() {
        let mut session = Session::new();
        for invocation in [
            r#"try(invokeRestart("abort"), silent = TRUE)"#,
            r#"tryInvokeRestart("abort")"#,
            r#"invokeRestart(findRestart("abort"))"#,
        ] {
            let full = session.eval_full(&format!(
                r#"tryCatch(withRestarts({invocation}, retry=identity),
                      condition=function(c) cat("caught"),
                      finally=cat("cleanup"))
                   cat("after")"#
            ));
            assert_eq!(full.output, "cleanup");
            assert!(full.error.is_some());
            assert_eq!(
                session.eval_script("length(computeRestarts())").unwrap(),
                "[1] 1\n"
            );
        }
    }

    #[test]
    fn restart_order_handler_scope_and_registration_rollback() {
        let mut session = Session::new();
        let full = session.eval_full(
            r#"
            withRestarts(invokeRestart("first"),
                first=function() invokeRestart("second", 23), second=identity)
            tryCatch(withRestarts(NULL, leaked=identity, fail=stop("spec")),
                     error=function(e) NULL)
            stopifnot(is.null(findRestart("leaked")))
            r <- findRestart("abort")
            stopifnot(isRestart(r), identical(unclass(r), list("abort", NULL)),
                      is.null(restartDescription(r)))
        "#,
        );
        assert!(full.error.is_none(), "{}", full.output);
        assert!(full.output.starts_with("[1] 23\n"), "{}", full.output);
    }

    #[test]
    fn embedded_base_assignments_are_installed() {
        use r_core::{env, object::RObject, parser::parse_native_expressions};

        let mut session = Session::new();
        let namespace = session.heap.packages.base_namespace_id.unwrap();
        let (_, source) = crate::assets::namespace_sources()
            .find(|(name, _)| *name == "base")
            .unwrap();
        let assignments = super::with_bootstrap_stack(|| {
            parse_native_expressions(&source, &mut session.heap, &mut session.interner)
        })
        .expect("embedded base source must parse");
        let heap = &session.heap;
        let mut missing = Vec::new();
        let mut checked = 0;
        for mut expr in assignments {
            // Chained assignments install every left-hand symbol.
            while let Some(RObject::Language { car, cdr, .. }) = heap.object(expr) {
                let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
                    break;
                };
                if !matches!(session.interner.symbol_name(*name), "<-" | "=") {
                    break;
                }
                let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(*cdr) else {
                    break;
                };
                if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                    checked += 1;
                    if env::lookup_in_frame(heap, namespace, *name).is_none() {
                        missing.push(session.interner.symbol_name(*name));
                    }
                }
                let Some(RObject::Pairlist { car, .. }) = heap.object(*cdr) else {
                    break;
                };
                expr = *car;
            }
        }
        assert!(checked > 0, "no base assignments found");
        assert!(missing.is_empty(), "unbound base definitions: {missing:?}");
    }

    #[test]
    fn lazy_stats_overlays_stay_light_and_force_cleanly() {
        use r_core::{env, object::RObject};

        let mut session = Session::new();
        assert!(
            crate::assets::STATS_LAZY_BINDINGS.len() >= 400,
            "expected >=400 lazy stats overlays, got {}",
            crate::assets::STATS_LAZY_BINDINGS.len()
        );
        // Keeping stats overlays lazy saves >100k startup Ncells so heavy S4
        // browser sessions fit comfortably within the 500,000-node budget.
        let startup_live = session.heap.live_count();
        assert!(
            startup_live < 200_000,
            "startup live Ncells unexpectedly high: {startup_live}"
        );
        let stats_ns = session.heap.packages.package_registry["stats"];
        for &(name, _, _) in crate::assets::STATS_LAZY_BINDINGS {
            let sym = session.interner.intern_symbol(name);
            let binding = env::lookup_in_frame(&session.heap, stats_ns, sym)
                .unwrap_or_else(|| panic!("missing lazy stats binding '{name}'"));
            let forced = r_core::eval::force_if_promise(
                &mut session.heap,
                &mut session.interner,
                binding.value,
            )
            .unwrap_or_else(|err| panic!("failed forcing lazy stats binding '{name}': {err:?}"));
            assert!(
                matches!(session.heap.object(forced), Some(RObject::Closure { .. })),
                "expected closure for lazy stats binding '{name}'"
            );
        }
    }

    #[test]
    fn dataset_attachment_shares_the_namespace_promise() {
        use r_core::{env, id::ValueId, object::RObject};

        let mut session = Session::new();
        let symbol = session.interner.intern_symbol("iris");
        let runtime = &session.heap.packages.namespace_runtime["datasets"];
        let binding = |frame| {
            env::lookup_in_frame(&session.heap, frame, symbol)
                .unwrap()
                .value
        };
        let promise = binding(runtime.lazydata_env.unwrap());
        assert_eq!(promise, binding(runtime.attached_env.unwrap()));
        let cached = |session: &Session| match session.heap.object(promise) {
            Some(RObject::Promise { value, .. }) => *value,
            _ => panic!("expected a lazy dataset"),
        };
        assert_eq!(cached(&session), ValueId::UNBOUND);
        session
            .eval_script("stopifnot(nrow(datasets::iris) == 150L)")
            .unwrap();
        let original = cached(&session);
        assert_ne!(original, ValueId::UNBOUND);
        session
            .eval_script("iris[1,1] <- -1; stopifnot(datasets::iris[1,1] == 5.1)")
            .unwrap();
        assert_eq!(cached(&session), original);
    }

    /// GNU collates the public assign() wrapper before zzz.R, so zzz.R's
    /// prototype tables are populated through that wrapper; do_args then
    /// uses `.ArgsEnv`/`.GenericArgsEnv` for primitive formals and gives
    /// the display shell R_GlobalEnv as its environment.
    #[test]
    fn primitive_args_prototypes_are_populated_and_visible_to_args() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
stopifnot(identical(length(ls(base::.ArgsEnv, all.names=TRUE)), 87L))
stopifnot(identical(length(ls(base::.GenericArgsEnv, all.names=TRUE)), 99L))
stopifnot(exists('UseMethod', envir=base::.ArgsEnv, inherits=FALSE))
stopifnot(exists('sum', envir=base::.GenericArgsEnv, inherits=FALSE))
stopifnot(identical(names(formals(args(base::sum))), c('...', 'na.rm')))
stopifnot(identical(names(formals(args(base::length))), 'x'))
stopifnot(identical(names(formals(args(base::c))), '...'))
stopifnot(identical(environment(args(base::sum)), globalenv()))
"#,
            )
            .expect("primitive args prototype regression");
    }

    #[test]
    fn ifelse_forces_only_selected_branches_and_keeps_test_attributes() {
        let mut session = Session::new();
        let full = session.eval_full(
            r#"
stopifnot(identical(ifelse(TRUE, 3L, stop("unused")), 3L),
          identical(ifelse(FALSE, stop("unused"), "selected"), "selected"),
          identical(ifelse(NA, stop("unused"), stop("unused")), NA),
          identical(ifelse(logical(), stop("unused"), stop("unused")), logical()),
          identical(ifelse(c(a = TRUE, b = NA, c = FALSE), 1L, 2L),
                    c(a = 1L, b = NA_integer_, c = 2L)))
"#,
        );
        assert_eq!(full.error, None);
    }

    #[test]
    fn parentheses_make_assignment_and_invisible_values_visible() {
        let mut session = Session::new();
        let full = session.eval_full("(x <- 42L); (invisible(x)); { invisible(x) }");
        assert_eq!(full.error, None);
        assert_eq!(full.stdout, "[1] 42\n[1] 42\n");
        assert!(!full.visible);
    }

    /// GNU seeds the complete parse-retention option family before user
    /// code runs: parse data defaults TRUE, the package knobs follow their
    /// exact "yes" environment flags, and restoring options() never turns
    /// a previously absent value into an attempted mandatory-option delete.
    #[test]
    fn startup_parse_option_family_restoration_regression() {
        {
            let session = Session::new();
            let logical_option = |name: &str| {
                session
                    .heap
                    .eval
                    .options
                    .iter()
                    .find(|(key, _)| key == name)
                    .and_then(|(_, value)| match session.heap.object(*value) {
                        Some(r_core::object::RObject::Logical(values)) => {
                            values.first().map(|value| *value != 0)
                        }
                        _ => None,
                    })
            };
            assert_eq!(logical_option("keep.source"), Some(false));
            assert_eq!(
                logical_option("keep.source.pkgs"),
                Some(super::startup_env_flag("R_KEEP_PKG_SOURCE"))
            );
            assert_eq!(logical_option("keep.parse.data"), Some(true));
            assert_eq!(
                logical_option("keep.parse.data.pkgs"),
                Some(super::startup_env_flag("R_KEEP_PKG_PARSE_DATA"))
            );
        }

        let mut session = Session::new();
        let script = r#"
for (nm in c('keep.source', 'keep.source.pkgs', 'keep.parse.data', 'keep.parse.data.pkgs'))
    stopifnot(is.logical(getOption(nm)), length(getOption(nm)) == 1L)
op <- options(keep.source=TRUE,
              keep.source.pkgs=!getOption('keep.source.pkgs'),
              keep.parse.data=FALSE,
              keep.parse.data.pkgs=!getOption('keep.parse.data.pkgs'))
stopifnot(identical(op$keep.source, FALSE), identical(op$keep.parse.data, TRUE))
stopifnot(identical(getOption('keep.parse.data'), FALSE))
options(op)
stopifnot(identical(getOption('keep.source'), FALSE),
          identical(getOption('keep.parse.data'), TRUE),
          identical(getOption('keep.source.pkgs'), op$keep.source.pkgs),
          identical(getOption('keep.parse.data.pkgs'), op$keep.parse.data.pkgs))
"#;
        session
            .eval_script(script)
            .expect("startup parse option restoration regression");
    }

    /// GNU's UseMethod rematching exactly — the method re-matches the
    /// caller's original arguments in supplied order with original tags,
    /// the generic's locals never leaking and every argument evaluating
    /// exactly once through the shared promise lattice.
    #[test]
    fn usemethod_forwards_supplied_arguments_exactly() {
        let mut session = Session::new();
        let script = r#"
g <- function(x, b=5, k=2, ...) { unused_local <- 17; UseMethod('g') }
g.foo <- function(object,b=10,k=11,...) c(b,k,length(list(...)))
i<-0L
f<-function(){i<<-i+1L; structure(1,class='foo')}
stopifnot(identical(as.numeric(g(f(),k=4)),c(10,4,0)),i==1L,identical(as.numeric(g(f(),6,9,z=1)),c(6,9,1)),i==2L)
`[.foo` <- function(x,i,...) 7
stopifnot(f()[stop('unused')] == 7, i==3L)
"#;
        session
            .eval_script(script)
            .expect("supplied forwarding regression");
    }

    /// GNU GetObject reads the original promargs lattice, never the
    /// generic frame's current bindings: assignment before UseMethod changes
    /// neither the dispatch object nor the arguments rematched into the
    /// method, while ordinary locals still do not forward.
    #[test]
    fn usemethod_dispatch_ignores_generic_frame_mutation() {
        let mut session = Session::new();
        let script = r#"
g <- function(x, y=2, ...) { x <- 99; y <- 98; z <- 97; UseMethod('g') }
g.foo <- function(object, y=10, z=20, ...) c(object, y, z)
stopifnot(identical(g(structure(1, class='foo'), y=3), c(1, 3, 20)))
h <- function(a, ...) { a <- 99; UseMethod('h') }
h.foo <- function(object, ...) object
stopifnot(identical(h(structure(1, class='foo')), structure(1, class='foo')))
"#;
        session
            .eval_script(script)
            .expect("UseMethod original-promargs regression");
    }

    /// GNU do_usemethod is NORET after successful dispatch: the method's
    /// value unwinds the generic activation directly, statements after
    /// UseMethod never execute even when the call is nested in control
    /// forms, method visibility survives, and both generic and method
    /// on.exit chains run in unwinding order. Oracle probe:
    /// /tmp/rport-r18-usemethod-oracle-probe.R.
    #[test]
    fn usemethod_method_return_is_nonlocal_regression() {
        let mut session = Session::new();
        let script = r#"
trace <- character()
f <- function(x) { trace <<- c(trace, 'generic-before'); UseMethod('f'); trace <<- c(trace, 'generic-after'); 'generic-value' }
f.a <- function(x) { trace <<- c(trace, 'method'); 'method-value' }
stopifnot(identical(f(structure(1, class='a')), 'method-value'),
          identical(trace, c('generic-before', 'method')))
trace <- character()
g <- function(x) { trace <<- c(trace,'before'); if (TRUE) { UseMethod('g') }; trace <<- c(trace,'after'); 'generic' }
g.a <- function(x) { trace <<- c(trace,'method'); 'method' }
stopifnot(identical(g(structure(1, class='a')), 'method'),
          identical(trace, c('before', 'method')))
h <- function(x) { UseMethod('h'); 'generic-visible-tail' }
h.a <- function(x) invisible('hidden-method')
vis <- withVisible(h(structure(1, class='a')))
stopifnot(identical(vis$value, 'hidden-method'), identical(vis$visible, FALSE))
trace <- character()
x <- function(v) { on.exit(trace <<- c(trace,'generic-exit')); UseMethod('x'); trace <<- c(trace,'after') }
x.a <- function(v) { on.exit(trace <<- c(trace,'method-exit')); trace <<- c(trace,'method-body'); 'ok' }
stopifnot(identical(x(structure(1,class='a')), 'ok'),
          identical(trace, c('method-body', 'method-exit', 'generic-exit')))
"#;
        session
            .eval_script(script)
            .expect("UseMethod nonlocal-return regression");
    }

    /// GNU's internally generic logical/vector coercions exactly: factors
    /// decode through their logical level labels, attributes stay stripped
    /// in the primitive fallback, and user as.logical methods return their
    /// verbatim object. Oracle probe: /tmp/rport-r18-factor-coercion-oracle.R.
    #[test]
    fn factor_logical_coercion_internal_dispatch_regression() {
        let mut session = Session::new();
        let script = r#"
x <- factor(c('FALSE','TRUE','maybe',NA))
expected <- c(FALSE, TRUE, NA, NA)
stopifnot(identical(as.logical(x), expected),
          identical(as.vector(x, 'logical'), expected),
          identical(as.logical(ordered(c('FALSE','TRUE'))), c(FALSE, TRUE)))
xn <- factor(c(a='FALSE',b='TRUE'), levels=c('FALSE','TRUE'))
stopifnot(identical(as.logical(xn), c(FALSE, TRUE)), is.null(names(as.logical(xn))))
as.logical.keep <- function(x, ...) structure(TRUE, names='method', note=9L)
ans <- as.logical(structure('tRuE', class='keep'))
stopifnot(identical(names(ans), 'method'), identical(attr(ans, 'note'), 9L))
i <- 0L
side <- function() { i <<- i + 1L; structure('TRUE', class='missing-method-class') }
stopifnot(identical(as.logical(side()), TRUE), i == 1L)
"#;
        session
            .eval_script(script)
            .expect("factor logical coercion regression");
    }

    /// GNU's 2.12.0 `[[<-.factor` lattice exactly: character labels match
    /// back to integer codes before the classless single-element write,
    /// factor replacement values decode through their own levels, invalid
    /// labels warn and become missing, and names/levels/class restore.
    /// Oracle probe: /private/tmp/rport-regtests1b-r19-artifacts/probes/
    /// factor_replace_lattice_probe.R.
    #[test]
    fn factor_double_bracket_replacement_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
z0 <- z <- factor(c('Two','Two','Three'), levels=c('One','Two','Three'))
names(z0) <- names(z) <- c('p','q','r')
z[[2]] <- 'One'
stopifnot(typeof(z) == 'integer', identical(as.integer(unclass(z)), c(2L,1L,3L)),
          identical(levels(z), c('One','Two','Three')), identical(names(z), c('p','q','r')))
z[[2]] <- 'Two'
stopifnot(identical(z, z0))
z[[2]] <- factor('One', levels=c('One','Two'))
stopifnot(identical(as.integer(unclass(z)), c(2L,1L,3L)))
warn <- NULL
w <- withCallingHandlers({
  zz <- z0
  zz[[2]] <- 'bad'
  zz
}, warning=function(w) { warn <<- conditionMessage(w); invokeRestart('muffleWarning') })
stopifnot(identical(as.integer(unclass(w)), c(2L,NA_integer_,3L)),
          identical(warn, 'invalid factor level, NA generated'))
"#;
        session
            .eval_script(script)
            .expect("factor double-bracket replacement GNU oracle regression");
    }

    /// GNU native-byte concatenation and useBytes substitution exactly:
    /// ASCII padding around unknown-marked invalid bytes concatenates
    /// byte-wise without U+FFFD laundering, and literal byte substitution
    /// preserves the surviving bytes and unknown encoding. Oracle probes:
    /// /tmp/rport-r18-encoding-steps.R and summary-names-probe.R.
    #[test]
    fn invalid_native_bytes_survive_paste_and_usebytes_gsub_regression() {
        let mut session = Session::new();
        let script = r#"
x <- '\xca'
p <- paste0('     ', x)
stopifnot(identical(charToRaw(p), as.raw(c(0x20,0x20,0x20,0x20,0x20,0xca))),
          identical(Encoding(p), 'unknown'))
g <- gsub(' ', '', p, useBytes=TRUE)
stopifnot(identical(charToRaw(g), charToRaw(x)), identical(g, x),
          identical(Encoding(g), 'unknown'))
stopifnot(identical(sub('a', '\\U', 'a', useBytes=TRUE), 'U'),
          identical(sub('a', '\\Ufoo', 'a', useBytes=TRUE), 'Ufoo'),
          identical(sub('a', '\\Ufoo', 'a', fixed=TRUE, useBytes=TRUE), '\\Ufoo'),
          identical(sub('a', 'x\\', 'a', fixed=TRUE, useBytes=TRUE), 'x\\'),
          identical(sub('a', '\\Ufoo', 'a', perl=TRUE, useBytes=TRUE), 'foo'))
u8 <- rawToChar(as.raw(c(195L, 169L))); Encoding(u8) <- 'UTF-8'
native <- u8; Encoding(native) <- 'unknown'
lat1 <- rawToChar(as.raw(233L)); Encoding(lat1) <- 'latin1'
mixed <- paste(native, lat1)
stopifnot(identical(charToRaw(mixed), as.raw(c(195L, 169L, 32L, 195L, 169L))),
          identical(Encoding(mixed), 'unknown'))
DF <- data.frame(a = 1:3, b = 4:6)
nm <- names(DF) <- c('\xca', '\xcb')
cn <- gsub(' ', '', colnames(summary(DF)), useBytes = TRUE)
stopifnot(identical(cn, nm))
"#;
        session
            .eval_script(script)
            .expect("invalid native-byte paste/gsub regression");
    }

    /// GNU unlist copies character CHARSXPs rather than decoding them, so
    /// invalid unknown-marked native bytes and per-element encoding marks
    /// survive flattening. Byte-oriented POSIX substitution scans the same
    /// bytes: anchored padding removal, captures, classes, alternation,
    /// repetition, dot-newline matching, and empty-pattern insertion all
    /// agree with the oracle while preserving the unknown output mark.
    /// Oracle probes: /private/tmp/rport-regtests1b-r19-artifacts/probes/
    /// unlist_encoding_probe.R and posix_usebytes_probe.R.
    #[test]
    fn invalid_native_bytes_survive_unlist_and_posix_usebytes_regression() {
        let mut session = Session::new();
        let script = r#"
x <- '\xca'
y <- '\xcb'
u <- unlist(list(x, y))
stopifnot(identical(u, c(x, y)), identical(Encoding(u), c('unknown', 'unknown')))
p <- paste0('  ', x, 'ab ab')
strip <- gsub('^ +', '', p, useBytes = TRUE)
stopifnot(identical(charToRaw(strip), as.raw(c(0xca, 0x61, 0x62, 0x20, 0x61, 0x62))),
          identical(Encoding(strip), 'unknown'))
stopifnot(identical(sub('(a)(b)', '\\2\\1', 'zabz', useBytes = TRUE), 'zbaz'),
          identical(sub('a.b', 'X', 'a\nb', useBytes = TRUE), 'X'),
          identical(gsub('', 'x', 'abc', useBytes = TRUE), 'xaxbxcx'))
nm <- c(x, y)
plain <- data.frame(a = 1:3, b = 4:6)
names(plain) <- nm
m <- as.matrix(plain)
stopifnot(identical(colnames(m), nm))
DF <- data.frame(a = 1:3, m = I(m))
cn <- gsub(' ', '', colnames(summary(DF)), useBytes = TRUE)
stopifnot(identical(cn, c('a', paste('m.', nm, sep = '', collapse = ''))))
"#;
        session
            .eval_script(script)
            .expect("invalid native-byte unlist/POSIX useBytes regression");
    }

    /// GNU's octmode/hexmode bitwise lattice exactly: Ops dispatch reaches
    /// the base methods even over zero-length operands, character operands
    /// parse through strtoi in the mode base, bitw* answers integer(0) for
    /// empty inputs, and every method result preserves the mode class.
    /// Oracle probe: pinned R bac583951b728e97b9786804d3b4081f0fe18df5,
    /// /tmp/rport-r18-oracle-octmine.R.
    #[test]
    fn octmode_hexmode_bitwise_dispatch_regression() {
        let mut session = Session::new();
        let script = r#"
o0 <- as.octmode(integer(0))
stopifnot(identical(o0, o0 & '400'), identical(o0, '400' & o0),
          identical(o0, o0 | '400'), identical(o0, !o0))
on <- as.octmode(c(8L, 511L, NA_integer_))
stopifnot(identical(on & '400', as.octmode(c(0L, 256L, NA_integer_))),
          identical(on | '400', as.octmode(c(264L, 511L, NA_integer_))),
          identical(!on, as.octmode(c(-9L, -512L, NA_integer_))))
h0 <- as.hexmode(integer(0))
stopifnot(identical(h0, h0 & 'ff'), identical(h0, !h0))
hn <- as.hexmode(c(16L, 255L, NA_integer_))
stopifnot(identical(hn & 'ff', as.hexmode(c(16L, 255L, NA_integer_))),
          identical(!as.hexmode(16L), as.hexmode(-17L)))
stopifnot(identical(bitwAnd(integer(0), 1L), integer(0)),
          identical(bitwAnd(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(0L, 256L, NA_integer_, 256L)),
          identical(bitwOr(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(264L, 511L, NA_integer_, -1L)),
          identical(bitwXor(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(264L, 255L, NA_integer_, -257L)),
          identical(bitwNot(c(0L, 8L, NA_integer_, -1L)),
                    c(-1L, -9L, NA_integer_, 0L)),
          identical(bitwShiftL(c(1L, NA_integer_), c(0L, 31L, 2L)),
                    c(1L, NA_integer_, 4L)),
          identical(bitwShiftR(-1L, 1L), 2147483647L))
stopifnot(identical(strtoi(character(0), 8L), integer(0)),
          identical(strtoi(c('0','7','10','400','777','8','',NA,' 400','400 ','+400','-400','0x10','010'), 8L),
                    c(0L,7L,8L,256L,511L,NA_integer_,NA_integer_,NA_integer_,256L,NA_integer_,256L,-256L,NA_integer_,8L)),
          identical(strtoi(c('0','f','ff','0xff','g',' ff','ff ','+ff','-ff'), 16L),
                    c(0L,15L,255L,255L,NA_integer_,255L,NA_integer_,255L,-255L)))
"#;
        session
            .eval_script(script)
            .expect("octmode/hexmode bitwise regression");
    }

    /// GNU's warning-condition newline discipline exactly — mathlib
    /// warnings carry no trailing newline inside conditionMessage; the
    /// data-frame column arrangement unnames atomic columns at every
    /// length; non-Euclidean cmdscale answers GNU's additive constant
    /// exactly through the faer eigen lattice.
    #[test]
    fn warning_newline_unname_and_cmdscale_add_constant() {
        let mut session = Session::new();
        let script = r#"
q <- c(0, 2.5e-312, 1.6e-310, 8e-311, 0.5, 1, NA_real_)
w <- tryCatch(pbeta(q, 1e-15, 1), warning=function(w) w)
msg <- conditionMessage(w)
stopifnot(substr(msg, nchar(msg), nchar(msg)) != "\n")
df <- data.frame(x = 1:6)
df$y <- c(a=10, b=20, c=30, d=40, e=50, f=60)
stopifnot(is.null(names(df$y)), identical(as.numeric(df$y), c(10,20,30,40,50,60)))
df$z <- c(p=1, q=2)
stopifnot(is.null(names(df$z)), identical(as.numeric(df$z), c(1,2,1,2,1,2)))
inner <- data.frame(a=1:2, b=3:4)
err <- tryCatch({ df$w <- inner; "no error" }, error=function(e) conditionMessage(e))
stopifnot(err == "replacement has 2 rows, data has 6")
m <- matrix(c(0,1,2,5, 1,0,1,2, 2,1,0,1, 5,2,1,0), 4)
c2 <- cmdscale(as.dist(m), k = 2, eig = TRUE, add = TRUE)
stopifnot(abs(c2$ac - 2*sqrt(2)) < 1e-6)
e <- eigen(matrix(c(0,-1,1,0),2), symmetric=FALSE)
stopifnot(is.complex(e$values), abs(Mod(e$values[1]) - 1) < 1e-12)
A <- matrix(c(2,1,1,3,0,1,4,2,1),3)
e3 <- eigen(A, symmetric=FALSE)
stopifnot(max(abs(A %*% e3$vectors - e3$vectors %*% diag(e3$values))) < 1e-9)
"#;
        session
            .eval_script(script)
            .expect("warning/unname/cmdscale regression");
    }

    #[test]
    fn srcref_spans_keep_flag_and_mlm_data_env() {
        let mut session = Session::new();
        let script = r#"
e <- parse(text='\tβ <- 3;  v', keep.source=TRUE)
refs <- attr(e, "srcref")
stopifnot(identical(as.integer(refs[[1]]), c(1L,2L,1L,8L,9L,14L,1L,1L)))
stopifnot(identical(as.integer(refs[[2]]), c(1L,12L,1L,12L,18L,18L,1L,1L)))
stopifnot(identical(as.integer(attr(e, "wholeSrcref")), c(1L,0L,2L,0L,0L,0L,1L,2L)))
sf <- attr(e, "srcfile")
stopifnot(identical(class(sf), c("srcfilecopy", "srcfile")))
stopifnot(identical(parent.env(sf), emptyenv()))
stopifnot(is.null(attr(parse(text='a', keep.source=FALSE), "srcref")))
stopifnot(is.null(attr(parse(text='a'), "srcref")))
b <- parse(text='{\n  aa\n}', keep.source=TRUE)[[1]]
srb <- attr(b, "srcref")
stopifnot(length(srb) == 2, identical(as.integer(srb[[1]]), c(1L,1L,1L,1L,1L,1L,1L,1L)))
stopifnot(identical(as.integer(srb[[2]]), c(2L,3L,2L,4L,3L,4L,2L,2L)))
e1 <- parse(text='x\ny\nz', n=1, keep.source=TRUE)
stopifnot(length(e1) == 1)
stopifnot(identical(as.integer(attr(parse(text='x<-ββ', keep.source=TRUE), 'srcref')[[1]]), c(1L,1L,1L,7L,1L,5L,1L,1L)))
y1 <- c(1, 2, 3, 4, 5, 6)
y2 <- c(2, 3, 2, 5, 6, 7)
g <- factor(c("a", "a", "a", "b", "b", "b"))
m <- manova(cbind(y1, y2) ~ g)
stopifnot(identical(class(m), c("manova", "maov", "aov", "mlm", "lm")))
stopifnot(all(round(as.vector(coef(m)), 4) == c(2, 3, 2.3333, 3.6667)))
stopifnot(identical(dim(coef(m)), c(2L, 2L)), m$rank == 2L, m$df.residual == 4L)
d <- data.frame(yy1 = 1:6, yy2 = 7:12, gg = factor(rep(c("a","b"), each=3)))
md <- manova(cbind(yy1, yy2) ~ gg, data = d)
stopifnot(inherits(md, "manova"), nrow(md$model) == 6, identical(dim(coef(md)), c(2L, 2L)))
err <- tryCatch(manova(y1 ~ g), error=function(e) conditionMessage(e))
stopifnot(err == "need multiple responses")
x1 <- c(1,2,3,4); x2 <- x1 * 2
mm <- lm(cbind(c(1,2,3,4), c(5,4,3,2)) ~ x1 + x2)
stopifnot(inherits(mm, "mlm"), sum(is.na(coef(mm))) == 2)
stopifnot(identical(as.integer(attr(parse(text='a; b; c', n=1, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,1L,2L,0L,2L,1L,1L)))
stopifnot(identical(as.integer(attr(parse(text='a; b; c', n=2, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,1L,5L,0L,5L,1L,1L)))
stopifnot(identical(as.integer(attr(parse(text='a\n\n\nb', n=1, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,2L,0L,0L,0L,1L,2L)))
stopifnot(length(parse(text='a;b;c', n=-1, keep.source=TRUE)) == 3)
stopifnot(length(parse(text='a;b', n=NA, keep.source=TRUE)) == 2)
e0 <- parse(text='a', n=0, keep.source=TRUE)
stopifnot(length(e0) == 0, is.null(attr(e0, 'wholeSrcref')))
cr <- parse(text='a\r\nb', keep.source=TRUE)
stopifnot(identical(as.integer(attr(cr, 'srcref')[[2]]), c(2L,1L,2L,1L,1L,1L,2L,2L)))
ew <- parse(text='  \n ', keep.source=TRUE)
stopifnot(length(ew) == 0, length(attr(ew, 'srcref')) == 0, !is.null(attr(ew, 'wholeSrcref')))
stopifnot(is.null(attr(parse(text='a', keep.source=TRUE, srcfile=NULL), 'srcref')))
cc_err <- tryCatch(complete.cases(1:3, 1:2), error=function(e) conditionMessage(e))
stopifnot(cc_err == "not all arguments have the same length")
stopifnot(identical(complete.cases(c(1,NA,3)), c(TRUE,FALSE,TRUE)))
um <- lm(matrix(c(1:6, 2:7), 6, 2) ~ factor(rep(c("a","b"), each=3)))
stopifnot(is.null(colnames(coef(um))))
"#;
        session.eval_script(script).expect("srcref/mlm regression");
    }

    /// GNU's nlm admission and derivative contract exactly — nonfinite
    /// parameters reject before the objective runs, analytic derivatives
    /// must hold shape on every evaluation once armed, oversized problems
    /// reject at admission, and the spline backends validate their lattice
    /// rather than panic. match.arg reads the true caller closure through
    /// UseMethod and nested wrappers exactly as the oracle arranges.
    #[test]
    fn nlm_admission_derivative_contract_and_spline_validation() {
        let mut session = Session::new();
        let script = r#"
quad <- nlm(function(x) (x-3)^2 + 1, 0, hessian=TRUE)
stopifnot(abs(quad$estimate - 3) < 1e-6, abs(quad$minimum - 1) < 1e-9, quad$code == 1L)
stopifnot(identical(dim(quad$hessian), c(1L,1L)))
unb <- nlm(function(x) -x, 0, stepmax=3)
stopifnot(unb$estimate == 16, unb$minimum == -16, unb$code == 5L, unb$iterations == 6L)
e1 <- tryCatch(nlm(function(x) (x-3)^2, c(0, NA)), error=function(e) conditionMessage(e))
stopifnot(e1 == "missing value in parameter")
e2 <- tryCatch(nlm(function(x) (x-3)^2, c(0, Inf)), error=function(e) conditionMessage(e))
stopifnot(e2 == "missing value in parameter")
e3 <- tryCatch(nlm(function(x) sum(x^2), rep(0, 20000)), error=function(e) conditionMessage(e))
stopifnot(e3 == "dimensions too large in nlm")
shrink <- function(x) {
    if (x[1] == 0) structure((x-3)^2 + 1, gradient = 2*(x-3))
    else (x-3)^2 + 1
}
e4 <- tryCatch(nlm(shrink, 0), error=function(e) conditionMessage(e))
stopifnot(e4 == "invalid gradient length in 'nlm' optimizer")
shrink2 <- function(x) {
    if (x[1] == 0) structure((x-3)^2 + 1, gradient = 2*(x-3))
    else structure((x-3)^2 + 1, gradient = c(2*(x-3), 0))
}
e5 <- tryCatch(nlm(shrink2, 0), error=function(e) conditionMessage(e))
stopifnot(e5 == "invalid gradient length in 'nlm' optimizer")
stopifnot(identical(nlm(function(x) (x-3)^2 + 1, 0L)$code, quad$code))
serr1 <- tryCatch(stats:::.spline_eval(c(0,0,1,1), c(1), 0.5, 0L), error=function(e) conditionMessage(e))
stopifnot(grepl("knot", serr1))
serr2 <- tryCatch(stats:::.spline_eval(c(0,0,0,0,0.5,1,1,1,1), rep(1,5), 0.5, -1L), error=function(e) conditionMessage(e))
stopifnot(grepl("non-negative", serr2))
nanv <- stats:::.spline_eval(c(0,0,0,0,0.5,1,1,1,1), rep(1,5), NA_real_, 0L)
stopifnot(is.nan(nanv))
x <- c(0,1,1,2,4,6,8,10); y <- c(2,1,4,0,5,2,3,1); w <- c(1,2,1,2,3,1,1,2)
f <- smooth.spline(x, y, w, spar=.6)
stopifnot(abs(f$y[1] - 1.8004739) < 1e-6, abs(f$df - 2.439225) < 1e-4)
p <- predict(f, c(0.5, 3))
stopifnot(abs(p$y[1] - 1.9362833) < 1e-6, abs(p$y[2] - 2.6121667) < 1e-6)
pe <- predict(f, c(-2, 12))
stopifnot(abs(pe$y[1] - 1.257512) < 1e-5)
pd <- predict(f, c(0.5, 3), deriv=1)
stopifnot(abs(pd$y[1] - 0.27189009) < 1e-6)
t1 <- tryCatch(smooth.spline(1:3, 1:3), error=function(e) conditionMessage(e))
stopifnot(t1 == "need at least four unique 'x' values")
inner <- function(type = c("xx","yy")) match.arg(type)
outer <- function(type = c("zz","ww")) inner()
stopifnot(identical(outer(), "xx"))
g2 <- function(obj) UseMethod("g2")
g2.foo <- function(object, type = c("aa","bb")) match.arg(type)
stopifnot(identical(g2(structure(1, class="foo")), "aa"))
xy <- xy.coords(list(x=1:2, y=3:4))
stopifnot(identical(xy$x, c(1,2)), identical(xy$y, c(3,4)))
stopifnot(identical(strsplit("abc", NULL)[[1]], c("a","b","c")))
"#;
        session
            .eval_script(script)
            .expect("nlm/spline/matcharg regression");
    }
    /// GNU's encoding lattice exactly — per-element CHARSXP marks immutable
    /// once assigned, rawToChar answering unknown even over valid UTF-8,
    /// bytes marks surviving c()/extraction/serialize roundtrips, distinct
    /// invalid byte sequences never identical, overlong forms rejected,
    /// and latin1 counting one character per byte.
    #[test]
    fn encoding_marks_durable_regression() {
        let mut session = Session::new();
        let script = r#"
a <- 'é'
b <- rawToChar(charToRaw(a))
stopifnot(identical(Encoding(c(a, b)), c('UTF-8', 'unknown')))
stopifnot(identical(a, b))
d <- a
Encoding(d) <- 'bytes'
stopifnot(identical(Encoding(a), 'UTF-8'))
stopifnot(identical(Encoding(d), 'bytes'))
e <- c(d)
stopifnot(identical(Encoding(e), 'bytes'))
stopifnot(identical(Encoding(d[1]), 'bytes'))
stopifnot(identical(as.integer(charToRaw(d)), c(195L, 169L)))
x <- rawToChar(as.raw(c(0xff, 0xfe)))
y <- rawToChar(as.raw(c(0xff, 0xfd)))
stopifnot(!identical(x, y))
stopifnot(!validUTF8(x))
ov <- rawToChar(as.raw(c(0xc0, 0xaf)))
stopifnot(!validUTF8(ov))
stopifnot(validUTF8(NA_character_))
for (bad in c("\xf4\x91\x84\x91", "\xf8\x80\x80\x80\x81", "\xfc\x90\x80\x80\x80\x81",
              "\xc0\x80", "\xed\xa0\x80", "ok\xff"))
    stopifnot(is.na(utf8ToInt(bad)))
stopifnot(identical(utf8ToInt("\xf4\x8f\xbf\xbf"), 1114111L))
stopifnot(identical(utf8ToInt("oké"), c(111L, 107L, 233L)))
stopifnot(identical(intToUtf8(c(65L, 0L, 66L)), "AB"))
multi <- intToUtf8(c(65L, 0L, 233L, 0x10FFFF, NA_integer_, -1L, 0xD800L, 0x110000L), multiple=TRUE)
stopifnot(length(multi) == 8L, identical(multi[1:3], c("A", "", "é")),
          identical(utf8ToInt(multi[4]), 1114111L), all(is.na(multi[5:8])))
plane <- 0x10000:(0x10000 + 1023L)
shifted <- plane - 0x10000
pairs <- as.vector(rbind(0xD800 + shifted %/% 1024L, 0xDC00 + shifted %% 1024L))
encoded <- intToUtf8(pairs, allow_surrogate_pairs=TRUE)
stopifnot(identical(utf8ToInt(encoded), plane))
Encoding(x) <- 'bytes'
Encoding(y) <- 'latin1'
stopifnot(validEnc(x), validEnc(y))
stopifnot(nchar(y) == 2L)
stopifnot(nchar(d, type = 'bytes') == 2L)
err <- tryCatch(validUTF8(1), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'x' argument")
g <- 'abc'
Encoding(g) <- 'UTF-8'
stopifnot(identical(Encoding(g), 'unknown'))
s <- serialize(d, NULL)
d2 <- unserialize(s)
stopifnot(identical(Encoding(d2), 'bytes'))
stopifnot(identical(as.integer(charToRaw(d2)), c(195L, 169L)))
s3 <- serialize(a, NULL)
stopifnot(identical(Encoding(unserialize(s3)), 'UTF-8'))
s2 <- serialize(b, NULL)
stopifnot(identical(Encoding(unserialize(s2)), 'unknown'))
v <- validUTF8(c('a', 'é'))
stopifnot(identical(v, c(TRUE, TRUE)), is.null(names(v)))
m <- rawToChar(as.raw(c(0x61, 0xc3, 0xa9, 0x62)), multiple = TRUE)
stopifnot(identical(Encoding(m), c('unknown', 'unknown', 'unknown', 'unknown')))
"#;
        session
            .eval_script(script)
            .expect("encoding marks regression");
    }

    /// The GNU serialization stream contract exactly as the format
    /// arranges — closures over the private entrypoints so argument
    /// matching behaves normally, XDR/binary/ASCII round trips for the
    /// version/xdr lattice, explicit diagnosis of refhook/invalid
    /// targets, one frame per connection read, and in-memory raw writer
    /// state feeding rawConnectionValue.
    #[test]
    fn rbg1_stream_contract_regression() {
        let mut session = Session::new();
        let script = r#"
obj <- list(a = 1:3)
s <- serialize(connection = NULL, object = obj)
stopifnot(identical(s[1:2], charToRaw('X\n')))
stopifnot(identical(unserialize(s), obj))
# reversed named args dispatch through the closure normally
stopifnot(identical(serialize(connection = NULL, object = obj), s))
# partial tags match exactly as GNU's three-pass argument matching
stopifnot(identical(serialize(con = NULL, obj = obj, ver = 3L), s))
# version 2/3 ride as binary compatibility hints — both round trip
v2 <- serialize(obj, NULL, version = 2L)
v3 <- serialize(obj, NULL, version = 3L)
stopifnot(identical(unserialize(v2), obj), identical(unserialize(v3), obj))
# xdr hints accepted either way, still binary
stopifnot(identical(unserialize(serialize(obj, NULL, xdr = TRUE)), obj))
stopifnot(identical(unserialize(serialize(obj, NULL, xdr = FALSE)), obj))
# a side-effecting object increments exactly once
n <- 0
se <- function() { n <<- n + 1; 42L }
s42 <- serialize(se(), NULL)
stopifnot(n == 1, identical(unserialize(s42), 42L))
# ascii names a format exactly as GNU — the decimal stream round trips
sa <- serialize(obj, NULL, ascii = TRUE)
stopifnot(identical(sa[1:2], charToRaw('A\n')))
stopifnot(identical(unserialize(sa), obj))
# invalid options fail before writing anything to the connection
w <- rawConnection(raw(), 'wb')
err <- tryCatch(serialize(1L, w, version = 1L), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
stopifnot(length(rawConnectionValue(w)) == 0)
# and before the object expression is forced — no misplaced side effects
n <- 0
err <- tryCatch(serialize(se(), NULL, version = 1L), error = function(e) conditionMessage(e))
stopifnot(n == 0)
# the validation messages exactly
err <- tryCatch(serialize(1), error = function(e) conditionMessage(e))
stopifnot(err == 'argument \"connection\" is missing, with no default')
err <- tryCatch(serialize(1, raw()), error = function(e) conditionMessage(e))
stopifnot(err == "'connection' must be a connection")
err <- tryCatch(serialize(obj, NULL, version = 1), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
# GNU only invokes a hook when a persistent reference is encountered.
stopifnot(identical(serialize(obj, NULL, refhook = function(x) x), s))
stopifnot(identical(unserialize(s, refhook = 1), obj))
e <- new.env(parent = emptyenv())
wire <- serialize(list(e, e), NULL, refhook = function(value) "env-key")
restored <- new.env(parent = emptyenv())
pair <- unserialize(wire, refhook = function(key) {
    stopifnot(identical(key, "env-key"))
    restored
})
stopifnot(identical(pair[[1]], restored), identical(pair[[2]], restored))
# sequential frames through raw writer/reader connections
serialize(7L, w)
serialize(9L, w)
b <- rawConnectionValue(w)
close(w)
r <- rawConnection(b, 'rb')
stopifnot(identical(unserialize(r), 7L))
stopifnot(identical(unserialize(r), 9L))
stopifnot(inherits(try(unserialize(r), silent = TRUE), 'try-error'))
close(r)
# closed and write-only connections error explicitly
wr <- rawConnection(raw(), 'wb')
err <- tryCatch(unserialize(wr), error = function(e) conditionMessage(e))
stopifnot(err == 'cannot read from a write-mode connection')
close(wr)
rr <- rawConnection(serialize(1L, NULL), 'rb')
close(rr)
err <- tryCatch(unserialize(rr), error = function(e) conditionMessage(e))
stopifnot(err == 'invalid connection')
# EOF inside a truncated frame never partially advances — the malformed
# tail errors while the first frame already decoded intact
good <- serialize(42L, NULL)
r2 <- rawConnection(c(good, as.raw(c(88, 10, 0, 0, 1, 0, 0))), 'rb')
stopifnot(identical(unserialize(r2), 42L))
err <- tryCatch(unserialize(r2), error = function(e) conditionMessage(e))
stopifnot(err == 'malformed serialization stream')
# the malformed frame never advances the cursor — the same error repeats
err2 <- tryCatch(unserialize(r2), error = function(e) conditionMessage(e))
stopifnot(err2 == 'malformed serialization stream')
close(r2)
# raw writer semantics exactly as GNU: writes overwrite at the cursor
# extending only past the buffer end, appends start from the object's end
con <- rawConnection(as.raw(1:4), 'wb')
writeBin(as.raw(9), con)
stopifnot(identical(rawConnectionValue(con), as.raw(c(9, 2, 3, 4))))
close(con)
con <- rawConnection(as.raw(1:4), 'ab')
writeBin(as.raw(9), con)
stopifnot(identical(rawConnectionValue(con), as.raw(c(1, 2, 3, 4, 9))))
close(con)
con <- rawConnection(as.raw(1:4), 'wb')
writeBin(as.raw(rep(9, 6)), con)
stopifnot(identical(rawConnectionValue(con), as.raw(rep(9, 6))))
close(con)
# the open argument defaults to read, non-raw objects and bogus modes refuse
rd <- rawConnection(as.raw(1:4))
stopifnot(identical(readBin(rd, raw(1), 4), as.raw(1:4)))
close(rd)
stopifnot(inherits(try(rawConnection(NULL), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(1:3), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(raw(), 'bogus'), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(raw(), 'r+'), silent = TRUE), 'try-error'))
err <- tryCatch(rawConnectionValue(rd <- rawConnection(raw(2), 'rb')), error = function(e) conditionMessage(e))
stopifnot(err == "'con' is not an output rawConnection")
# caller-visible visibility: NULL prints for connections, raw prints for NULL
w3 <- rawConnection(raw(), 'wb')
stopifnot(withVisible(serialize(1L, w3))$visible)
close(w3)
stopifnot(withVisible(serialize(1L, NULL))$visible)
# the pre-existing native graph round trips independently of wire shape
x <- list(a = 1:3, b = c('x', NA), d = list(e = pi))
stopifnot(identical(unserialize(serialize(x, NULL)), x))
cx <- complex(3, 1, 2)
stopifnot(identical(unserialize(serialize(cx, NULL)), cx))
rx <- as.raw(c(0, 127, 255))
stopifnot(identical(unserialize(serialize(rx, NULL)), rx))
## saveRDS compression wrappers exactly as GNU — compress=TRUE the gzip
## default, FALSE the raw frame, the character codecs naming theirs, and
## every wrapper reading back transparently through the magic sniff.
tf <- tempfile()
x <- list(a = 1:3, b = c('x', NA), d = list(e = pi))
for (codec in list(TRUE, FALSE, 'gzip', 'bzip2', 'xz')) {
    saveRDS(x, tf, compress = codec)
    stopifnot(identical(readRDS(tf), x))
    unlink(tf)
}
## the uncompressed frame reads exactly as the raw stream shape — the
## compressed wrappers transparently inflate to the same frame bytes.
saveRDS(x, tf, compress = FALSE)
con <- file(tf, 'rb')
plain <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(plain[1:2], charToRaw('X\n')))
stopifnot(identical(unserialize(plain), x))
saveRDS(x, tf, compress = TRUE)
con <- file(tf, 'rb')
compressed <- readBin(con, 'raw', 100000)
close(con)
## Binary file connections expose the exact compressed source bytes; an
## explicit gzcon wrapper performs the inflation exactly as GNU arranges.
stopifnot(!identical(compressed, plain))
stopifnot(identical(compressed[1:2], as.raw(c(0x1f, 0x8b))))
con <- gzcon(file(tf, 'rb'))
inflated <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(inflated, plain))
stopifnot(identical(unserialize(inflated), x))
saveRDS(x, tf, compress = 'xz')
con <- file(tf, 'rb')
compressed_xz <- readBin(con, 'raw', 100000)
close(con)
stopifnot(!identical(compressed_xz, plain))
stopifnot(identical(compressed_xz[1:6], as.raw(c(0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00))))
unlink(tf)
## GNU's numeric switch quirk exactly — positions one through three name
## bzip2, xz and gzip exactly as the switch alternatives arrange.
tf <- tempfile()
for (position in 1:3) {
    saveRDS(x, tf, compress = position)
    stopifnot(identical(readRDS(tf), x))
    unlink(tf)
}
## invalid compress arguments error explicitly rather than writing
## uncompressed output silently — the messages exactly as GNU arranges.
err <- tryCatch(saveRDS(x, tf, compress = 'bogus'), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'compress' argument: bogus")
err <- tryCatch(saveRDS(x, tf, compress = NA), error = function(e) conditionMessage(e))
stopifnot(err == 'missing value where TRUE/FALSE needed')
err <- tryCatch(saveRDS(x, tf, compress = 5), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'compress' argument: 5")
err <- tryCatch(saveRDS(x, tf, compress = 'zstd'), error = function(e) conditionMessage(e))
stopifnot(err == 'zstd compression is not supported in this build')
## connection targets write the raw frame with compress ignored — the
## warning firing exactly when the argument is supplied.
w <- rawConnection(raw(), 'wb')
warned <- FALSE
withCallingHandlers(saveRDS(x, w, compress = TRUE),
    warning = function(w) { warned <<- TRUE; invokeRestart('muffleWarning') })
stopifnot(warned)
saveRDS(x, w)
close(w)
## Empty paths fail. ASCII and reference hooks round-trip through files.
err <- tryCatch(saveRDS(x, ''), error = function(e) conditionMessage(e))
stopifnot(err == "'file' must be a non-empty character string")
saveRDS(x, tf, ascii = TRUE, compress = FALSE)
stopifnot(identical(readRDS(tf), x))
con <- file(tf, 'rb')
ascii_bytes <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(ascii_bytes[1:2], charToRaw('A\n')))
err <- tryCatch(saveRDS(x, tf, version = 1), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
saveRDS(x, tf, refhook = function(value) value)
stopifnot(identical(readRDS(tf, refhook = 1), x))
saveRDS(e, tf, refhook = function(value) "saved-env")
stopifnot(identical(readRDS(tf, refhook = function(key) {
    stopifnot(identical(key, "saved-env"))
    restored
}), restored))
unlink(tf)
"#;
        session
            .eval_script(script)
            .expect("rbg1 stream contract regression");
        // The byte-level container contract exactly as GNU emits it —
        // gzip frames head with the 1f 8b magic, bzip2 with the
        // BZh-block magic, xz with the stream magic, the raw frame
        // passing through uncompressed, and every wrapper sniffing back
        // to the identical frame bytes.
        let frame = b"RBG1 frame payload bytes";
        let gzip = crate::primitives::compress_rds_bytes(
            &session.heap,
            frame,
            crate::primitives::RdsCompression::Gzip,
        )
        .expect("gzip wrap");
        assert_eq!(&gzip[..2], &[0x1f, 0x8b]);
        assert_eq!(
            crate::primitives::sniff_decompress(&gzip).as_deref(),
            Some(&frame[..])
        );
        let bzip = crate::primitives::compress_rds_bytes(
            &session.heap,
            frame,
            crate::primitives::RdsCompression::Bzip2,
        )
        .expect("bzip2 wrap");
        assert_eq!(&bzip[..4], b"BZh9");
        assert_eq!(
            crate::primitives::sniff_decompress(&bzip).as_deref(),
            Some(&frame[..])
        );
        let xz = crate::primitives::compress_rds_bytes(
            &session.heap,
            frame,
            crate::primitives::RdsCompression::Xz,
        )
        .expect("xz wrap");
        assert_eq!(&xz[..6], &[0xfd, b'7', b'z', b'X', b'Z', 0x00]);
        assert_eq!(
            crate::primitives::sniff_decompress(&xz).as_deref(),
            Some(&frame[..])
        );
        assert!(crate::primitives::sniff_decompress(frame).is_none());
    }

    /// GNU match.c's three-pass argument matching exactly — exact tags
    /// first, partial prefixes over pre-dots formals only, positional
    /// filling last, every malformed invocation erroring before any
    /// promise is forced.
    #[test]
    fn closure_argument_matching_regression() {
        let mut session = Session::new();
        let script = r#"
f <- function(alpha, alpine, ...) list(alpha, alpine, ...)
r <- f(al = 1, alpha = 2)
stopifnot(identical(r[[1]], 2), identical(r[[2]], 1))
# ambiguous partial errors before the value expression is forced
err <- tryCatch(f(al = stop('not forced')), error = function(e) conditionMessage(e))
stopifnot(err == 'argument 1 matches multiple formal arguments')
# duplicate exact tags error even with dots present
err <- tryCatch(f(alpha = 1, alpha = 2), error = function(e) conditionMessage(e))
stopifnot(err == 'formal argument \"alpha\" matched by multiple actual arguments')
err <- tryCatch(f(alp = 1, al = 2, alpine = 3), error = function(e) conditionMessage(e))
stopifnot(err == 'formal argument \"alpha\" matched by multiple actual arguments')
# formals after dots are exact-only — partial tags land in the dots
g <- function(..., version = 9) list(version, list(...))
r2 <- g(ver = 3)
stopifnot(identical(r2[[1]], 9), identical(names(r2[[2]]), 'ver'))
r3 <- g(version = 4)
stopifnot(identical(r3[[1]], 4), length(r3[[2]]) == 0)
# a tag exactly matching one formal is not partial for its longer sibling
h <- function(alpha, alpine) list(alpha, alpine)
r4 <- h(alpine = 1, alpha = 2)
stopifnot(identical(r4[[1]], 2), identical(r4[[2]], 1))
# exact matching wins over partial ordering regardless of position
r5 <- h(al = 1, alpha = 2)
stopifnot(identical(r5[[1]], 2), identical(r5[[2]], 1))
# positional filling still follows the unmatched formals in order
p <- function(x, y) list(x, y)
r6 <- p(1, 2)
stopifnot(identical(r6[[1]], 1), identical(r6[[2]], 2))
r7 <- p(y = 2, 1)
stopifnot(identical(r7[[1]], 1), identical(r7[[2]], 2))
# unused tagged arguments still error without dots
err <- tryCatch(p(bogus = 1), error = function(e) conditionMessage(e))
stopifnot(startsWith(err, 'unused argument'))
"#;
        session
            .eval_script(script)
            .expect("closure argument matching regression");
    }

    /// GNU's model-selection lattice exactly — step genuinely selects
    /// changed models in both directions over supplied data frames,
    /// the AIC path and final formula matching the oracle rather than
    /// returning the input untouched.

    #[test]
    fn baked_namespace_lazy_force_shape_and_serialization_identity() {
        let mut session = Session::new();
        let script = r#"
ns <- asNamespace('stats')
stopifnot(identical(environmentName(ns), 'stats'))
stopifnot(identical(environmentName(parent.env(ns)), 'imports:stats'))
stopifnot(identical(environmentName(parent.env(parent.env(ns))), 'base'))
md <- get('.__NAMESPACE__.', ns, inherits=FALSE)
stopifnot(is.environment(md), all(c('spec','imports','exports','lazydata','S3methods') %in% ls(md, all.names=TRUE)))
stopifnot(exists('.__S3MethodsTable__.', ns, inherits=FALSE))
acf.fn <- stats::acf
stopifnot(is.function(acf.fn), identical(environment(acf.fn), ns))
roundtrip <- .rbg_unserialize(.rbg_serialize(acf.fn, NULL, FALSE, TRUE, NULL, NULL), NULL)
stopifnot(is.function(roundtrip), identical(environment(roundtrip), ns))
stopifnot(identical(names(formals(roundtrip)), names(formals(acf.fn))))
fit <- acf(1:10, plot=FALSE)
stopifnot(inherits(fit, 'acf'), abs(fit$acf[2] - 0.7) < 1e-8)
tab <- get('.__S3MethodsTable__.', ns, inherits=FALSE)
stopifnot(exists('add1.default', tab, inherits=FALSE), exists('AIC.default', tab, inherits=FALSE))
method <- get('add1.default', tab, inherits=FALSE)
stopifnot(is.function(method), identical(environment(method), ns))
stopifnot(!identical(as.environment(2), ns))
"#;
        session
            .eval_script(script)
            .expect("baked namespace lazy/serialization regression");
    }

    #[test]
    fn model_selection_changed_model_regression() {
        let mut session = Session::new();
        let script = r#"
y <- c(1, 2, 1, 4, 6, 5, 8, 7, 9)
x <- 1:9
z <- c(1, 0, 0, 1, 1, 0, 1, 0, 1)
df <- data.frame(y = y, x = x, z = z)
fwd <- step(lm(y ~ 1, data = df), scope = ~ x + z, direction = 'forward', trace = 0)
stopifnot(identical(deparse(formula(fwd)), 'y ~ x + z'))
stopifnot(abs(AIC(fwd) - 24.21724) < 1e-4)
bwd <- step(lm(y ~ x + z, data = df), direction = 'backward', trace = 0)
stopifnot(identical(deparse(formula(bwd)), 'y ~ x + z'))
both <- step(lm(y ~ 1, data = df), scope = list(lower = ~ 1, upper = ~ x + z), direction = 'both', trace = 0)
stopifnot(identical(deparse(formula(both)), 'y ~ x + z'))
a1 <- add1(lm(y ~ 1, data = df), scope = ~ x + z, test = 'F')
stopifnot(identical(rownames(a1), c('<none>', 'x', 'z')))
d1 <- drop1(lm(y ~ x + z, data = df), test = 'F')
stopifnot(identical(rownames(d1), c('<none>', 'x', 'z')))
noise <- c(0, 1, 0, 1, 0, 1, 0, 1, 0)
df2 <- data.frame(y = y, x = x, z = z, noise = noise)
bwd2 <- step(lm(y ~ x + z + noise, data = df2), direction = 'backward', trace = 0)
stopifnot(!grepl('noise', deparse(formula(bwd2))))
## the changed-model oracle exactly — starting above the noise floor,
## backward selection genuinely drops the noise column.
stopifnot(identical(deparse(formula(bwd2)), 'y ~ x + z'))
uneval <- update(lm(y ~ x), formula. = . ~ . + z, evaluate = FALSE)
stopifnot(is.call(uneval))
"#;
        session
            .eval_script(script)
            .expect("model selection regression");
    }

    /// GNU's regression lattice for the selection-batch repairs exactly —
    /// logical matrix masks read as linear element masks rather than
    /// coordinate matrices, factor extraction with drop re-factors through
    /// the method lattice, .Internal-wrapped primitives attribute warnings
    /// to the enclosing wrapper call, dispatched methods resolve caller
    /// locals through the transparent parent frame, and latin1 identity
    /// compares translated text rather than bytes.
    #[test]
    fn selection_batch_repairs_regression() {
        let mut session = Session::new();
        let script = r#"
## logical matrix masking exactly — comparisons stamp dim, the mask
## reading linearly over elements rather than as coordinate rows.
m <- matrix(1:6, 2, 3)
mask <- m > 3
stopifnot(identical(dim(mask), c(2L, 3L)))
stopifnot(identical(m[mask], 4:6))
m2 <- m
m2[mask] <- 0L
stopifnot(identical(as.vector(m2), c(1L, 2L, 3L, 0L, 0L, 0L)))
## genuine numeric coordinate matrices still read as coordinates.
coords <- matrix(c(1, 2, 1, 2), 2, 2)
stopifnot(identical(m[coords], c(1L, 4L)))
## factor extraction with drop re-factors exactly as [.factor arranges.
f <- factor(c('a', 'b', 'a'), levels = c('a', 'b', 'c'))
fd <- f[1:2, drop = TRUE]
stopifnot(identical(levels(fd), c('a', 'b')))
fn <- f[1:2]
stopifnot(identical(levels(fn), c('a', 'b', 'c')))
fall <- f[, drop = TRUE]
stopifnot(identical(levels(fall), c('a', 'b')))
## ordinary vectors ignore the drop control entirely, missing subscript
## spanning the whole extent.
v <- c(10, 20, 30)
stopifnot(identical(v[, drop = TRUE], v))
stopifnot(identical(v[1, drop = TRUE], 10))
## .Internal wrapper attribution exactly — the warning observes the
## user's own wrapper call, never the .Internal framing; direct and
## aliased primitives keep their invocation verbatim.
seen <- NULL
withCallingHandlers(pbeta(2.5e-312, 1e-15, 1),
    warning = function(w) { seen <<- conditionCall(w); invokeRestart("muffleWarning") })
stopifnot(!is.null(seen), identical(deparse(seen[[1]]), 'pbeta'))
seen2 <- NULL
f <- dpois
withCallingHandlers(f(1.5, 1),
    warning = function(w) { seen2 <<- conditionCall(w); invokeRestart("muffleWarning") })
stopifnot(!is.null(seen2), identical(deparse(seen2[[1]]), 'f'))
## dispatched methods resolve caller locals exactly as GNU's transparent
## parent frame arranges — function-scoped shadowing included.
y <- c(100, 200)
x <- 1:2
fitsub <- function() {
    y <- c(1, 2, 2, 4, 5)
    x <- 1:5
    u <- update(lm(y ~ x))
    coef(u)
}
cc <- fitsub()
stopifnot(abs(cc[1] - (-0.2)) < 1e-9, abs(cc[2] - 1) < 1e-9)
## sys.parent inside dispatch counts exactly as the transparent lattice.
sp <- NULL
g <- function(x) UseMethod('g')
g.default <- function(x) sys.parent()
sp <- g(1)
stopifnot(is.numeric(sp))
## latin1 translation identity exactly — the same text through different
## bytes compares equal, invalid sequences comparing exact only.
a <- 'é'
la <- rawToChar(as.raw(c(0xe9)))
Encoding(la) <- 'latin1'
stopifnot(identical(la, a))
iv1 <- rawToChar(as.raw(c(0xff, 0xfe)))
iv2 <- rawToChar(as.raw(c(0xff, 0xfd)))
stopifnot(!identical(iv1, iv2))
"#;
        session
            .eval_script(script)
            .expect("selection batch repairs regression");
    }

    // Pinned Linux x86-64 GNU R rounds products before adding in LINPACK.
    // The arm64 oracle contracts the same operations. Keep both exact
    // fixtures in sync with r_stats's reference BLAS rounding policy.
    const SEPARATE_BLAS: bool = cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    ));

    #[test]
    fn cdqrls_lm_oracle_regression() {
        let mut session = Session::new();
        let residuals = if SEPARATE_BLAS {
            "c(0, 0, 0)"
        } else {
            "c(5.1438645666656156e-16, -7.9136377948701767e-17, -1.1870456692305265e-16)"
        };
        let script = format!(
            r#"
x <- matrix(c(0,0,0,1,2,3),3,2)
colnames(x) <- c("a", "b")
z <- .Call(stats:::C_Cdqrls, x, c(1,2,3), 1e-7, FALSE)
stopifnot(z$rank == 1L, identical(z$pivot, c(2L, 1L)), z$pivoted)
stopifnot(abs(z$coefficients[1] - 1.0000000000000002) < 1e-15)
stopifnot(z$coefficients[2] == 0)
stopifnot(max(abs(z$residuals - {residuals})) < 1e-18)
fit <- lm.fit(x, c(1,2,3))
stopifnot(is.na(fit$coefficients[1]), abs(fit$coefficients[2] - 1.0000000000000002) < 1e-15)
stopifnot(identical(colnames(fit$qr$qr), c("b", "a")))
xm <- matrix(c(1,1,1,1,2,3,2,4,6,1,0,1),4,3)
colnames(xm) <- c("a", "b", "c")
mf <- lm.fit(xm, matrix(c(1,2,3,4,2,4,6,8),4,2))
stopifnot(max(abs(as.vector(mf$coefficients) - c(1.40776699029126284, .60194174757281538, -.28155339805825252, 2.81553398058252569, 1.20388349514563076, -.56310679611650505))) < 1e-14)
wf <- lm.wfit(xm, c(1,2,3,4), c(1,1,0,2))
stopifnot(max(abs(wf$coefficients - c(-4.19999999999999929, 2, .20000000000000012))) < 1e-14)
q0 <- .Call(stats:::C_getQ0, c(.5), c(.2))
stopifnot(identical(dim(q0), c(2L, 2L)))
stopifnot(max(abs(as.vector(q0) - c(1.653333333333333321, .200000000000000011, .200000000000000011, .040000000000000036))) < 1e-15)
"#
        );
        session
            .eval_script(&script)
            .expect("Cdqrls lm oracle regression");
    }

    #[test]
    fn state_space_native_registration_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
y <- c(1.2, 2.1, 1.7, 2.8, 3.2, 2.6)
numeq <- function(x, y) length(x) == length(y) && all(is.na(x) == is.na(y)) && max(abs(x[!is.na(x)] - y[!is.na(y)])) < 1e-12
mod0 <- stats:::makeARIMA(phi=c(.4), theta=c(.2), Delta=c(1), kappa=1e6)
r0 <- .Call(stats:::C_ARIMA_Like, y, mod0, 0L, FALSE)
stopifnot(numeq(r0, c(3.99057263402991014, .36909700376440058, 5)))
stopifnot(is.null(attributes(r0)))
stopifnot(numeq(mod0$a, c(-.59999999999999987, -.13892479500958810, 3.20000000000000018)))
stopifnot(numeq(as.numeric(mod0$P), c(2.2204460492503131e-16, 2.7755575615628914e-17, -9.2725821021801355e-17, 2.7755575615628914e-17, 3.0340712588172725e-08, -2.9435313662032466e-17, -9.6136426153444138e-17, -2.9435313662032466e-17, 9.2725821021801392e-17)))
stopifnot(numeq(as.numeric(mod0$Pn), c(1.0000007585183899, .20000000000000001, 5.4450858924494586e-17, .20000000000000001, .040000000000000008, 0, 5.1040253792851803e-17, 0, 9.2725821021801417e-17)))
mod1 <- stats:::makeARIMA(phi=c(.4), theta=c(.2), Delta=c(1), kappa=1e6)
r1 <- .Call(stats:::C_ARIMA_Like, y, mod1, 0L, TRUE)
stopifnot(is.list(r1), length(r1) == 3L, is.null(names(r1)), is.null(attributes(r1)), is.null(r1[[3L]]))
stopifnot(numeq(r1[[1L]], c(3.99057263402991014, .36909700376440058, 5)))
stopifnot(numeq(r1[[2L]], c(.0011999991428580613, .7529934062104260972, -.8807312989507344314, 1.4347585827191569052, -.3268805896614273565, -.6946242384904200984)))

km0 <- list(Z=as.numeric(c(1,0)), a=as.numeric(c(0,0)), P=matrix(as.numeric(c(1,0,0,1)),2), T=matrix(as.numeric(c(1,1,0,1)),2), V=matrix(as.numeric(c(.2,0,0,.1)),2), h=as.numeric(.3), Pn=matrix(as.numeric(c(1,0,0,1)),2))
ky <- as.numeric(c(1,1.4,.8,NA,1.8))
k <- .Call(stats:::C_KalmanLike, ky, km0, 0L, TRUE, TRUE)
stopifnot(identical(names(k), c("values", "resid", "states")))
stopifnot(identical(names(attributes(k)), c("names", "mod")))
stopifnot(numeq(k$values, c(.57913901345291485, -.14607319391196577)))
stopifnot(numeq(k$resid, c(.87705801930702920, .73787088389198985, -.41455076517549411, NA_real_, .91160271301579388)))
stopifnot(identical(dim(k$states), c(5L, 2L)))
stopifnot(numeq(as.numeric(k$states), c(.76923076923076916, 1.14105263157894732, .95116640746500769, .95116640746500769, 1.50629596412556044, 0, .96842105263157885, 1.97262830482115059, 2.92379471228615806, 4.51565919282511175)))
stopifnot(numeq(attr(k, "mod")$a, c(1.5062959641255604, 4.5156591928251117)))
stopifnot(numeq(as.numeric(attr(k, "mod")$P), c(.19619730941704033, .22643946188340813, .22643946188340813, 2.67088789237668189)))
stopifnot(numeq(as.numeric(attr(k, "mod")$Pn), c(.56702954898911351, .65443234836702957, .65443234836702957, 3.16485225505443246)))
stopifnot(identical(km0$a, c(0, 0)), identical(as.numeric(km0$P), c(1,0,0,1)), identical(as.numeric(km0$Pn), c(1,0,0,1)))
f <- .Call(stats:::C_KalmanFore, 3L, km0, TRUE)
stopifnot(identical(names(f), c("pred", "var")), identical(names(attributes(f)), c("names", "mod")))
stopifnot(numeq(f$pred, c(0,0,0)), numeq(f$var, c(1.5,1.7,1.8999999999999999)))
stopifnot(numeq(as.numeric(attr(f, "mod")$P), c(1.5999999999999999, 3.6000000000000001, 3.6000000000000001, 11.3000000000000007)))
sm <- .Call(stats:::C_KalmanSmooth, ky, km0, 0L)
stopifnot(identical(names(sm), c("smooth", "var")), identical(dim(sm$smooth), c(5L, 2L)), is.null(dim(sm$var)))
stopifnot(numeq(as.numeric(sm$smooth), c(.9617937219730941, 1.1286816143497758, 1.1146905829596412, 1.3104932735426009, 1.5062959641255604, 0, .9617937219730941, 2.0904753363228696, 3.2051659192825106, 4.5156591928251117)))
stopifnot(numeq(sm$var, c(.142600896860986537, .123551569506726480, .134852017937219709, .211659192825112141, .196197309417040389, 0, .066188340807174895, .097183856502242136, .165739910313901340, .226439461883408133, 0, .066188340807174909, .097183856502242150, .165739910313901367, .226439461883408105, 1, 1.242600896860986737, 1.598529147982063137, 2.027748878923766984, 2.670887892376681894)))

kl <- stats:::KalmanLike(ky, km0)
kr <- stats:::KalmanRun(ky, km0)
kf <- stats:::KalmanForecast(3L, km0)
ks <- stats:::KalmanSmooth(ky, km0)
stopifnot(identical(names(kl), c("Lik", "s2")), identical(names(kr), c("values", "resid", "states")))
stopifnot(identical(names(kf), c("pred", "var")), identical(dim(ks$var), c(5L, 2L, 2L)))
fit <- stats::arima(y, order=c(1,0,1), method="ML")
stopifnot(max(abs(fit$coef - c(.389083750156703212, .021363653894105685, 2.197810011292294696))) < 2e-5)
pr <- predict(fit, 2)
stopifnot(max(abs(as.numeric(pr$pred) - c(2.3542147828390227, 2.2586645663480982))) < 2e-5)
"#;
        session
            .eval_script(script)
            .expect("state-space native registration oracle regression");
    }

    #[test]
    fn arima_transform_css_native_registration_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
numeq <- function(x, y) length(x) == length(y) && max(abs(x - y)) < 1e-12
arma <- as.integer(c(2,1,1,1,4,1,1))
x <- c(.3,-.2,.4,.15,.25,.1)
stopifnot(numeq(.Call(stats:::C_ARIMA_undoPars,x,arma), c(.34881053261977701,-.19737532022490401,.4,.14888503362331798,.25,.1)))
tr <- .Call(stats:::C_ARIMA_transPars,x,arma,TRUE)
stopifnot(is.list(tr), length(tr) == 2L, is.null(attributes(tr)))
stopifnot(numeq(tr[[1L]], c(.348810532619777014,-.197375320224904005,0,.148885033623317981,-.051932667877262952,.029386231188097987)))
stopifnot(numeq(tr[[2L]], c(.4,0,0,.25,.1)))
g <- .Call(stats:::C_ARIMA_Gradtrans,x,arma)
stopifnot(identical(dim(g), c(6L,6L)), numeq(diag(g), c(1.09544293122709746,.96123238610534845,1,.97768735785205840,1,1)))
y <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9)
css <- .Call(stats:::C_ARIMA_CSS,y,arma,tr[[1L]],tr[[2L]],6L,TRUE)
stopifnot(is.list(css), length(css) == 2L, is.null(attributes(css)))
stopifnot(numeq(css[[1L]], 6.3955475939998605), numeq(css[[2L]][7:8], c(1.6363454798628885,-3.1801680236320871)))
stopifnot(identical(.Call(stats:::C_ARIMA_CSS,y,arma,tr[[1L]],tr[[2L]],6L,FALSE), css[[1L]]))
stopifnot(identical(.Call(stats:::C_TSconv,c(1,-1),c(1,0,0,-1)), c(1,-1,0,-1,1)))
"#;
        session
            .eval_script(script)
            .expect("ARIMA transform/CSS native registration oracle regression");
    }

    #[test]
    fn getq0bis_rossignol_native_registration_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
numeq <- function(x, y) length(x) == length(y) && max(abs(x - y)) < 1e-12
z <- .Call(stats:::C_getQ0bis, c(.5,-.2), c(.3,.1), .Machine$double.eps)
stopifnot(identical(dim(z), c(3L,3L)))
stopifnot(numeq(as.numeric(z), c(1.735294117647058876,.172058823529411736,.100000000000000006,.172058823529411736,.129411764705882337,.029999999999999999,.100000000000000006,.029999999999999999,.010000000000000002)))
m <- stats:::makeARIMA(c(.5,-.2), c(.3,.1), c(1), SSinit="Rossignol2011")
stopifnot(identical(dim(m$Pn), c(4L,4L)))
stopifnot(numeq(as.numeric(m$Pn)[1:9], c(1.7352941176470589,.17205882352941174,.1,0,.17205882352941174,.12941176470588234,.03,0,.1)))
f <- arima(c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1), c(1,0,1), method="ML", SSinit="Rossignol2011")
stopifnot(length(coef(f)) == 3L, is.finite(f$loglik), identical(dim(f$model$Pn), c(2L,2L)))
stopifnot(max(abs(coef(f) - c(.79833864714102210,-.30734519545435335,2.54626792250226108))) < 1e-4)
"#;
        session
            .eval_script(script)
            .expect("getQ0bis/Rossignol native registration oracle regression");
    }

    #[test]
    fn stats_optimizer_arima_oracle_regression() {
        let mut session = Session::new();
        // Exact platform-specific GNU results from scripts/numerical_oracle.R.
        // Linux x86-64 rounds AS 241 products separately and accumulates
        // the corrected sample mean in extended precision.
        let expected = if r_core::support::extended::USE_EXTENDED {
            r#"
sad.par <- c("-1.1080277926925184", " 1.2581308947870837")
sad.value <- "4.5362294344596465"
quantiles <- c("-0.84162123357291418", " 0.00000000000000000", " 0.84162123357291441",
               " 7.03448691004783555", "-6.36134090240405570", "-4.26489079392282555")
draws <- c("-0.560475646552212603", "-0.230177489483279957", " 1.558708314149124030",
           " 0.070508391424576003", " 0.129287735160946243", " 1.715064986883281017",
           " 0.460916205989202299", "-1.265061234606533969", "-0.686852851893526073",
           "-0.445661970099958060")
corrected.mean <- 0x1.570a3d70a3d71p+1
"#
        } else {
            r#"
sad.par <- c("-1.1080277926925179", " 1.2581308947870831")
sad.value <- "4.536229434459643"
quantiles <- c("-0.84162123357291418", " 0.00000000000000000", " 0.84162123357291441",
               " 7.03448691004783555", "-6.36134090240405659", "-4.26489079392282466")
draws <- c("-0.560475646552212603", "-0.230177489483279984", " 1.558708314149124030",
           " 0.070508391424575989", " 0.129287735160946243", " 1.715064986883281239",
           " 0.460916205989202410", "-1.265061234606533747", "-0.686852851893525962",
           "-0.445661970099958116")
corrected.mean <- 0x1.570a3d70a3d7p+1
"#
        };
        session
            .eval_script(expected)
            .expect("GNU numerical references");
        let script = r#"
## factanal independent covariance oracle (GNU R 4.x, tol 1e-5).
S <- matrix(c(1,.56,.42,.35,.56,1,.48,.4,.42,.48,1,.3,.35,.4,.3,1), 4)
fa <- factanal(covmat = S, n.obs = 100, factors = 1, rotation = "none")
uexp <- c(.51, .36, .640003, .75)
lexp <- c(.7, .8, .599999, .5)
stopifnot(max(abs(fa$uniquenesses - uexp)) < 1e-5)
stopifnot(max(abs(abs(as.vector(fa$loadings)) - lexp)) < 1e-5)
## 864 fixture oracle exactly.
x <- matrix(c(1, 2, 3, 2, 3, 4, 3, 4, 6, 5, 6, 8), 4, 3)
f8 <- factanal(x, factors = 1)
u8 <- c(1, .770584176725289, .770584176725288)
l8 <- c(0, .478973672108015, .478973672108016)
stopifnot(max(abs(f8$uniquenesses - u8)) < 1e-5)
stopifnot(max(abs(as.vector(f8$loadings) - l8)) < 1e-5)
## factanal scores genuinely differ between regression and Bartlett.
fs <- factanal(x, factors = 1, scores = "regression")
fb <- factanal(x, factors = 1, scores = "Bartlett")
stopifnot(is.matrix(fs$scores), is.matrix(fb$scores))
stopifnot(nrow(fs$scores) == 4, nrow(fb$scores) == 4)
stopifnot(max(abs(fs$scores - fb$scores)) > 1e-3)
## Bounded quadratic through genuine L-BFGS-B with analytic gradient:
## min (x-2)^2 + (y+1)^2 over x in [0,1], y in [-5,5] -> boundary (1,-1).
qf <- function(p) (p[1] - 2)^2 + (p[2] + 1)^2
qg <- function(p) c(2 * (p[1] - 2), 2 * (p[2] + 1))
lb <- optim(c(0.5, 0), qf, qg, method = "L-BFGS-B", lower = c(0, -5), upper = c(1, 5))
stopifnot(lb$convergence == 0)
stopifnot(abs(lb$par[1] - 1) < 1e-6, abs(lb$par[2] - (-1)) < 1e-6)
stopifnot(abs(lb$value - 1) < 1e-6)
## Rosenbrock through BFGS honouring the analytic gradient exactly.
fr <- function(p) 100 * (p[2] - p[1]^2)^2 + (1 - p[1])^2
grr <- function(p) c(-400 * p[1] * (p[2] - p[1]^2) - 2 * (1 - p[1]), 200 * (p[2] - p[1]^2))
rb <- optim(c(-1.2, 1), fr, grr, method = "BFGS")
stopifnot(rb$convergence == 0)
stopifnot(abs(rb$par[1] - 1) < 1e-4, abs(rb$par[2] - 1) < 1e-4)
## The registered vmmin lattice is GNU bit-exact on the Rosenbrock oracle.
## Compare the 17-digit renderings because the decimal spellings of several
## adjacent doubles are not themselves round-trippable literals.
stopifnot(identical(format(rb$par, digits = 17),
                    c("0.99999999690491426", "0.99999999379741933")))
stopifnot(identical(format(rb$value, digits = 17), "9.5949545448136196e-18"))
stopifnot(identical(as.integer(rb$counts), c(110L, 43L)))
## optimHess matches the numerical lattice at the optimum.
hh <- optimHess(c(1, 1), fr, grr)
stopifnot(abs(hh[1, 1] - 802) < 1, abs(hh[2, 2] - 200) < 1, abs(hh[1, 2] + 400) < 1)
hh05 <- optimHess(c(.5, .7), fr, grr)
stopifnot(identical(format(as.numeric(hh05), digits = 17),
                    c("  22.000399999988929", "-199.999999999995737",
                      "-199.999999999995737", " 199.999999999995737")))
## The registered nmmin and cgmin lattices are GNU bit-exact on the same
## Rosenbrock oracle (CG intentionally stops at the default gradient budget).
nm <- optim(c(-1.2, 1), fr, grr, method = "Nelder-Mead")
stopifnot(identical(format(nm$par, digits = 17),
                    c("1.0002601387256695", "1.0005059993037650")))
stopifnot(identical(format(nm$value, digits = 17), "8.8252410967227472e-08"))
stopifnot(identical(as.integer(nm$counts), c(195L, NA_integer_)), identical(nm$convergence, 0L))
cg <- optim(c(-1.2, 1), fr, grr, method = "CG")
stopifnot(identical(format(cg$par, digits = 17),
                    c("-0.76483729573304160", " 0.59275883367186466")))
stopifnot(identical(format(cg$value, digits = 17), "3.1065787964981539"))
stopifnot(identical(as.integer(cg$counts), c(402L, 101L)), identical(cg$convergence, 1L))
## SANN's candidate-generator lattice and uniform-stream consumption are
## GNU bit-exact when the candidate generator is user supplied.
sann.gen <- function(x) x + c(.01, -.02)
set.seed(123)
sa <- optim(c(-1.2, 1), fr, sann.gen, method = "SANN",
            control = list(maxit = 50, temp = 10, tmax = 10))
stopifnot(identical(format(sa$par, digits = 17),
                    c("-0.97999999999999976", " 0.55999999999999961")))
stopifnot(identical(format(sa$value, digits = 17), "19.952415999999992"))
stopifnot(identical(as.integer(sa$counts), c(50L, NA_integer_)), identical(sa$convergence, 0L))
stopifnot(identical(format(runif(1), digits = 17), "0.59414202044717968"))
## The default normal candidate generator now rides a bit-exact qnorm/rnorm
## inversion stream, so the richer stochastic SANN oracle is exact as well.
set.seed(123)
sad <- optim(c(-1.2, 1), fr, method = "SANN",
             control = list(maxit = 200, temp = 10, tmax = 10))
stopifnot(identical(format(sad$par, digits = 17), sad.par))
stopifnot(identical(format(sad$value, digits = 17), sad.value))
stopifnot(identical(as.integer(sad$counts), c(200L, NA_integer_)), identical(sad$convergence, 0L))
stopifnot(identical(format(runif(1), digits = 17), "0.45787679706700146"))
## qnorm's AS241 central and tail rational ladders use GNU floating
## contraction exactly, making the inversion stream bit-exact.
stopifnot(identical(format(qnorm(c(.2, .5, .8, .999999999999, 1e-10, 1e-5)), digits = 17), quantiles))
set.seed(123)
stopifnot(identical(format(rnorm(10), digits = 17), draws))
## GNU's mean correction pass is observable for ordinary decimal series.
ymeancheck <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1)
stopifnot(identical(mean(ymeancheck), corrected.mean))
stopifnot(identical(sum(ymeancheck)/10, 2.6800000000000002))
## arima0 oracle data exactly (GNU R, tol 1e-5).
xx <- c(2,1,3,1,4,5,8,4,6,4,7,1,3,5,4,7,6,3,8,4,3,1)
a.css <- arima0(xx, order = c(1, 0, 0), method = "CSS")
stopifnot(abs(a.css$coef[1] - .04665557) < 1e-5)
stopifnot(abs(a.css$coef[2] - 4.175108) < 1e-5)
stopifnot(abs(a.css$sigma2 - 4.71661) < 1e-5)
stopifnot(abs(a.css$loglik - (-48.27864)) < 1e-5)
a.ml <- arima0(xx, order = c(1, 0, 0), method = "ML")
stopifnot(abs(a.ml$coef[1] - .121561) < 1e-5)
stopifnot(abs(a.ml$coef[2] - 4.059145) < 1e-5)
stopifnot(abs(a.ml$sigma2 - 4.65309) < 1e-5)
stopifnot(abs(a.ml$loglik - (-48.13694)) < 1e-5)
## var.coef positive definite and matching GNU.
stopifnot(abs(a.ml$var.coef[1, 1] - .04971) < 1e-4)
stopifnot(abs(a.ml$var.coef[2, 2] - .27507) < 1e-4)
## differencing, nontrivial MA, xreg, single fixed term, seasonal oracle.
a.d <- arima0(xx, order = c(1, 1, 0), method = "ML")
stopifnot(abs(a.d$coef[1] - (-.5519884)) < 1e-5, abs(a.d$sigma2 - 5.5046174) < 1e-5)
a.m <- arima0(xx, order = c(0, 0, 1), method = "ML")
stopifnot(abs(a.m$coef[1] - .08443241) < 1e-5, abs(a.m$coef[2] - 4.07347166) < 1e-5)
stopifnot(abs(a.m$sigma2 - 4.67349431) < 1e-5)
a.x <- arima0(xx, order = c(1, 0, 0), xreg = seq_len(length(xx)), method = "ML")
stopifnot(abs(a.x$coef[1] - .07453266) < 1e-5, abs(a.x$coef[2] - 3.35998106) < 1e-5)
stopifnot(abs(a.x$coef[3] - .06192440) < 1e-5, abs(a.x$sigma2 - 4.52924350) < 1e-5)
a.f <- arima0(xx, order = c(1, 0, 0), fixed = c(0.3, NA), method = "ML", transform.pars = FALSE)
stopifnot(abs(a.f$coef[1] - .3) < 1e-9, abs(a.f$coef[2] - 3.993750) < 1e-5)
stopifnot(abs(a.f$sigma2 - 4.772253) < 1e-5)
a.s <- arima0(xx, order = c(1, 0, 0), seasonal = list(order = c(0, 0, 1), period = 3), method = "ML")
stopifnot(abs(a.s$coef[1] - .1172938) < 1e-5, abs(a.s$coef[2] - (-.1640208)) < 1e-5)
stopifnot(abs(a.s$coef[3] - 4.1416888) < 1e-5, abs(a.s$sigma2 - 4.5624971) < 1e-5)
## callback errors must propagate, never swallowed.
bad <- tryCatch(optim(c(1, 1), function(p) stop("boom"), method = "BFGS"),
                error = function(e) conditionMessage(e))
stopifnot(identical(bad, "boom"))
bad2 <- tryCatch(arima0(xx, order = c(1, 0, 0), init0 = c(NA, NA), method = "ML"),
                 error = function(e) "caught")
stopifnot(identical(bad2, "caught"))
"#;
        session
            .eval_script(script)
            .expect("stats optimizer arima oracle regression");
    }

    /// The admission lattice exactly as the review arranges — oversized
    /// seasonal orders, malformed controls and callback stops refuse
    /// through the error lattice rather than panicking in safe Rust or
    /// silently continuing.
    #[test]
    fn optimizer_arima_admission_regression() {
        let mut session = Session::new();
        let script = r#"
## Oversized seasonal period rejects rather than overflowing packed
## dimension arithmetic.
err <- tryCatch(.arima0_eval(c(0,0,1,0,100000), 1:10, NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Negative orders reject.
err <- tryCatch(.arima0_eval(c(-1,0,0,0,1), 1:10, NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Empty series rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), numeric(0), NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Non-integer or non-finite ncond rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, NULL, c(0.2, 5), .01, FALSE, FALSE, NA),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, NULL, c(0.2, 5), .01, FALSE, FALSE, 1.5),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## xreg of conflicting length rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, matrix(1:6, 3, 2), c(0.2, 5), .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## A non-finite objective refuses with GNU's exact message rather than
## iterating meaninglessly.
err <- tryCatch(optim(c(1, 1), function(p) NaN, method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) conditionMessage(e))
stopifnot(identical(err, "L-BFGS-B needs finite values of 'fn'"))
## A malformed gradient refuses rather than panicking on the index.
err <- tryCatch(optim(c(1, 1), function(p) sum(p^2), function(p) c(1, 2, 3),
                      method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## A callback stop halts the lattice and no further evaluations happen.
evals <- 0
err <- tryCatch(optim(c(1, 1), function(p) { evals <<- evals + 1; if (evals >= 2) stop("halt"); sum(p^2) },
                      method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) conditionMessage(e))
stopifnot(identical(err, "halt"))
stopifnot(evals <= 4)
## Zero fnscale refuses rather than dividing by zero.
err <- tryCatch(optim(c(1, 1), function(p) sum(p^2), method = "L-BFGS-B",
                      lower = c(-5, -5), upper = c(5, 5), control = list(fnscale = 0)),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
"#;
        session
            .eval_script(script)
            .expect("optimizer arima admission regression");
    }

    /// Install the named closure as a weakref finalizer over a fresh dead
    /// key, run one collection, and append the outcome exactly as the
    /// loop/statement safepoints do. This is the Rust-level construction
    /// surface used until reg.finalizer itself lands in the primitive table.
    fn queue_dead_key_finalizer(
        session: &mut Session,
        finalizer_name: &str,
    ) -> (r_core::ValueId, r_core::ValueId) {
        let sym = session.interner.intern_symbol(finalizer_name);
        let finalizer = r_core::env::lookup(&session.heap, session.global_env, sym)
            .expect("finalizer binding")
            .1
            .value;
        let key = r_core::env::new_environment(&mut session.heap, session.global_env);
        let weakref = session.heap.alloc(r_core::object::RObject::WeakRef {
            key,
            value: r_core::ValueId::NIL,
            finalizer,
            on_exit: false,
        });
        let stack = r_core::roots::RootStack::new();
        let table = r_core::roots::RootTable::new();
        let outcome = r_core::gc::collect(
            &mut session.heap,
            &r_core::gc::RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
        assert_eq!(outcome.pending_finalizers, vec![(weakref, finalizer)]);
        session
            .heap
            .arena
            .pending_finalizers
            .extend(outcome.pending_finalizers);
        (weakref, key)
    }

    #[test]
    fn finalizer_runs_after_statement_effects_with_key_argument() {
        let mut session = Session::new();
        session
            .eval_script("fin <- function(x) { seen <<- x; cat('fin\\n') }")
            .expect("finalizer definition");
        let (_weakref, key) = queue_dead_key_finalizer(&mut session, "fin");

        let output = session
            .eval_script("cat('statement\\n')")
            .expect("statement");
        assert_eq!(output, "statement\nfin\n");
        let seen_sym = session.interner.intern_symbol("seen");
        let seen = r_core::env::lookup(&session.heap, session.global_env, seen_sym)
            .expect("finalizer resurrection binding")
            .1
            .value;
        assert_eq!(seen, key, "the finalizer receives the dying key itself");
    }

    #[test]
    fn exit_finalizers_run_newest_first_through_the_r_surface() {
        let mut session = Session::new();
        session
            .eval_script(
                "e <- new.env()\n\
                 reg.finalizer(e, function(x) cat('fin1\\n'), onexit=TRUE)\n\
                 reg.finalizer(e, function(x) cat('fin2\\n'), onexit=TRUE)\n\
                 f <- new.env()\n\
                 reg.finalizer(f, function(x) cat('noexit\\n'), onexit=FALSE)",
            )
            .expect("registrations");
        let output = session.run_exit_finalizers();
        assert_eq!(output, "fin2\nfin1\n", "newest-first, onexit only");
    }

    #[test]
    fn exit_finalizer_errors_are_contained_and_later_ones_run() {
        let mut session = Session::new();
        session
            .eval_script(
                "e <- new.env()\n\
                 reg.finalizer(e, function(x) cat('ok\\n'), onexit=TRUE)\n\
                 reg.finalizer(e, function(x) stop('boom'), onexit=TRUE)",
            )
            .expect("registrations");
        let result = session.run_exit_finalizers_full();
        assert_eq!(result.stdout_bytes, b"ok\n");
        assert_eq!(result.stderr, "Error in (function (x)  : boom\n");
        assert_eq!(result.output_bytes, b"Error in (function (x)  : boom\nok\n");
        assert!(result.error.is_none());
        assert!(session.run_exit_finalizers_full().output_bytes.is_empty());
    }

    #[test]
    fn finalizer_error_is_contained_and_later_finalizers_still_run() {
        let mut session = Session::new();
        session
            .eval_script("fin_ok <- function(x) cat('ok\\n')\nfin_error <- function(x) { cat('errfin\\n'); stop('boom') }")
            .expect("finalizer definitions");
        // Queue the erroring entry first; its contained error must not
        // suppress the later finalizer when the boundary drain walks the
        // pending queue in order.
        queue_dead_key_finalizer(&mut session, "fin_error");
        queue_dead_key_finalizer(&mut session, "fin_ok");

        let output = session
            .eval_script("cat('statement\\n')")
            .expect("statement");
        assert_eq!(output, "statement\nerrfin\nok\nError in finalizer: boom\n");
    }

    #[test]
    fn wilcox_signrank_public_wrappers_use_registered_nmath_kernels() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(pwilcox(c(-1,0,1),1,1), c(0,0.5,1)))
stopifnot(identical(dwilcox(c(-1,0,1,2),1,2), c(0,1/3,1/3,1/3)))
x <- -1:(3*4+1)
stopifnot(isTRUE(all.equal(pwilcox(x,3,4),cumsum(dwilcox(x,3,4)), tolerance=64*.Machine$double.eps)))
stopifnot(identical(qwilcox(c(.1,.5,1),1,1), c(0,0,1)))
sx <- -1:7
stopifnot(isTRUE(all.equal(psignrank(sx,3),cumsum(dsignrank(sx,3)), tolerance=64*.Machine$double.eps)))
"#;
        session
            .eval_script(script)
            .expect("wilcox/signrank registered-kernel regression");
    }

    #[test]
    fn integrate_finite_range_uses_registered_quadpack_kernel() {
        let mut session = Session::new();
        let script = r#"
ii <- integrate(dbeta, 0, 1, 0.8, 0.5, ncp=1000)
stopifnot(identical(ii$subdivisions, 10L), abs(ii$value - 1) < 3e-7)
sv <- integrate(function(x) 1/sqrt(x), 0, 1)
stopifnot(identical(sv$subdivisions, 6L), abs(sv$value - 2) < 1e-12)
"#;
        session
            .eval_script(script)
            .expect("integrate QUADPACK regression");
    }

    #[test]
    fn stats_spline_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cs <- get("C_SplineCoef", asNamespace("stats"))
ce <- get("C_SplineEval", asNamespace("stats"))
x <- c(0, .2, .7, 1.4, 2.1, 3.0, 4.3)
y <- sin(x) + x^2 * .1
z <- .Call(cs, 3L, x, y)
stopifnot(identical(names(z), c("method", "n", "x", "y", "b", "c", "d")))
stopifnot(identical(typeof(z$n), "integer"), identical(typeof(z$x), "double"))
stopifnot(identical(sprintf("%.17e", z$b[1:4]),
    c("1.00188138741020927e+00", "1.01937533118799251e+00",
      "9.03059256629103246e-01", "4.51219338995644925e-01")))
stopifnot(identical(sprintf("%.17e", z$c[1:3]),
    c("8.45092795875338476e-02", "2.96043930138212372e-03",
      "-2.35592588419160698e-01")))
u <- c(-.5, 0, .1, .7, 2.0, 4.3, 5)
stopifnot(identical(sprintf("%.17e", .Call(ce, u, z)),
    c("-4.62824032081939563e-01", "0.00000000000000000e+00",
      "1.00897316803086029e-01", "6.93217687237691060e-01",
      "1.30950263017260693e+00", "9.32834063250545076e-01",
      "1.55938261320632909e+00")))
zn <- .Call(cs, 2L, c(0, .3, 1, 2), c(1, 2, 0, 3))
stopifnot(identical(sprintf("%.17e", zn$b),
    c("4.52894121198400157e+00", "9.42117576031997084e-01",
      "-2.08640857293789139e+00", "5.54320428646894570e+00")))
xp <- x; yp <- y; yp[length(yp)] <- yp[1]
zp <- .Call(cs, 1L, xp, yp)
stopifnot(identical(sprintf("%.17e", .Call(ce, c(-1, 0, .7, 4.3, 5), zp)),
    c("6.99613864872479896e-01", "0.00000000000000000e+00",
      "6.93217687237691060e-01", "0.00000000000000000e+00",
      "6.93217687237691282e-01")))
cm <- get("C_monoFC_m", asNamespace("stats"))
stopifnot(identical(sprintf("%.17e", .Call(cm, c(4, 4, 1), c(1, 1))),
    c("2.12132034355964239e+00", "2.12132034355964239e+00",
      "1.00000000000000000e+00")))
## Consuming public lattice: spline, splinefun derivatives, ties, Hyman and
## Fritsch-Carlson all ride the same registered kernels.
sp <- spline(x, y, xout = u, method = "fmm")
stopifnot(identical(sp$x, u), identical(sprintf("%.17e", sp$y), sprintf("%.17e", .Call(ce, u, z))))
fn <- splinefun(x, y, method = "fmm")
stopifnot(identical(sprintf("%.17e", fn(u, deriv = 1)[1:4]),
    c("8.15436057464985820e-01", "1.00188138741020927e+00",
      "1.01470580131340848e+00", "9.03059256629103246e-01")))
fnn <- splinefun(x, y, method = "natural")
stopifnot(identical(sprintf("%.17e", fnn(u, deriv = 1)[1:3]),
    c("1.01216476501383568e+00", "1.01216476501383568e+00",
      "1.01305118173493836e+00")))
xu <- c(3, 1, 2, 2, 4); yu <- c(30, 10, 20, 22, 40)
spt <- spline(xu, yu, xout = c(1, 1.5, 2, 3, 4), ties = mean)
stopifnot(identical(sprintf("%.17e", spt$y),
    c("1.00000000000000000e+01", "1.59375000000000000e+01",
      "2.10000000000000000e+01", "3.00000000000000000e+01",
      "4.00000000000000000e+01")))
xm <- c(0, 1, 2, 4, 7); ym <- c(0, 1, 1.5, 2, 2.2); um <- -1:8
fm <- splinefun(xm, ym, method = "monoH.FC")
stopifnot(identical(sprintf("%.17e", fm(um)[1:5]),
    c("-1.00000000000000000e+00", "0.00000000000000000e+00",
      "1.00000000000000000e+00", "1.50000000000000000e+00",
      "1.80416666666666670e+00")))
sh <- spline(xm, ym, xout = um, method = "hyman")
stopifnot(identical(sprintf("%.17e", sh$y[1:5]),
    c("-1.77392156862745054e+00", "0.00000000000000000e+00",
      "1.00000000000000000e+00", "1.50000000000000000e+00",
      "1.80681372549019614e+00")))
"#;
        session
            .eval_script(script)
            .expect("stats spline native oracle regression");
    }

    #[test]
    fn stats_approx_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
ca <- get("C_Approx", asNamespace("stats"))
ct <- get("C_ApproxTest", asNamespace("stats"))
x <- c(0, .2, .7, 1.4, 2.1, 3.0, 4.3)
y <- sin(x) + x^2 * .1
v <- c(-1, 0, .1, .2, .5, .7, 2.0, 4.3, 5, NA)
lin <- .Call(ca, x, y, v, 1L, -9, 8, 0, TRUE)
stopifnot(identical(sprintf("%.17e", lin[1:8]),
    c("-9.00000000000000000e+00", "0.00000000000000000e+00",
      "1.01334665397530610e-01", "2.02669330795061220e-01",
      "4.96998344660639191e-01", "6.93217687237691060e-01",
      "1.28667227569738607e+00", "9.32834063250545076e-01")))
stopifnot(is.na(lin[10]))
con <- .Call(ca, x, y, v, 2L, -9, 8, .25, TRUE)
stopifnot(identical(sprintf("%.17e", con[3:8]),
    c("5.06673326987653050e-02", "2.02669330795061220e-01",
      "3.25306419905718680e-01", "6.93217687237691060e-01",
      "1.21213963915356349e+00", "9.32834063250545076e-01")))
stopifnot(is.null(.Call(ct, x, y, 1L, 0, TRUE)))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, x, y, 3L, 0, TRUE), error=function(e)e)),
    "approx(): invalid interpolation method"))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, x, y, 2L, 1.2, TRUE), error=function(e)e)),
    "approx(): invalid f value"))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, c(1, NA), c(1, 2), 1L, 0, FALSE), error=function(e)e)),
    "approx(x,y, .., na.rm=FALSE): NA values in x are not allowed"))
## Consuming public lattice: approx and approxfun share the registered kernel
## exactly, including rule expansion, NA boundary defaults, constant f and ties.
a2 <- approx(x, y, xout = v, rule = 2)
stopifnot(identical(sprintf("%.17e", a2$y[1:4]),
    c("0.00000000000000000e+00", "0.00000000000000000e+00",
      "1.01334665397530610e-01", "2.02669330795061220e-01")))
af <- approxfun(x, y, rule = 2)
stopifnot(identical(af(v), a2$y))
r21 <- approx(x, y, xout = v, rule = c(2, 1))
stopifnot(r21$y[1] == 0, is.na(r21$y[9]))
ac <- approx(x, y, xout = v, method = "constant", rule = 2, f = .25)
stopifnot(identical(ac$y[2:8], con[2:8]))
afc <- approxfun(x, y, method = "constant", rule = 2, f = .25)
stopifnot(identical(afc(v), ac$y))
xu <- c(3, 1, 2, 2, 4); yu <- c(30, 10, 20, 22, 40)
at <- approx(xu, yu, xout = c(1, 1.5, 2, 3, 4), ties = mean)
stopifnot(identical(sprintf("%.17e", at$y),
    c("1.00000000000000000e+01", "1.55000000000000000e+01",
      "2.10000000000000000e+01", "3.00000000000000000e+01",
      "4.00000000000000000e+01")))
ad <- approx(x, y, n = 7, rule = 2)
stopifnot(identical(sprintf("%.17e", ad$y),
    c("0.00000000000000000e+00", "7.04842259684137940e-01",
      "1.18729542697228929e+00", "1.28959329117170673e+00",
      "1.08009620933231276e+00", "9.92530161030043212e-01",
      "9.32834063250545076e-01")))
"#;
        session
            .eval_script(script)
            .expect("stats approx native oracle regression");
    }

    #[test]
    fn stats_holtwinters_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
hw <- get("C_HoltWinters", asNamespace("stats"))
level0 <- structure(double(9), dim = c(3L, 3L), foo = "kept")
trend0 <- double(9)
season0 <- double(12)
z <- .C(hw, as.double(1:12), 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = level0, trend = trend0, seasonal = season0)
stopifnot(identical(length(z), 17L))
stopifnot(identical(paste(names(z), collapse = "|"),
    "|||||||||||||SSE|level|trend|seasonal"))
stopifnot(identical(sprintf("%.17e", z$SSE), "6.78200046714108939e+00"))
stopifnot(identical(sprintf("%.17e", z$level),
    c("2.00000000000000000e+00", "3.59999999999999964e+00",
      "5.06200000000000028e+00", "6.41353999999999935e+00",
      "7.67721180000000025e+00", "8.78746570599999899e+00",
      "9.89033946901999883e+00", "1.09811053190633992e+01",
      "1.20575098025218761e+01")))
stopifnot(identical(sprintf("%.17e", z$seasonal[5:8]),
    c("2.80000000000000082e-01", "1.87599999999999961e-01",
      "1.17292000000000132e-01", "6.45576399999999578e-02")))
stopifnot(identical(dim(z$level), c(3L, 3L)), identical(attr(z$level, "foo"), "kept"))
stopifnot(identical(level0, structure(double(9), dim = c(3L, 3L), foo = "kept")))

## The multiplicative branch and its pinned fused multiply-add ordering.
xm <- c(2, 2.7, 3.4, 4.1, 4.8, 5.5, 6.2, 6.9, 7.6, 8.3, 9, 9.7)
zm <- .C(hw, xm, 12L, .3, .1, .2, 5L, 0L, 4L, 1L, 1L,
    2, 1, c(1.1, .9, 1.2, .8), SSE = 0, level = double(9),
    trend = double(9), seasonal = double(12), NAOK = TRUE, DUP = TRUE,
    PACKAGE = "stats")
stopifnot(identical(sprintf("%.17e", zm$SSE), "2.16258618605065074e+01"))
stopifnot(identical(sprintf("%.17e", zm$level[1:4]),
    c("2.00000000000000000e+00", "3.40909090909090873e+00",
      "4.94833333333333236e+00", "5.77735303030302916e+00")))
stopifnot(identical(sprintf("%.17e", zm$seasonal[5:8]),
    c("1.16160000000000019e+00", "9.42297069720444691e-01",
      "1.17463116300770021e+00", "8.27071813276796131e-01")))
stopifnot(identical(length(zm), 17L))

## Conditional unread buffers still participate exactly as GNU's copies:
## trend is not initialized when dotrend is zero, but the level recurrence
## reads the copied first value; untouched output tails survive copy-back.
zt <- .C(hw, as.double(1:12), 12L, .3, .1, .2, 5L, 1L, 4L, 0L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = rep(9, 9),
    seasonal = double(12))
stopifnot(identical(sprintf("%.17e", zt$level[1:3]),
    c("2.00000000000000000e+00", "9.19999999999999929e+00",
      "1.45399999999999991e+01")))
stopifnot(identical(zt$trend, rep(9, 9)))

## GNU's control arguments are controls rather than native arguments, and
## the default NAOK=FALSE admission scan has its exact error text.
xn <- as.double(1:12); xn[2] <- NA
nak <- tryCatch(.C(hw, xn, 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = double(9),
    seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(nak), "NA/NaN/Inf in foreign function call (arg 1)"))
okna <- .C(hw, xn, 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = double(9),
    seasonal = double(12), NAOK = TRUE)
stopifnot(identical(okna$SSE, z$SSE))
count <- tryCatch(.C(hw, as.double(1)), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 17 for 'HoltWinters'"))
typed <- tryCatch(.C(hw, as.double(1:12), as.double(12), .3, .1, .2,
    5L, 1L, 4L, 1L, 1L, 2, 1, double(4), SSE = 0, level = double(9),
    trend = double(9), seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(typed), "HoltWinters argument 2 must be an integer vector"))
shape <- tryCatch(.C(hw, as.double(1:12), 12L, .3, .1, .2,
    5L, 1L, 4L, 1L, 1L, 2, 1, double(4), SSE = 0, level = double(1),
    trend = double(9), seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(shape), "HoltWinters level needs at least 9 elements, received 1"))
"#;
        session
            .eval_script(script)
            .expect("stats HoltWinters native oracle regression");
    }

    #[test]
    fn stats_multi_burg_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
mb <- get("C_multi_burg", asNamespace("stats"))
numeq <- function(x, y, tol = 1e-13) length(x) == length(y) && max(abs(x - y)) < tol
x1 <- c(1,-2,3,.5,-1,4,2,-3,1.5,0,2.5,-.5)
z <- .C(mb, 12L, resid = as.double(x1), 2L, 1L,
    coefs = rep(55.5, 3), pacf = rep(66.5, 3), var = rep(77.5, 3),
    aic = rep(88.5, 3), order = 99L, 0L, 1L)
stopifnot(identical(sprintf("%.17e", z$coefs),
    c("1.00000000000000000e+00", "3.42725664939107832e-01",
      "2.16966556012594874e-01")))
stopifnot(identical(sprintf("%.17e", z$pacf),
    c("6.65000000000000000e+01", "-2.81622911694510702e-01",
      "-2.16966556012594874e-01")))
stopifnot(identical(sprintf("%.17e", z$var),
    c("4.41666666666666696e+00", "4.06637436560511745e+00",
      "3.87495188072040886e+00")))
stopifnot(identical(sprintf("%.17e", z$aic),
    c("1.78246231651694593e+01", "1.88330213981310379e+01",
      "2.02543989381952443e+01")))
stopifnot(identical(z$order, 2L))
stopifnot(identical(sprintf("%.17e", z$resid[3:6]),
    c("2.53151522613437940e+00", "1.09424388279213392e+00",
      "-1.77737499492661488e-01", "3.76575761306718970e+00")))
stopifnot(identical(z$resid[1:2], c(0, 0)))

## Sentinels beyond the native extents survive copy-back, including the
## unread first PACF cuboid face that GNU never initializes.
zs <- .C(mb, 12L, resid = c(as.double(x1), 901.25, 902.5), 2L, 1L,
    coefs = c(rep(55.5, 3), 903), pacf = c(rep(66.5, 3), 904),
    var = c(rep(77.5, 3), 905), aic = c(rep(88.5, 3), 906),
    order = c(99L, 98L), 1L, 1L)
stopifnot(identical(zs$resid[13:14], c(901.25, 902.5)))
stopifnot(identical(zs$coefs[4], 903), identical(zs$pacf[4], 904))
stopifnot(identical(zs$var[4], 905), identical(zs$aic[4], 906))
stopifnot(identical(zs$order, c(0L, 98L)), identical(zs$pacf[1], 66.5))

## The multivariate Burg solve agrees with the pinned GNU neighbor; dense
## Householder arithmetic is compared numerically because the C compilation
## contracts a few floating operations differently by instruction selection.
xm <- c(1,-.5,2,.3,-1,1.5,0,.7,-.2,.9, .2,1,-.3,1.2,.5,-.8,1.7,.1,-.4,.6)
zm <- .C(mb, 10L, resid = as.double(xm), 2L, 2L,
    coefs = double(12), pacf = double(12), var = double(12),
    aic = double(3), order = integer(1), 1L, 1L)
stopifnot(identical(zm$order, 2L))
stopifnot(numeq(zm$coefs[5:12], c(.4194719519278076, -.6005906072977849,
    -.8079965300194567, .3745500568284361, .2528040142083884,
    -.5589894740709417, -.2443391587925382, .4206357756342279), 2e-14))
stopifnot(numeq(zm$aic, c(-4.167904989231057, -9.886374145523503,
    -9.977840225743108), 2e-13))

## Order zero never reads the variance-method value inside burg0.
z0 <- .C(mb, 10L, resid = as.double(xm), 0L, 2L,
    coefs = double(4), pacf = double(4), var = double(4),
    aic = double(1), order = integer(1), 1L, 99L)
stopifnot(identical(z0$order, 0L), identical(z0$coefs, c(1,0,0,1)))
errm <- tryCatch(.C(mb, 10L, resid = as.double(xm), 1L, 2L,
    coefs = double(8), pacf = double(8), var = double(8),
    aic = double(2), order = integer(1), 1L, 99L), error = function(e) e)
stopifnot(identical(conditionMessage(errm), "Invalid vmethod"))
count <- tryCatch(.C(mb, 12L), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 11 for 'multi_burg'"))
shape <- tryCatch(.C(mb, 12L, resid = as.double(x1), 2L, 1L,
    coefs = double(2), pacf = double(3), var = double(3),
    aic = double(3), order = integer(1), 1L, 1L), error = function(e) e)
stopifnot(identical(conditionMessage(shape),
    "multi_burg argument 5 needs at least 3 elements, received 2"))
"#;
        session
            .eval_script(script)
            .expect("stats multi_burg native oracle regression");
    }

    #[test]
    fn stats_stl_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cs <- get("C_stl", asNamespace("stats"))
x37 <- 1:37/3 + ((1:37) %% 6)/8 + ((1:37)^2 %% 11)/20
n <- 37L
runstl <- function(ns, nt, nl, sd, td, ld, sj, tj, lj, ni, no) {
    .Fortran(cs, as.double(x37), n, 6L, as.integer(ns), as.integer(nt), as.integer(nl),
        as.integer(sd), as.integer(td), as.integer(ld),
        nsjump = as.integer(sj), ntjump = as.integer(tj), nljump = as.integer(lj),
        ni = as.integer(ni), no = as.integer(no),
        weights = double(n), seasonal = double(n), trend = double(n))
}
w0 <- double(n); s0 <- double(n); t0 <- double(n)
vis <- withVisible(.Fortran(cs, as.double(x37), n, 6L, 9L, 5L, 5L, 0L, 1L, 1L,
    nsjump = 1L, ntjump = 1L, nljump = 1L, ni = 1L, no = 6L,
    weights = w0, seasonal = s0, trend = t0))
z14 <- vis$value
stopifnot(vis$visible)
stopifnot(identical(w0, double(n)), identical(s0, double(n)), identical(t0, double(n)))
stopifnot(identical(length(z14), 17L))
stopifnot(identical(paste(names(z14), collapse = "|"),
    "|||||||||nsjump|ntjump|nljump|ni|no|weights|seasonal|trend"))
stopifnot(identical(paste(vapply(z14, typeof, ""), collapse = ","),
    "double,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,double,double,double"))
stopifnot(identical(paste(sprintf("%.17e", z14$weights), collapse = " "),
    "0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 9.45216049382715973e-01 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 9.02453560245242925e-01 1.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00"))
stopifnot(identical(paste(sprintf("%.17e", z14$seasonal), collapse = " "),
    "-9.26233071821718906e-02 -1.93347514064529769e-01 -2.06653429758244828e-01 5.26986728896100057e-02 4.13388899975568436e-01 2.65487760838833790e-02 -9.25820360013632632e-02 -1.93422490936690117e-01 -2.06635126925722140e-01 5.26833769391012174e-02 4.13417914129570796e-01 2.65731564485043592e-02 -9.25226019426239471e-02 -1.93571688612452275e-01 -2.06602862328117587e-01 5.26652260220627846e-02 4.13469158760677635e-01 2.66132523139159874e-02 -9.24101781258827720e-02 -1.93799778283914814e-01 -2.06552769629976513e-01 5.25613864115012930e-02 4.13531010183398717e-01 2.66400793500468740e-02 -9.23370532899913249e-02 -1.93832845054514868e-01 -2.06537862792455340e-01 5.24882303044243922e-02 4.13550036869340221e-01 2.66465797477351621e-02 -9.22865958427203509e-02 -1.93847985907478371e-01 -2.06532646901467221e-01 5.24438810969677927e-02 4.13559740284329236e-01 2.66482994276183681e-02 -9.22483862255013415e-02"))
stopifnot(identical(paste(sprintf("%.17e", z14$trend), collapse = " "),
    "9.49703940874933261e-01 1.31001418073119691e+00 1.67032442058745967e+00 2.03063466044372376e+00 2.02827776669109916e+00 2.41459656801289757e+00 2.80091536933469687e+00 3.29127524813020944e+00 3.78163512692571535e+00 3.83023481115346609e+00 3.87824875253709944e+00 4.31455234390652631e+00 4.75085593527595673e+00 5.29122939880203713e+00 5.83160286232810954e+00 5.93020924944808403e+00 6.02819750790598174e+00 6.02819750790598974e+00 7.31046644495058207e+00 7.31046644495058207e+00 7.54561919593620711e+00 7.78077194692182328e+00 7.92813565648326080e+00 8.46440302155329682e+00 9.00067038662331420e+00 9.36049951172117112e+00 9.64567230737504566e+00 9.93084510302890955e+00 1.01770992616405866e+01 1.04233534202522637e+01 1.07919340364132044e+01 1.11605146525741450e+01 1.14957020524052567e+01 1.18308894522363666e+01 1.18308894522363666e+01 1.18308894522363666e+01 1.18308894522363666e+01"))
z15 <- runstl(19, 9, 7, 0, 2, 1, 2, 1, 1, 1, 15)
stopifnot(identical(paste(sprintf("%.17e", z15$weights), collapse = " "),
    "9.96145725849355568e-01 9.97175085397639216e-01 0.00000000000000000e+00 2.83246994916863726e-01 9.96733966270546445e-01 8.40637568851757777e-01 9.93179804753777984e-01 7.04087466280393093e-01 9.45014120729218199e-01 9.91438200223774380e-01 8.18434827176470203e-01 6.74655969753679363e-01 9.98444830749020018e-01 7.08408763573495470e-01 9.42039155536270600e-01 9.99259359552795212e-01 9.89180455674537829e-01 9.45216049382715973e-01 0.00000000000000000e+00 9.39384127376218681e-01 9.97565769962482474e-01 9.96138625939671618e-01 9.88529730474280721e-01 9.51165968014540897e-01 0.00000000000000000e+00 9.43264583958061897e-01 9.98888073333945470e-01 9.95672655393356587e-01 8.92626909809983937e-01 1.61974374450479519e-01 9.95298134653724742e-01 1.59083218717593677e-01 7.91640302880484703e-01 9.82556802705846111e-01 9.47625408211717257e-01 3.38855971786515942e-01 9.55126501182912757e-01"))
stopifnot(identical(paste(sprintf("%.17e", z15$seasonal), collapse = " "),
    "-1.73300847833082361e-01 7.28192271370955158e-02 2.82022974551794127e-02 1.00138694197129077e-01 2.60625594297320795e-01 -2.86542353089221991e-01 -1.73679222242442477e-01 7.14146326302193823e-02 2.68023589166442588e-02 9.96017964862820487e-02 2.61817295076030132e-01 -2.84039909272028379e-01 -1.74047556848848789e-01 7.00190169845495702e-02 2.54104726176545836e-02 9.90723268021157372e-02 2.63015248313389127e-01 -2.81535829456256215e-01 -1.74554410595202630e-01 6.87504027022235176e-02 2.40392629241580544e-02 9.81821825221026595e-02 2.64048560520879994e-01 -2.78212496288193112e-01 -1.75153547524464132e-01 6.73949062317595327e-02 2.25891244055392744e-02 9.72192049866451719e-02 2.65012414258641416e-01 -2.74956575079756738e-01 -1.75599332457883089e-01 6.58841159524116565e-02 2.14685300772323902e-02 9.65281161718842817e-02 2.65864266628483059e-01 -2.72109783756939061e-01 -1.75996920493979137e-01"))
stopifnot(identical(paste(sprintf("%.17e", z15$trend), collapse = " "),
    "6.91162147143841388e-01 1.05939275857576076e+00 1.42577571500558320e+00 1.79193460420195194e+00 2.16881053743740848e+00 2.52430206831832660e+00 2.86317929361865442e+00 3.18916222888536049e+00 3.50198320222580417e+00 3.80173412154899770e+00 4.11549378678358657e+00 4.45982444800583000e+00 4.82224117976243960e+00 5.19191441851533231e+00 5.55218342821780464e+00 5.88865021222868190e+00 6.19580838559317471e+00 6.48959392497813337e+00 6.79202982089874396e+00 7.09979626569734545e+00 7.40849406658448029e+00 7.74559002588473966e+00 8.09517629174776943e+00 8.43907384794786708e+00 8.79172380917657392e+00 9.14961574421586832e+00 9.50717443639234006e+00 9.87414283652867475e+00 1.02154501932165225e+01 1.05254755665695185e+01 1.08251584758634927e+01 1.11319389318188264e+01 1.14525361469189804e+01 1.18185041418670487e+01 1.21845402318065918e+01 1.25553558045076947e+01 1.29291357391710200e+01"))
## The consuming public lattice rides the same registered Fortran kernel,
## including robustness iteration counts and mutated jump scalars.
xp <- ts(x37, frequency = 6)
zp <- stl(xp, s.window = 9, t.window = 5, l.window = 5,
    s.degree = 0, t.degree = 1, l.degree = 1,
    s.jump = 1, t.jump = 1, l.jump = 1, inner = 1, outer = 6)
stopifnot(identical(as.numeric(zp$time.series[, "seasonal"]), z14$seasonal))
stopifnot(identical(as.numeric(zp$time.series[, "trend"]), z14$trend))
stopifnot(identical(zp$weights, z14$weights))
stopifnot(identical(zp$win, c(s = 9L, t = 5L, l = 5L)))
stopifnot(identical(zp$deg, c(s = 0L, t = 1L, l = 1L)))
stopifnot(identical(zp$jump, c(s = 1L, t = 1L, l = 1L)))
stopifnot(identical(zp$inner, 1L), identical(zp$outer, 6L))
stopifnot(identical(conditionMessage(tryCatch(stl(xp, s.window = 7, s.degree = 2), error = function(e) e)),
    "s.degree must be 0 or 1"))
## The registered entry consumes exactly n series elements and copy-backs
## only the first n output elements; caller tails are unread and preserved.
xpre <- c(as.double(rep(1:4, 3)), 901, 902, 903)
rw0 <- c(double(12), 991, 992, 993); se0 <- rw0; tr0 <- rw0
zp <- .Fortran(cs, xpre, 12L, 4L, 7L, 5L, 5L, 1L, 1L, 1L,
    1L, 1L, 1L, 2L, 0L, weights = rw0, seasonal = se0, trend = tr0)
stopifnot(identical(zp$weights[13:15], c(991, 992, 993)))
stopifnot(identical(zp$seasonal[13:15], c(991, 992, 993)))
stopifnot(identical(zp$trend[13:15], c(991, 992, 993)))
stopifnot(identical(sprintf("%.17e", zp$seasonal[1:3]),
    c("-1.50000000000000022e+00", "-4.99999999999999944e-01",
      "5.00000000000000555e-01")))
stopifnot(identical(conditionMessage(tryCatch(.Fortran(cs, as.double(1:4)),
    error = function(e) e)),
    "Incorrect number of arguments (1), expecting 17 for 'stl'"))
badtype <- tryCatch(.Fortran(cs, as.double(1:4), as.double(4), 4L, 7L, 5L, 5L,
    1L, 1L, 1L, 1L, 1L, 1L, 2L, 0L, double(4), double(4), double(4)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badtype), "stl argument 2 must be an integer vector"))
badshape <- tryCatch(.Fortran(cs, as.double(1:4), 4L, 4L, 7L, 5L, 5L,
    1L, 1L, 1L, 1L, 1L, 1L, 2L, 0L, double(3), double(4), double(4)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badshape),
    "stl argument 15 needs at least 4 elements, received 3"))
"#;
        session
            .eval_script(script)
            .expect("stats stl native oracle regression");
    }

    #[test]
    fn stats_pppred_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cp <- get("C_pppred", asNamespace("stats"))
model <- c(
    2,2,2,6,2,
    .125,-.25,1.5,
    .999107042882139,.123456789123456,-.375125125125,.777777777777777,
    .600000000000001,-.4000000000000004,.2500000000000002,.8999999999999999,
    -1.07688629413251,-1.18120551531693,-1.28844043071873,-1.35641138647845,
    -1.36013773136577,-1.28280038068625,
    .0144356792709859,.130170066960689,.252898692279257,.377878748175369,
    .500299502860849,.61542743761507,
    -1,-.2,0,.7,2,3.5,
    -2,-.5,0,1,1.5,4,
    902.5)
x <- c(-.75,-.2,.1,1.25, .5,-.3,.8,1.1, 901.25)
y0 <- structure(rep(3.5, 9), dim = c(3L, 3L), foo = "kept")
sc0 <- structure(rep(7.75, 13), foo = "scratch")
z <- .Fortran(cp, np = as.integer(c(4L, 991L)), x = x, smod = model,
    y = y0, sc = sc0, NAOK = TRUE, DUP = TRUE, PACKAGE = "stats")
stopifnot(identical(paste(names(z), collapse = "|"), "np|x|smod|y|sc"))
stopifnot(identical(sprintf("%a", z$y),
    c("-0x1.825c68c9ba528p-1", "-0x1.b4fd2a63bafc2p-1",
      "-0x1.dc04009678443p-1", "-0x1.f81aa540baf83p-1",
      "0x1.c009406f1f4b4p-1", "0x1.7d55b69bb8d9fp-1",
      "0x1.f30cbc94dcee7p-1", "0x1.f17f49d742584p-1",
      "0x1.cp+1")))
stopifnot(identical(sprintf("%a", z$sc),
    c("0x1.199999999999ap+0", "0x1.0cccccccccccdp+1", "0x1.8p+1",
      "0x1.0666666666666p+2", "0x1.4666666666666p+2", "0x1.8666666666666p+2",
      "0x1.d907412ea5a0cp-7", "0x1.0a969aa41d43cp-3",
      "0x1.02f7dff2298cep-2", "0x1.82f2a58511075p-2",
      "0x1.002741a5fc1c8p-1", "0x1.3b194e1b3c511p-1", "0x1.fp+2")))
stopifnot(identical(sprintf("%a", z$smod[length(z$smod)]), "0x1.c34p+9"))
stopifnot(identical(dim(z$y), c(3L, 3L)), identical(attr(z$y, "foo"), "kept"))
stopifnot(identical(attr(z$sc, "foo"), "scratch"))
stopifnot(identical(y0, structure(rep(3.5, 9), dim = c(3L, 3L), foo = "kept")))

## GNU's CACM347 permutation temporaries truncate most fractional parts but
## leave the exact tied-projection lattice and both output tails intact.
mt <- c(1,1,1,6,1,0,1,1,1,20,0,10,21,1,11,2,0,1,2,0,1,902.5)
xt <- c(-1,0,.5,1,1.5,2,3,901.25)
zt <- .Fortran(cp, as.integer(c(7L, 991L)), xt, mt, rep(3.5, 8), rep(7.75, 13))
stopifnot(identical(sprintf("%a", zt[[4]]),
    c("0x0p+0", "0x0p+0", "0x1.6p+2", "0x1.4p+3", "0x1p+4",
      "0x1.4p+4", "0x1.4p+4", "0x1.cp+1")))
stopifnot(identical(sprintf("%a", zt[[3]][10:21]),
    c("0x0p+0", "0x1p+0", "0x1.4p+3", "0x1.6p+3", "0x1.5p+4", "0x1.4p+4",
      "0x0p+0", "0x0p+0", "0x1p+0", "0x1p+0", "0x1p+1", "0x1p+1")))
stopifnot(identical(sprintf("%a", zt[[5]]),
    c("0x1p+1", "0x1.4p+2", "0x1.8p+1", "0x1.8p+2", "0x1.0666666666666p+2",
      "0x1p+0", "0x1.4p+4", "0x0p+0", "0x1.4p+3", "0x1.5p+4",
      "0x1p+0", "0x1.6p+3", "0x1.fp+2")))

## A zero-term packed model reads neither x nor the sorting workspace, exactly
## as GNU's shortened-constant-model neighbor does.
zz <- .Fortran(cp, 5L, double(), c(1,1,1,24,0,3,1,902.5), rep(3.5, 6), double())
stopifnot(identical(zz[[4]], c(3,3,3,3,3,3.5)))
stopifnot(identical(length(zz[[2]]), 0L), identical(length(zz[[5]]), 0L))

mnna <- mt; mnna[10] <- NA
naerr <- tryCatch(.Fortran(cp, 7L, xt, mnna, rep(3.5, 8), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(naerr), "NA/NaN/Inf in foreign function call (arg 3)"))
count <- tryCatch(.Fortran(cp, 4L), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 5 for 'pppred'"))
badtype <- tryCatch(.Fortran(cp, as.double(4), xt, mt, rep(3.5, 8), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badtype), "pppred argument 1 must be an integer vector"))
badshape <- tryCatch(.Fortran(cp, 7L, xt, mt, double(), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badshape),
    "pppred argument 4 needs at least 7 elements, received 0"))
"#;
        session
            .eval_script(script)
            .expect("stats pppred native oracle regression");
    }

    #[test]
    fn stats_supsmu_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cs <- get("C_supsmu", asNamespace("stats"))
x <- (0:23)/23
y <- sin(x*6)+x*.25+rep(c(.03,-.02),12)
n <- length(x)
smo0 <- structure(rep(3.5, n+2L), foo = "kept")
sc0 <- rep(7.75, 7L*n+2L)
z <- .Fortran(cs, as.integer(c(n,991L)), c(x,901.25,902.5), c(y,903.25,904.5),
    c(rep(1,n),905.25,906.5), as.integer(c(1L,992L)), c(.3,993.25), double(),
    smo = smo0, sc = sc0, edf = c(6.25,995.25))
stopifnot(identical(paste(names(z), collapse="|"), "|||||||smo|sc|edf"))
stopifnot(max(abs(z$smo[1:4] - c(0x1.d839c6be5bccp-3, 0x1.6c80a957cd02ep-2,
    0x1.ece46f506c1fdp-2, 0x1.36a41aa4859e6p-1))) < 2e-14)
stopifnot(max(abs(z$sc[1:4] - c(0x1.4a187c0c2aaep-2, 0x1.290b43bd6a956p-3,
    0x1.56ac8031cafp-4, 0x1.04ad3877cd686p-3))) < 2e-14)
stopifnot(identical(z$smo[(n+1):(n+2)], c(3.5,3.5)))
stopifnot(identical(z$sc[(7*n+1):(7*n+2)], c(7.75,7.75)))
stopifnot(identical(z$edf, c(6.25,995.25)))
stopifnot(identical(attr(z$smo, "foo"), "kept"))
stopifnot(identical(smo0, structure(rep(3.5, n+2L), foo = "kept")))

## Automatic selection writes edf and all seven column-major scratch columns;
## the two caller tail slots remain untouched.
za <- .Fortran(cs, n, x, y, rep(1,n), 1L, 0, 0, rep(3.5,n+2L),
    rep(7.75,7L*n+2L), c(6.25,995.25))
stopifnot(identical(za[[10]], c(0,995.25)))
stopifnot(identical(za[[8]][(n+1):(n+2)], c(3.5,3.5)))
stopifnot(identical(za[[9]][(7*n+1):(7*n+2)], c(7.75,7.75)))
stopifnot(max(abs(za[[8]][1:4] - c(0x1.e1659cf5927acp-5, 0x1.0f55c55be3df1p-2,
    0x1.e27ed719156edp-2, 0x1.4ee86722e1953p-1))) < 7e-14)

## The constant boundary is a weighted mean and genuinely leaves sc/edf
## unread, including GNU's zero-length unused scalar/workspace neighbor.
zc <- .Fortran(cs, 3L, rep(2,3), c(1,3,7), c(1,2,3), integer(), double(), double(),
    rep(3.5,5), double(), double())
stopifnot(identical(zc[[8]], c(14/3,14/3,14/3,3.5,3.5)))
stopifnot(identical(length(zc[[9]]), 0L), identical(length(zc[[10]]), 0L))
zw <- .Fortran(cs, 1L, 2, 3, 0, integer(), double(), double(), rep(3.5,3), double(), double())
stopifnot(identical(zw[[8]], c(0,3.5,3.5)))

xn <- x; xn[2] <- NA
naerr <- tryCatch(.Fortran(cs,n,xn,y,rep(1,n),1L,0,0,rep(0,n),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(naerr), "NA/NaN/Inf in foreign function call (arg 2)"))
count <- tryCatch(.Fortran(cs, 1L), error=function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 10 for 'supsmu'"))
badtype <- tryCatch(.Fortran(cs, as.double(n),x,y,rep(1,n),1L,0,0,rep(0,n),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(badtype), "supsmu argument 1 must be an integer vector"))
short <- tryCatch(.Fortran(cs,n,x,y,rep(1,n),1L,0,0,rep(0,n-1L),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(short),
    "supsmu argument 8 needs at least 24 elements, received 23"))
"#;
        session
            .eval_script(script)
            .expect("stats supsmu native oracle regression");
    }

    /// GNU arithmetic.c's copyMostAttrib lattice exactly: class and user
    /// attributes copy only from operands whose length is the result length
    /// (right first, left overwriting conflicts), while names and array
    /// shape rebuild through R_binary's separate dimension lattice.
    #[test]
    fn binary_arithmetic_copy_most_attribs_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
ob <- structure(1, class = "test", foo = "kept")
ob <- 1 + ob
stopifnot(is.object(ob), identical(class(ob), "test"), identical(attr(ob, "foo"), "kept"))
stopifnot(!identical(ob, unclass(ob)))

a <- structure(1, class = "A", foo = "la", extra = 1)
b <- structure(2, class = "B", foo = "rb", bar = 2)
ab <- a + b
stopifnot(identical(class(ab), "A"), identical(attr(ab, "foo"), "la"))
stopifnot(identical(attr(ab, "bar"), 2), identical(attr(ab, "extra"), 1))
stopifnot(identical(names(attributes(ab)), c("class", "foo", "bar", "extra")))
ba <- b + a
stopifnot(identical(class(ba), "B"), identical(attr(ba, "foo"), "rb"))
stopifnot(identical(names(attributes(ba)), c("class", "foo", "extra", "bar")))

short <- structure(1, class = "S", foo = "short")
long <- structure(1:3, class = "L", foo = "long", bar = "bl")
stopifnot(is.null(attributes(short + 1:3)), is.null(attributes(1:3 + short)))
stopifnot(identical(class(short + long), "L"), identical(class(long + short), "L"))
recycled <- structure(1, class = "One") + structure(1:2, foo = "two", bar = "twobar")
stopifnot(is.null(attr(recycled, "class")), identical(attr(recycled, "foo"), "two"))
stopifnot(identical(attr(recycled, "bar"), "twobar"))

nx <- structure(1, names = "nx")
ny <- structure(2, names = "ny")
stopifnot(identical(names(nx + ny), "nx"), identical(names(ny + nx), "ny"))
nshort <- structure(9, names = "shortn")
nlong <- structure(1:3, names = c("l1", "l2", "l3"))
stopifnot(identical(names(nshort + nlong), c("l1", "l2", "l3")))
stopifnot(is.null(names(nshort + 1:3)), is.null(names(1:3 + nshort)))

m1 <- matrix(1:4, 2, 2, dimnames = list(c("ar1", "ar2"), c("ac1", "ac2")))
m2 <- matrix(5:8, 2, 2, dimnames = list(c("br1", "br2"), c("bc1", "bc2")))
mm <- m1 + m2
stopifnot(identical(dim(mm), c(2L, 2L)))
stopifnot(identical(dimnames(mm), list(c("ar1", "ar2"), c("ac1", "ac2"))))
stopifnot(identical(names(attributes(mm)), c("dim", "dimnames")))
stopifnot(identical(dimnames(matrix(1:4, 2, 2) + m2), dimnames(m2)))
err <- tryCatch(m1 + matrix(1:4, 1, 4), error = function(e) e)
stopifnot(identical(conditionMessage(err), "non-conformable arrays"))

mc <- structure(matrix(1:4, 2, 2), class = "MC", foo = "mfoo")
md <- structure(matrix(2:5, 2, 2), class = "MD", bar = "mbar")
mcd <- mc + md
stopifnot(identical(class(mcd), "MC"), identical(attr(mcd, "foo"), "mfoo"))
stopifnot(identical(attr(mcd, "bar"), "mbar"))
stopifnot(identical(names(attributes(mcd)), c("class", "bar", "foo", "dim")))
stopifnot(identical(dim(matrix(numeric(0), 0, 2) + 1), c(0L, 2L)))

warn <- NULL
a1 <- array(5, dim = c(1, 1), dimnames = list("arow", "acol"))
plain <- withCallingHandlers(a1 + 1:3, warning = function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(is.null(dim(plain)), identical(as.numeric(plain), c(6, 7, 8)))
stopifnot(grepl("Recycling array of length 1 in array-vector arithmetic", warn, fixed = TRUE))
warn <- NULL
rec <- withCallingHandlers(1:3 + 1:2, warning = function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(identical(rec, c(2L, 4L, 4L)))
stopifnot(identical(warn, "longer object length is not a multiple of shorter object length"))

zc <- structure(numeric(0), class = "Z", foo = "zfoo")
stopifnot(is.null(attributes(zc + 1)))
ze <- structure(numeric(0), names = character(0), foo = "zf") + 1
stopifnot(identical(names(attributes(ze)), "names"), identical(names(ze), character(0)))
zright <- numeric(0) + structure(numeric(0), names = character(0), foo = "zf")
stopifnot(is.null(attributes(zright)))
cplx <- structure(1 + 2i, class = "CC", foo = "cfoo")
cz <- 1 + cplx
stopifnot(is.object(cz), identical(class(cz), "CC"), identical(attr(cz, "foo"), "cfoo"))
"#;
        session
            .eval_script(script)
            .expect("binary arithmetic copyMostAttrib oracle regression");
    }

    /// GNU row/col(as.factor=TRUE) turn index matrices into factors whose
    /// levels span the relevant dimension while retaining the matrix dim.
    #[test]
    fn row_col_as_factor_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
x <- col(matrix(0, 5, 5), as.factor=TRUE)
stopifnot(identical(dim(x), c(5L, 5L)), identical(levels(x), as.character(1:5)))
stopifnot(identical(as.integer(x[, 1]), rep(1L, 5)), identical(as.integer(x[, 5]), rep(5L, 5)))
y <- row(matrix(0, 2, 3), as.factor=TRUE)
stopifnot(identical(levels(y), c("1", "2")), identical(as.integer(y[2, 3]), 2L))
"#;
        session
            .eval_script(script)
            .expect("row/col as.factor oracle regression");
    }

    /// GNU bind.c's atomic lattice exactly: complex operands produce a
    /// complex matrix, integer/logical/raw keep their own modes when they
    /// are the lattice summit, and integer NA coercion to complex carries
    /// NA+0i rather than NA+NAi. GNU solve.R's qr.solve then answers the
    /// PR#13305 least-squares probe through qr.coef.
    #[test]
    fn cbind_complex_atomic_lattice_and_qr_solve_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
x <- cbind(as.complex(1:3), as.complex(1))
stopifnot(is.complex(x), identical(dim(x), c(3L, 2L)))
stopifnot(identical(x, matrix(as.complex(c(1:3, 1, 1, 1)), 3, 2)))
rx <- rbind(as.complex(1:3), as.complex(1))
stopifnot(is.complex(rx), identical(dim(rx), c(2L, 3L)))
stopifnot(identical(typeof(cbind(TRUE, FALSE)), "logical"))
stopifnot(identical(typeof(cbind(1:2, 3:4)), "integer"))
stopifnot(identical(typeof(cbind(as.raw(1:2), as.raw(3:4))), "raw"))
nx <- cbind(c(NA_integer_, 1L), as.complex(1))
stopifnot(is.na(nx[1, 1]), identical(Im(nx[1, 1]), 0))
ans <- capture.output(qr.solve(cbind(as.complex(1:11), as.complex(1)),
    as.complex(2*(20:30))))
stopifnot(identical(ans, "[1]  2+0i 38+0i"))
"#;
        session
            .eval_script(script)
            .expect("cbind complex/qr.solve GNU oracle regression");
    }

    /// GNU bind.c's deparse.level lattice exactly: the control argument is
    /// consumed only under its exact post-dots tag, level 1 names symbols
    /// alone, level 2 deparses calls through the abbreviated one-line
    /// lattice, matrix margins keep their own dimnames, and the data-frame
    /// method's expression labels ignore deparse.level.
    #[test]
    fn cbind_rbind_deparse_level_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
x <- 1:2
verylongsymbolname <- 1:2
stopifnot(identical(colnames(cbind(x, x + 1)), c("x", "")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 0)), NULL))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 2)), c("x", "x + 1")))
stopifnot(identical(rownames(rbind(x, x + 1, deparse.level = 2)), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(verylongsymbolname, deparse.level = 1)), "verylongsymbolname"))
stopifnot(identical(colnames(cbind(verylongsymbolname, deparse.level = 2)), "verylongsy..."))
stopifnot(identical(colnames(cbind(log(sqrt(x + 1)), deparse.level = 2)), "log(sqrt(x..."))
stopifnot(identical(colnames(cbind(foo = x, bar = x + 1, deparse.level = 0)), c("foo", "bar")))
m <- matrix(1:4, 2, 2)
stopifnot(identical(colnames(cbind(m, x, deparse.level = 1)), c("", "", "x")))
mc <- matrix(1:4, 2, 2, dimnames = list(c("r1", "r2"), c("c1", "c2")))
stopifnot(identical(dimnames(cbind(mc, x, deparse.level = 2)),
    list(c("r1", "r2"), c("c1", "c2", "x"))))
df <- data.frame(a = 1:2)
stopifnot(identical(names(cbind(df, x, x + 1, deparse.level = 0)), c("a", "x", "x + 1")))
stopifnot(identical(names(cbind(df, x, x + 1, deparse.level = 2)), c("a", "x", "x + 1")))
rdf <- rbind(df, x, deparse.level = 2)
stopifnot(identical(dim(rdf), c(3L, 1L)), identical(rdf$a, c(1L, 2L, 1L)),
    identical(row.names(rdf), c("1", "2", "3")))
partial <- cbind(x, x + 1, deparse = 2)
stopifnot(identical(dim(partial), c(2L, 3L)),
    identical(colnames(partial), c("x", "", "deparse")))
repeated <- tryCatch(cbind(x, deparse.level = 1, x + 1, deparse.level = 2),
    error = function(e) conditionMessage(e))
stopifnot(identical(repeated,
    "formal argument \"deparse.level\" matched by multiple actual arguments"))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 2.9)), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = "2")), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = TRUE)), c("x", "")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = NULL)), NULL))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = )), c("x", "")))
stopifnot(identical(cbind(deparse.level = 2), NULL))
stopifnot(identical(cbind(NULL, deparse.level = 2), NULL))
stopifnot(identical(dim(cbind(numeric(0), deparse.level = 2)), c(0L, 1L)))
lang <- cbind(quote(a + b), 1:3, deparse.level = 2)
stopifnot(is.list(lang), identical(dim(lang), c(3L, 2L)),
    identical(colnames(lang), c("quote(a + ...", "1:3")),
    identical(typeof(lang[[1]]), "symbol"), identical(lang[[2]], as.name("a")))
z <- quote(a)
symbind <- cbind(z, 1:2, deparse.level = 2)
stopifnot(is.list(symbind), identical(dim(symbind), c(2L, 2L)),
    identical(colnames(symbind), c("z", "1:2")),
    identical(symbind[[1]], as.name("a")), identical(symbind[[2]], as.name("a")))
exprerr <- tryCatch(cbind(expression(a + b), 1:2, deparse.level = 2),
    error = function(e) conditionMessage(e))
stopifnot(identical(exprerr, "cannot create a matrix from type 'expression'"))
"#;
        session
            .eval_script(script)
            .expect("cbind/rbind deparse.level GNU oracle regression");
    }

    /// GNU attach/detach search-path lattice exactly: attach deparses its
    /// substitution into the default search name, detach() removes position
    /// two invisibly, a numeric first actual is itself the position, and a
    /// character name selects the matching search entry.
    #[test]
    fn attach_detach_default_and_position_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
attach(mtcars)
stopifnot(identical(search()[2], "mtcars"), exists("qsec"))
invisible(detach())
stopifnot(!identical(search()[2], "mtcars"), !exists("qsec"))
attach(list(aa = 1), name = "aaenv")
attach(list(bb = 2), name = "bbenv")
stopifnot(identical(search()[2], "bbenv"), identical(search()[3], "aaenv"))
invisible(detach(2))
stopifnot(identical(search()[2], "aaenv"))
invisible(detach("aaenv"))
stopifnot(search()[2] != "aaenv")
bad <- tryCatch(detach("no-such-attached-environment"),
    error = function(e) conditionMessage(e))
stopifnot(identical(bad, "invalid 'name' argument"))
"#;
        session
            .eval_script(script)
            .expect("attach/detach GNU oracle regression");
    }

    /// GNU getConnection rematerializes a live table entry with the same
    /// integer index, flavor class, and conn_id identity, including after a
    /// failed gzcon call leaves the source text connection undamaged.
    #[test]
    fn get_connection_identity_after_failed_gzcon_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(getConnection(1), stdout()))
ac <- getAllConnections()
tc <- textConnection("x", "w")
idx <- as.integer(tc)
stopifnot(identical(getConnection(idx), tc),
    identical(getConnection(as.character(idx)), tc))
try(f <- gzcon(tc))
newC <- getAllConnections()[is.na(match(getAllConnections(), ac))]
gg <- tryCatch(getConnection(newC), error = identity)
stopifnot(identical(gg, tc))
close(tc)
missing <- tryCatch(getConnection(99), error = function(e) conditionMessage(e))
stopifnot(identical(missing, "there is no connection 99"))
"#;
        session
            .eval_script(script)
            .expect("getConnection GNU oracle regression");
    }

    /// GNU matrix treats syntactically missing extents as shape-inference
    /// holes rather than forcing them to the logical-TRUE missing marker.
    #[test]
    fn matrix_missing_extent_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
stopifnot(identical(dim(matrix(1:6, , 3)), c(2L, 3L)),
    identical(dim(matrix(1:6, 2, )), c(2L, 3L)),
    identical(dim(matrix(rnorm(50), , 2)), c(25L, 2L)))
"#,
            )
            .expect("matrix missing-extent GNU oracle regression");
    }

    /// GNU na.action reads the attribute for atomic vectors and the list
    /// component for model-like lists; the all-excluded naresid lattice
    /// consequently pads even a zero-length input back to one NA.
    #[test]
    fn naresid_all_excluded_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
x <- NA_real_
na.act <- na.action(na.exclude(x))
z <- naresid(na.act, rep(0, 0))
stopifnot(identical(z, x))
fit <- list(na.action = structure(1L, class = "exclude"), other = 2)
stopifnot(identical(na.action(fit), fit$na.action))
"#,
            )
            .expect("naresid all-excluded GNU oracle regression");
    }

    /// GNU mostattributes<- installs ordinary attributes wholesale but
    /// validates names/dim/dimnames against the object's shape before
    /// installing those special attributes.
    #[test]
    fn mostattributes_dataframe_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
x <- women
mostattributes(x) <- attributes(women)
stopifnot(identical(names(x), c("height", "weight")), inherits(x, "data.frame"))
y <- 1:4
mostattributes(y) <- list(names=letters[1:4], dim=c(2,2),
    dimnames=list(c("r1","r2"),c("c1","c2")), foo="bar")
stopifnot(identical(dim(y), c(2L, 2L)), is.null(names(y)),
    identical(attr(y, "foo"), "bar"),
    identical(dimnames(y), list(c("r1","r2"),c("c1","c2"))))
z <- 1:4
mostattributes(z) <- list(names=letters[1:3], dim=c(3,2),
    dimnames=list(c("r1","r2","r3"),c("c1","c2")), foo="bar")
stopifnot(is.null(dim(z)), is.null(names(z)), identical(attr(z, "foo"), "bar"))
w <- 1:4
mostattributes(w) <- list(names=letters[1:4], foo="bar")
stopifnot(identical(names(w), letters[1:4]))
"#,
            )
            .expect("mostattributes GNU oracle regression");
    }

    /// GNU/TRE rejects approximate repetition parameters when either counted
    /// endpoint exceeds one, while the unary/endless forms remain valid
    /// syntax. This is the PR#14398 lattice exercised by reg-tests-1b.
    #[test]
    fn tre_interval_validation_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
options(warn = -1)
err <- tryCatch(regexpr("a{2-}", ""), error = function(e) conditionMessage(e))
stopifnot(identical(err, "invalid regular expression 'a{2-}', reason 'Invalid contents of {}'"))
for (pattern in c("a{2}", "a{2,}", "a{2,4}", "a{,4}", "a{1-}", "a{0,1+}", "a{1,+}")) {
    outcome <- tryCatch({
        invisible(regexpr(pattern, "aaaa"))
        NULL
    }, error = function(e) conditionMessage(e))
    stopifnot(is.null(outcome))
}
for (pattern in c("a{2+}", "a{0,2+}", "a{1,2+}", "a{2,<1}")) {
    outcome <- tryCatch({
        invisible(regexpr(pattern, "aaaa"))
        NULL
    }, error = function(e) conditionMessage(e))
    stopifnot(identical(outcome, sprintf("invalid regular expression '%s', reason 'Invalid contents of {}'", pattern)))
}
"#,
            )
            .expect("TRE interval-validation GNU oracle regression");
    }

    /// GNU's mixed date/date-time inference is order-independent because one
    /// common format is selected for the whole character vector; the POSIXlt
    /// extraction lattice then carries the balanced bit through reversal.
    #[test]
    fn posixlt_reversal_balanced_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
x <- c("2001-02-03", "2001-02-03 04:05")
stopifnot(identical(as.POSIXlt(x), rev(as.POSIXlt(rev(x)))))
lt <- as.POSIXlt(c("2001-02-03", "2001-02-04"))
stopifnot(identical(attr(lt[2:1], "balanced"), TRUE),
    identical(attr(lt[c(1, NA)], "balanced"), NA),
    identical(attr(lt[[1]], "balanced"), TRUE))
"#,
            )
            .expect("POSIXlt reversal/balanced GNU oracle regression");
    }

    /// GNU strptime ignores trailing bytes after the final directive: a
    /// date-time string still supplies its date prefix to as.Date, and the
    /// same lattice applies when format is explicit.
    #[test]
    fn as_date_trailing_input_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
stopifnot(identical(as.Date("2008-04-22 09:45"), as.Date("2008-04-22")),
    identical(as.Date("2008-04-22x"), as.Date("2008-04-22")),
    identical(as.Date("2008-04-22abc", format = "%Y-%m-%d"), as.Date("2008-04-22")),
    identical(format(strptime("2008-04-22x", "%Y-%m-%d")), "2008-04-22"))
"#,
            )
            .expect("as.Date trailing-input GNU oracle regression");
    }

    /// GNU mood.test htest fields print exactly, and the raw-condition /
    /// concatenation lattice accepts bytes across every coercion target.
    #[test]
    fn mood_htest_and_raw_condition_concat_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
set.seed(123)
x <- rnorm(50, 10, 5)
y <- rnorm(50, 2, 5)
ans <- capture.output(print(mood.test(x, y)))
stopifnot(identical(ans, c("", "	Mood two-sample test of scale", "",
    "data:  x and y", "Z = -0.22753, p-value = 0.82",
    "alternative hypothesis: two.sided", "")))
r <- as.raw(1)
stopifnot(if (r) TRUE)
for (type in c("null", "logical", "integer", "double", "complex",
               "character", "list", "expression")) {
    invisible(c(r, r, get(sprintf("as.%s", type))(1)))
}
stopifnot(identical(c(r, as.character(1)), c("01", "1")))
stopifnot(identical(deparse(as.raw(1)), "as.raw(0x01)"))
c1 <- c("a.b", "a"); c2 <- c("c", "b.c")
fi <- interaction(c1, c2)
stopifnot(identical(levels(fi), c("a.b.c", "a.b.b.c", "a.c")),
          identical(as.integer(fi), rep.int(1L, 2)))
eg <- tryCatch(gl(2, 3, labels = c("A", "A")), error = identity)
ef <- tryCatch(factor(c("A", "A"), levels = c("A", "A")), error = identity)
stopifnot(identical(conditionMessage(eg), "factor level [2] is duplicated"),
          identical(conditionMessage(ef), "factor level [2] is duplicated"))
eq <- tryCatch(sprintf("%q %d", 1), error = identity)
stopifnot(identical(conditionMessage(eq),
    "invalid format '%q %d'; use format %f, %e, %g or %a for numeric objects"))
"#;
        session
            .eval_script(script)
            .expect("mood/raw GNU oracle regression");
    }

    /// GNU deparse.c's unary-operator precedence exactly: one-operand plus
    /// and minus use the sign level, logical NOT keeps its own level, and
    /// unary tilde keeps the tilde level. Equal-precedence unary chains do
    /// not gain parentheses, while lower-precedence operands retain them.
    #[test]
    fn unary_deparse_precedence_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(deparse(quote(-(x+y))), "-(x + y)"),
          identical(deparse(quote((-x)+y)), "(-x) + y"),
          identical(deparse(quote(~(-1+x))), "~(-1 + x)"),
          identical(deparse(quote(-x^2)), "-x^2"),
          identical(deparse(quote((-x)^2)), "(-x)^2"),
          identical(deparse(quote(~-1 + V1:V2)), "~-1 + V1:V2"),
          identical(deparse(quote(~x+y)), "~x + y"),
          identical(deparse(quote(--x)), "--x"),
          identical(deparse(quote(++x)), "++x"),
          identical(deparse(quote(!!x)), "!!x"),
          identical(deparse(quote(~~x)), "~~x"),
          identical(deparse(quote(-1:2)), "-1:2"),
          identical(deparse(quote((-1):2)), "(-1):2"),
          identical(deparse(quote(-(1:2))), "-(1:2)"))
"#;
        session
            .eval_script(script)
            .expect("unary deparse precedence GNU oracle regression");
    }

    /// GNU's formula environment lattice exactly: as.formula and reformulate
    /// install the caller-supplied environment, existing formula objects pass
    /// through unchanged, and the legacy character-form deprecations retain
    /// their classed warning surface.
    #[test]
    fn formula_environment_and_reformulate_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
e <- new.env(parent = globalenv())
f0 <- as.formula("~ x")
stopifnot(identical(environment(f0), globalenv()),
          identical(capture.output(print(f0)), "~x"))
f1 <- as.formula("~ x", env = e)
stopifnot(identical(environment(f1), e))
f2 <- as.formula(f1, env = globalenv())
stopifnot(identical(environment(f2), e))
r0 <- reformulate("x")
stopifnot(identical(environment(r0), globalenv()),
          identical(deparse(r0), "~x"),
          identical(capture.output(print(r0)), "~x"))
r1 <- reformulate(c("x", "z"), response = "y", intercept = FALSE, env = e)
stopifnot(identical(environment(r1), e),
          identical(deparse(r1), "y ~ x + z - 1"))
r2 <- reformulate(character(), env = e)
stopifnot(identical(environment(r2), e), identical(deparse(r2), "~1"))
w <- tryCatch(formula(c("~x", "~y")), warning = function(w) w)
stopifnot(inherits(w, "deprecatedWarning"),
          identical(conditionMessage(w),
    "Using formula(x) is deprecated when x is a character vector of length > 1.\n  Consider formula(paste(x, collapse = \" \")) instead."))
err <- tryCatch(formula("x"), error = function(e) e)
stopifnot(identical(conditionMessage(err), "invalid formula \"x\": not a call"))
"#;
        session
            .eval_script(script)
            .expect("formula environment/reformulate GNU oracle regression");
    }

    /// GNU do_seq_along's DispatchOrEval lattice exactly: classed objects
    /// use their visible length method, length.default is the fallback, and
    /// methodless classed objects fall back to the underlying xlength.
    #[test]
    fn seq_along_length_dispatch_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
x <- structure(list(a = 1, value = 1:7), class = "FOO")
length.FOO <- function(x) length(x$value)
stopifnot(identical(seq_len(length(x)), seq_along(x)),
          identical(seq_along(x), 1:7))
length.FOO <- function(x) 3.0
stopifnot(identical(seq_along(x), 1:3))
length.FOO <- function(x) 0L
stopifnot(identical(seq_along(x), integer()))
y <- structure(list(a = 1, value = 1:7), class = "BAR")
stopifnot(identical(seq_along(y), 1:2))
z <- structure(list(a = 1, value = 1:7), class = "BAZ")
length.default <- function(x) 4L
stopifnot(identical(seq_along(z), 1:4))
"#;
        session
            .eval_script(script)
            .expect("seq_along length-dispatch GNU oracle regression");
    }

    /// GNU methods()/S3 registry/S4 .MTable union exactly for the
    /// regression lattice in reg-tests-1b: a newly-created S4 generic's ANY
    /// and class methods precede the registered S3 methods, while the plain
    /// pre-S4 result remains identical to .S3methods().
    #[test]
    fn methods_s3_registry_and_s4_union_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
m1 <- methods(na.omit)
stopifnot(identical(m1, .S3methods("na.omit")))
setClass("bla")
setMethod("na.omit", "bla", function(object, ...) "na.omit(<bla>)")
m2 <- methods(na.omit)
stopifnot(identical(as.character(m2), c("na.omit,ANY-method", "na.omit,bla-method",
    "na.omit.data.frame", "na.omit.default", "na.omit.ts")))
info <- attr(m2, "info")
stopifnot(identical(as.logical(info$isS4), c(TRUE, TRUE, FALSE, FALSE, FALSE)),
          identical(as.character(info$from), c("stats", "R_GlobalEnv",
    "registered S3method for na.omit", "registered S3method for na.omit",
    "registered S3method for na.omit")))
"#;
        session
            .eval_script(script)
            .expect("methods S3/S4 union GNU oracle regression");
    }

    /// GNU logical operators accept complex operands through the nonzero
    /// real-or-imaginary coercion; NaN/NA components propagate as logical NA.
    #[test]
    fn complex_logic_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
stopifnot(TRUE & -3i, FALSE | 0+1i, TRUE && 1i, 0+0i || 1+0i,
          identical(!complex(re = 0, im = NA), NA))
"#,
            )
            .expect("complex logical GNU oracle regression");
    }

    /// GNU factor's zero-argument default exactly: x defaults to
    /// character(), producing the same empty integer-coded factor as NULL.
    #[test]
    fn factor_zero_argument_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(factor(), factor(NULL)),
          identical(factor(), structure(integer(), levels = character(), class = "factor")))
"#;
        session
            .eval_script(script)
            .expect("factor zero-argument GNU oracle regression");
    }

    /// GNU ncolon's integer-boundary lattice and aov's Error-term marker
    /// handling: fractional endpoints can still produce integer sequences at
    /// integer.max, while the true out-of-range endpoint widens to double;
    /// Error(sub/x) is structural terms syntax rather than an evaluable call.
    #[test]
    fn colon_integer_boundary_and_aov_error_marker_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
M <- .Machine$integer.max
s <- (M - 2):(M + .1)
stopifnot(is.integer(s), identical(as.integer(s - M), -2:0))
wide <- (M - 2):(M + 1)
stopifnot(is.double(wide), length(wide) == 4L)
set.seed(17)
DF <- data.frame(y = c(rnorm(10), rnorm(10, mean = 3), rnorm(10, mean = 6)),
                 x = factor(rep(c("A", "B", "C"), c(10, 10, 10))),
                 sub = factor(rep(1:10, 3)))
junk <- summary(aov(y ~ x + Error(sub/x), data = DF, subset = (x != "C")))
stopifnot(identical(class(junk), "summary.aovlist"),
          identical(names(junk), c("Error: sub", "Error: sub:x")),
          all(vapply(junk, inherits, logical(1), "summary.aov")),
          identical(junk[[1L]][[1L]]$Df, 9),
          identical(junk[[2L]][[1L]]$Df, c(1, 9)))
"#;
        session
            .eval_script(script)
            .expect("colon boundary/aov Error-marker GNU oracle regression");
    }

    /// GNU connection introspection and POSIXct median preservation exactly:
    /// an empty default connection table has seven columns, bad file encodings
    /// fail without registering a connection, and median dispatch retains the
    /// datetime class through sort/subset/mean.
    #[test]
    fn connections_and_posix_median_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
x <- structure(c(0, 0), class = c("POSIXct", "POSIXt"), tzone = "UTC")
m <- median(x)
stopifnot(inherits(m, "POSIXct"),
          identical(capture.output(print(m)), "[1] \"1970-01-01 UTC\""))
stopifnot(nrow(showConnections()) == 0L,
          identical(as.integer(dim(showConnections())), c(0L, 7L)))
tmp <- tempfile()
cat("x\n", file = tmp)
nopen <- nrow(showConnections())
con <- tryCatch(file(tmp, open = "r", encoding = "unknown"), error = identity)
stopifnot(inherits(con, "error"),
          identical(conditionMessage(con), "invalid connection"),
          nrow(showConnections()) == nopen)
unlink(tmp)
"#;
        session
            .eval_script(script)
            .expect("connections/POSIXct median GNU oracle regression");
    }

    #[test]
    fn close_all_connections_and_compiled_curve_regression() {
        let mut session = Session::new();
        let script = r#"
tmp <- tempfile()
zz <- file(tmp, open = "wt")
sink(zz)
sink(zz, type = "message")
cat("captured\n")
closeAllConnections()
stopifnot(nrow(showConnections()) == 0L,
          identical(sink.number(), 0L),
          identical(sink.number(type = "message"), 2L))
unlink(tmp)

res <- plot(cos, xlim = c(-5, 5), n = 11, axes = FALSE)
stopifnot(identical(length(res$x), 11L),
          all.equal(res$y, cos(res$x)))
compiled_curve <- compiler::cmpfun(function() curve(5 * exp(-x), 0.1, 10, n = 5, axes = FALSE))
res2 <- compiled_curve()
stopifnot(identical(length(res2$x), 5L),
          all.equal(res2$y, 5 * exp(-res2$x)))
"#;
        session
            .eval_script(script)
            .expect("closeAllConnections and compiled curve regression");
    }

    /// GNU Bessel surface exactly: all four base wrappers resolve through
    /// their .Internal kernels, and negative integer orders of I reflect to
    /// the positive-order values bit-identically.
    #[test]
    fn bessel_surface_and_negative_integer_order_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(capture.output(print(besselI(1:3, 2))),
    "[1] 0.1357477 0.6889484 2.2452124"))
stopifnot(identical(capture.output(print(besselK(1:3, 2))),
    "[1] 1.62483890 0.25375975 0.06151046"))
stopifnot(identical(capture.output(print(besselJ(1:3, 2))),
    "[1] 0.1149035 0.3528340 0.4860913"))
stopifnot(identical(capture.output(print(besselY(1:3, 2))),
    "[1] -1.6506826 -0.6174081 -0.1604004"))
stopifnot(identical(besselI(1:5, -2), besselI(1:5, 2)))
"#;
        session
            .eval_script(script)
            .expect("Bessel GNU oracle regression");
    }

    /// GNU matrix/print/cbind list-vector lattice exactly: matrix accepts
    /// list payloads, an omitted data argument is logical NA, and list
    /// matrices print through PrintGenericVector's compact character cells.
    #[test]
    fn list_matrix_cbind_and_print_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
e <- environment()
a <- matrix(list(e), ncol = 1, nrow = 2)
stopifnot(is.list(a), identical(dim(a), c(2L, 1L)), identical(a[[1]], e))
b <- matrix(ncol = 0, nrow = 2)
stopifnot(is.logical(b), identical(dim(b), c(2L, 0L)))
ans <- capture.output(print(cbind(a, b)))
stopifnot(identical(ans, c("     [,1]", "[1,] ?   ", "[2,] ?   ")))
mixed <- cbind(list(1, 2), 3:4)
stopifnot(is.list(mixed), identical(dim(mixed), c(2L, 2L)))
stopifnot(identical(mixed[[1]], 1), identical(mixed[[3]], 3L))
ans2 <- capture.output(print(mixed))
stopifnot(identical(ans2, c("     [,1] [,2]", "[1,] 1    3   ", "[2,] 2    4   ")))
"#;
        session
            .eval_script(script)
            .expect("list matrix/cbind GNU oracle regression");
    }

    /// GNU frametools.R's transform methods: the generic is a closure whose
    /// deparse reparses, while scalar additions replicate through the
    /// data.frame constructor exactly as transform(mtcars, t1=3) requires.
    #[test]
    fn transform_scalar_replication_and_deparse_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
z <- transform(data.frame(a=1:3), b=2, a=0)
stopifnot(identical(z$a, c(0, 0, 0)), identical(z$b, c(2, 2, 2)))
stopifnot(identical(deparse(transform), c("function (`_data`, ...) ", "UseMethod(\"transform\")")))
stopifnot(length(parse(text=deparse(transform))) == 1L)
"#;
        session
            .eval_script(script)
            .expect("transform GNU oracle regression");
    }

    /// GNU base format.R's prettyNum lattice: character input splits the
    /// input decimal mark, inserts big/small group marks, strips trailing
    /// zeroes without consuming signed-zero exponents, formats zeroes inside
    /// the original field width, preserves attributes, and routes complex
    /// real/imaginary pieces separately.
    #[test]
    fn prettynum_drop0_marks_zero_and_complex_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cn <- c("1.107", "2.3120", "3.14e+0", "4.2305400", "120.0",
        "5.31e-01", "6.3333e-20", "8.1e100", "9.9e+00", "10.1e-0")
pcn <- prettyNum(cn, drop0trailing=TRUE)
stopifnot(identical(pcn, c("1.107", "2.312", "3.14", "4.23054", "120",
    "5.31e-01", "6.3333e-20", "8.1e100", "9.9", "10.1")))
stopifnot(identical("-3", prettyNum("-3.0", drop0trailing=TRUE)))
stopifnot(identical(prettyNum(c("1234567.89", "-1234.5"), big.mark=","),
                    c("1,234,567.89", "    -1,234.5")))
stopifnot(identical(prettyNum("1234567.89", big.mark="xy", big.interval=2L), "1xy23xy45xy67.89"))
stopifnot(identical(prettyNum("1.23456789", small.mark="_", small.interval=2L), "1.23_45_67_89"))
stopifnot(identical(prettyNum("1,234", decimal.mark=".", input.d.mark=","), "1.234"))
stopifnot(identical(prettyNum(c(" 1.5", "123456.7"), big.mark=",", preserve.width="common"),
                    c("      1.5", "123,456.7")))
stopifnot(identical(prettyNum(c(" 1.5", "123456.7"), big.mark=",", preserve.width="individual"),
                    c(" 1.5", "123,456.7")))
warn <- NULL
zm <- withCallingHandlers(prettyNum(-1:2, zero.print="--"), warning=function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(identical(zm, c("-1", "-", "1", "2")))
stopifnot(identical(warn, "'zero.print' is truncated to fit into formatted zeros; consider 'replace=TRUE'"))
stopifnot(identical(prettyNum(-1:2, zero.print="--", replace.zero=TRUE), c("-1", "--", "1", "2")))
stopifnot(identical(prettyNum(c(0:1, NA), zero.print="."), c(".", "1", "NA")))
stopifnot(identical(prettyNum(c(1+2i, 1-3i), drop0trailing=TRUE), c("1+2i", "1-3i")))
stopifnot(identical(prettyNum(c(pi+0i, NA_complex_), drop0trailing=TRUE), c("3.141593+0i", "NA")))
stopifnot(identical(prettyNum(NA_complex_, drop0=TRUE), "NA"))
xat <- structure(c("1.2300", "12345.0"), names=c("a", "b"), foo="bar")
px <- prettyNum(xat, drop0trailing=TRUE, big.mark=",")
stopifnot(identical(px[[1]], "1.23"), identical(px[[2]], "12,345"))
stopifnot(identical(names(px), c("a", "b")), identical(attr(px, "foo"), "bar"))
err <- tryCatch(prettyNum("1.2", input.d.mark=""), error=function(e) e)
stopifnot(identical(conditionMessage(err), "'input.d.mark' has no characters"))
z <- c(1+2i, 1-3i)
stopifnot(identical(format(z, drop0trailing=TRUE), as.character(z)))
"#;
        session
            .eval_script(script)
            .expect("prettyNum GNU oracle regression");
    }

    #[test]
    fn tapply_uses_implicit_array_class_without_materializing_it() {
        let mut session = Session::new();
        let script = r#"
z <- tapply(character(0), factor(letters)[FALSE], length)
stopifnot(identical(class(z), "array"), is.null(attr(z, "class")), !is.object(z))
stopifnot(identical(names(attributes(z)), c("dim", "dimnames")))
stopifnot(identical(names(z), letters))
out <- capture.output(print(z))
stopifnot(identical(length(out), 2L), !any(out == 'attr(,"class")'))

y <- tapply(1:3, factor(c("a", "b", "a")), length)
stopifnot(identical(class(y), "array"), is.null(attr(y, "class")), !is.object(y))
stopifnot(identical(names(attributes(y)), c("dim", "dimnames")))
stopifnot(identical(names(y), c("a", "b")))

explicit <- structure(1:4, dim = c(2L, 2L), class = "array")
explicit.out <- capture.output(print(explicit))
stopifnot(any(explicit.out == 'attr(,"class")'), explicit.out[length(explicit.out)] == '[1] "array"')

X <- data.frame(a = 1:10)
g <- gl(2, 5)
b <- by(X, g, colMeans)
stopifnot(identical(class(b), "by"), identical(names(b), c("1", "2")))
stopifnot(!"names" %in% names(attributes(b)))
"#;
        session
            .eval_script(script)
            .expect("tapply implicit array regression");
    }

    /// GNU's transformed-model-frame lattice exactly: all.vars excludes
    /// function-position symbols, model.frame evaluates the terms object's
    /// variable expressions inside data, Math.data.frame applies group math
    /// columnwise, merge's empty-key/NULL arrangement is a zero-row-shaped
    /// cartesian lattice, and NULL double-bracket replacement materializes
    /// the minimal list.
    #[test]
    fn transformed_model_frame_zero_row_merge_and_null_subassign_regression() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(all.vars(y ~ log(x) + z), c("y", "x", "z")))
stopifnot(identical(all.vars(y ~ x + x, unique = FALSE), c("y", "x", "x")))
stopifnot(identical(all.vars(y ~ x + z + a, max.names = 2), c("y", "x")))
stopifnot(identical(all.vars(~ stats::median(x)), "x"))

d <- data.frame(x = 1:4, z = 5:8)
y <- 2:5
mf <- model.frame(y ~ log(x) + log(z), d)
stopifnot(identical(names(mf), c("y", "log(x)", "log(z)")))
stopifnot(identical(as.numeric(mf[["log(x)"]]), log(1:4)))
mf2 <- model.frame(y ~ log(x) + log(z), d, subset = x > 2)
stopifnot(identical(as.integer(row.names(mf2)), 3:4))
w <- 7:9
mfw <- model.frame(y ~ x, data.frame(x = 1:3, y = 4:6), weights = w, foo = w)
stopifnot(identical(names(mfw), c("y", "x", "(weights)", "(foo)")))

lod <- log(data.frame(x = 1:3, z = 4:6))
stopifnot(is.data.frame(lod), identical(as.numeric(lod$x), log(1:3)))
bad <- tryCatch(log(data.frame(x = 1:2, y = c("a", "b"))), error = function(e) conditionMessage(e))
stopifnot(identical(bad, "non-numeric-alike variable(s) in data frame: y"))

mz <- merge(NULL, women)
stopifnot(is.data.frame(mz), identical(names(mz), c("height", "weight")), identical(nrow(mz), 0L))
out <- capture.output(print(merge(women, NULL)))
stopifnot(identical(out, c("[1] height weight", "<0 rows> (or 0-length row.names)")))
cx <- merge(data.frame(a = 1:2), data.frame(b = 1:3), by = character(0))
stopifnot(identical(cx$a, c(1L, 2L, 1L, 2L, 1L, 2L)), identical(cx$b, c(1L, 1L, 2L, 2L, 3L, 3L)))

z <- NULL
z[[1]] <- c("a", "b")
stopifnot(is.list(z), identical(length(z), 1L), identical(z[[1]], c("a", "b")))
z2 <- NULL
z2[[2]] <- "x"
stopifnot(is.list(z2), identical(length(z2), 2L), is.null(z2[[1]]), identical(z2[[2]], "x"))
n <- matrix(1:8, 2)
dimnames(n)[[1]] <- c("a", "b")
stopifnot(identical(length(dimnames(n)), 2L), identical(dimnames(n)[[1]], c("a", "b")), is.null(dimnames(n)[[2]]))

set.seed(11)
yy <- 1:20 + rnorm(20)
od <- data.frame(x = 1:20, z = 1:20 + rnorm(20, 10))
nd <- data.frame(x = 1:20, z = 11:30)
fit <- loess(yy ~ log(x) + log(z), od)
p1 <- predict(fit, nd)
fit.log <- loess(yy ~ x + z, log(od))
p2 <- predict(fit.log, log(nd))
stopifnot(all.equal(p1, p2))
"#;
        session
            .eval_script(script)
            .expect("transformed model frame/zero-row merge regression");
    }

    /// GNU's S4 generic visibility and formatC hybrid lattice exactly:
    /// standardGeneric propagates the dispatched method's invisibility,
    /// format="fg" uses fixed notation with digits as minimum significant
    /// digits, and the alternate flag preserves trailing zeroes in both fg
    /// and g scientific branches.
    #[test]
    fn show_visibility_and_formatc_hybrid_lattice_regression() {
        let mut session = Session::new();
        let script = r##"
x <- structure(1:3, class = "myClass")
vis <- withVisible(show(x))
stopifnot(is.null(vis$value), identical(vis$visible, FALSE))
out <- capture.output(show(x))
stopifnot(!any(out == "NULL"), any(out == '[1] "myClass"'))

xx <- 0.599 * c(.1, .01, .001, 1e-4, 1e-5, 1e-6)
fx <- formatC(xx, digits = 2, format = "fg", flag = "#")
stopifnot(identical(fx, c("0.060", "0.0060", "0.00060", "0.000060", "0.0000060", "0.00000060")))
stopifnot(identical(formatC(xx, digits = 2, format = "fg"),
    c("0.06", "0.006", "0.0006", "0.00006", "0.000006", "0.0000006")))
stopifnot(identical(formatC(xx, digits = 2, format = "g", flag = "#")[4:6],
    c("6.0e-05", "6.0e-06", "6.0e-07")))
stopifnot(identical(formatC(c(0.599, 5.99, 59.9, 599, 5990), digits = 2, format = "fg", flag = "#"),
    c("0.60", "6.0", "60.", "599.", "5990.")))
stopifnot(identical(formatC(0, digits = 2, format = "fg", width = 6), "0"))
"##;
        session
            .eval_script(script)
            .expect("show visibility/formatC hybrid regression");
    }

    /// data.frame vector-name row inheritance, scalar chol2inv and
    /// connection-backed scan/seek positions follow GNU.
    #[test]
    fn dataframe_rows_chol2inv_and_scan_connection_regression() {
        let mut session = Session::new();
        let script = r#"
d <- data.frame(x = c(a = 1, b = 2))
stopifnot(identical(row.names(d), c("a", "b")), is.null(names(d$x)))
dnull <- data.frame(x = c(a = 1, b = 2), row.names = NULL)
stopifnot(identical(row.names(dnull), c("1", "2")))
automatic <- data.frame(x = 1:2)
stopifnot(identical(.row_names_info(automatic, 1L), -2L),
    identical(attr(automatic, "row.names"), 1:2),
    identical(attributes(automatic)$row.names, 1:2),
    is.null(dimnames(as.matrix(automatic))[[1L]]),
    identical(dimnames(data.matrix(automatic, rownames.force = TRUE))[[1L]], c("1", "2")))
explicit.auto <- data.frame(x = 1:2, row.names = c("1", "2"))
stopifnot(identical(.row_names_info(explicit.auto, 1L), 2L),
    identical(dimnames(as.matrix(explicit.auto))[[1L]], c("1", "2")))
stopifnot(identical(row.names(data.frame(x = c(a = 1, a = 2))), c("1", "2")))
stopifnot(identical(row.names(data.frame(x = structure(1:2, names = c("", "")))), c("1", "2")))
stopifnot(isTRUE(all.equal(chol2inv(2), matrix(0.25, 1), tolerance = 1e-12)))
cat(c("1\t2\t3", "4\t5\t6"), file = "scan-regression.tmp", sep = "\n")
fd <- file("scan-regression.tmp", open = "rt")
first <- scan(file = fd, what = double(), n = 2, quiet = TRUE)
pos <- seek(con = fd, where = 0, origin = "start")
second <- scan(file = fd, what = double(), n = 2, quiet = TRUE)
close(fd)
unlink("scan-regression.tmp")
stopifnot(identical(first, c(1, 2)), identical(second, c(1, 2)), identical(pos, 12))
"#;
        session
            .eval_script(script)
            .expect("data.frame/chol2inv/scan regression");
    }

    /// GNU expands formula dots syntactically in terms, stores the fitted
    /// row-named design for model.matrix.lm, and formats drop1 through
    /// printCoefmat/print.anova exactly.
    #[test]
    fn drop1_dot_terms_and_anova_printing_regression() {
        let mut session = Session::new();
        let script = r#"
dd <- stackloss
dd[1,3] <- NA
rr <- lm(stack.loss ~ ., data = dd, na.action = na.exclude)
stopifnot(identical(attr(rr$terms, "term.labels"), c("Air.Flow", "Water.Temp", "Acid.Conc.")))
stopifnot(identical(rownames(model.matrix(rr))[1:3], c("2", "3", "4")))
out <- capture.output(print(drop1(rr)))
expected <- c("Single term deletions", "", "Model:",
    "stack.loss ~ Air.Flow + Water.Temp + Acid.Conc.",
    "           Df Sum of Sq    RSS    AIC",
    "<none>                  163.85 50.064",
    "Air.Flow    1   228.733 392.58 65.540",
    "Water.Temp  1   121.979 285.83 59.193",
    "Acid.Conc.  1     5.999 169.85 48.784")
stopifnot(identical(out, expected))
m <- matrix(TRUE, 2, 2)
stopifnot(identical(dim(!m), c(2L, 2L)))
stopifnot(identical(round(228.733159, 2.5), 228.733))
stopifnot(identical(zapsmall(48.78352, 5), 48.784))
stopifnot(identical(getOption("OutDec"), "."), identical(getOption("show.signif.stars"), TRUE))
"#;
        session
            .eval_script(script)
            .expect("drop1 dot terms/anova regression");
    }

    /// GNU write.dcf folds list-style fields through strwrap/formatDL,
    /// doubles the leading whitespace before a continuation beginning with
    /// a period, omits NA fields, preserves empty fields, and separates
    /// records with exactly one blank line.
    #[test]
    fn write_dcf_folding_and_record_layout_regression() {
        let mut session = Session::new();
        let script = r#"
zz <- textConnection("foo", "w")
write.dcf(list(Description = 'what a fat goat .haha'), file = zz, indent = 1, width = 10)
close(zz)
stopifnot(identical(foo, c("Description:", " what a", " fat goat", "  .haha")))
x <- data.frame(A=c("one", "two"), B=c(NA, "x"), C=c("", "empty"), stringsAsFactors=FALSE)
zz <- textConnection("dcfout", "w")
write.dcf(x, file = zz, indent = 2, width = 20)
close(zz)
stopifnot(identical(dcfout, c("A: one", "C:", "", "A: two", "B: x", "C: empty")))
y <- data.frame(A=c("one", "two"), stringsAsFactors=FALSE)
y$D <- list(c("a", "b"), NA)
y$E <- list(character(0), c("z", "zz"))
zz <- textConnection("dcflist", "w")
write.dcf(y, file = zz, indent = 2, width = 12)
close(zz)
stopifnot(identical(dcflist, c("A: one", "D: a", "D: b", "", "A: two", "E: z", "E: zz")))
"#;
        session
            .eval_script(script)
            .expect("write.dcf folding/record regression");
    }

    /// GNU's numbered device table exactly as devices.c arranges it:
    /// devices occupy the lowest free slot above the null device,
    /// dev.off() returns the new current device as a driver-named
    /// integer — visibly, so a top-level call auto-prints — invalid
    /// numbers close nothing silently, and dev.set/dev.list/dev.next/
    /// dev.prev scan the open slots with GNU's wrap discipline.
    /// Evidence: oracle bac583951b probe_dev*.R under LC_ALL=C.
    #[test]
    fn numbered_device_table_close_select_scan_regression() {
        let mut session = Session::new();
        let dir = std::env::temp_dir();
        let path = |name: &str| dir.join(name).display().to_string();
        let script = format!(
            r#"
pdf("{a}")
pdf("{b}")
stopifnot(identical(as.integer(dev.cur()), 3L))
stopifnot(identical(names(dev.cur()), "pdf"))
x <- dev.off()
stopifnot(identical(as.integer(x), 2L), identical(names(x), "pdf"))
stopifnot(identical(as.integer(dev.cur()), 2L))
y <- dev.off()
stopifnot(identical(as.integer(y), 1L), identical(names(y), "null device"))
stopifnot(inherits(try(dev.off(), silent = TRUE), "try-error"))
err <- tryCatch(dev.off(), error = function(e) conditionMessage(e))
stopifnot(identical(err, "cannot shut down device 1 (the null device)"))

pdf("{a}")
pdf("{b}")
pdf("{c}")
z <- dev.off(99)
stopifnot(identical(as.integer(z), 4L))
stopifnot(identical(as.integer(dev.list()), c(2L, 3L, 4L)))
stopifnot(identical(names(dev.list()), c("pdf", "pdf", "pdf")))
dev.set(2L)
w <- dev.off()
stopifnot(identical(as.integer(w), 3L), identical(names(w), "pdf"))
stopifnot(identical(as.integer(dev.list()), c(3L, 4L)))
stopifnot(identical(as.integer(dev.next()), 4L))
stopifnot(identical(as.integer(dev.prev()), 4L))
stopifnot(identical(as.integer(dev.next(99L)), 3L))
dev.off()
dev.off()
stopifnot(is.null(dev.list()))
stopifnot(identical(as.integer(dev.cur()), 1L))
"#,
            a = path("rport-devtest-a.pdf"),
            b = path("rport-devtest-b.pdf"),
            c = path("rport-devtest-c.pdf"),
        );
        session
            .eval_script(&script)
            .expect("numbered device table regression");
        for name in [
            "rport-devtest-a.pdf",
            "rport-devtest-b.pdf",
            "rport-devtest-c.pdf",
        ] {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    /// duplicated's incomparables lattice excludes every matching value
    /// rather than treating the argument as a duplicate predicate.
    #[test]
    fn duplicated_incomparables_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
stopifnot(identical(duplicated(rep("a", 3), "a"), rep(FALSE, 3)))
stopifnot(identical(duplicated(c("a", "b", "a"), incomparables = "a"), rep(FALSE, 3)))
stopifnot(identical(duplicated(c(1, 2, 1), incomparables = 1), rep(FALSE, 3)))
stopifnot(identical(duplicated(c(1, 2, 1)), c(FALSE, FALSE, TRUE)))
"#,
            )
            .expect("duplicated incomparables regression");
    }

    /// GNU's default nls lattice: numericDeriv uses sqrt(machine-epsilon)
    /// forward differences, LINPACK QR supplies increments, step-halving
    /// follows C_nls_iter, and weights scale both residuals and gradient.
    #[test]
    fn nls_weighted_gauss_newton_trace_regression() {
        let mut session = Session::new();
        let (last, weighted_last) = if SEPARATE_BLAS {
            (
                "13186.62    (1.19e-06): par = (0.4114651 72.89227 182.2622)",
                "1318.666    (6.86e-07): par = (0.4110158 72.95626 182.2772)",
            )
        } else {
            (
                "13186.62    (1.18e-06): par = (0.4114651 72.89226 182.2622)",
                "1318.666    (7.27e-07): par = (0.4110158 72.95626 182.2772)",
            )
        };
        let script = format!(
            r#"
Data <- data.frame(x=c(1,1,1,1,1,2,2,3,3,3,3,3,3,4,4,4,5,5,5,5,6,6,6,6,6,6,
                   7,7,7,7,7,7,7,7,7,8,8,8, 8,8,8,8,8,8,8,9,9,9,9,9,11,12),
                   y=c(73,73,70,74,75,115,105,107,124,107,116,125,102,144,178,
                   149,177,124,157,128, 169,165,186,152,181,139,173,151,138,
                   181,152,188,173,196,180,171,188,174,198, 172, 176,162,188,
                   182,182,141,191,190,159,170,163,197),
                   weight=c(1, rep(0.1, 51)))
G.st <- c(k=0.005, g1=50, g2=550)
Ta <- min(Data$x)
Tb <- max(Data$x)
out <- capture.output(fit <- nls(y~((g1)*exp((log(g2/g1))*(1-exp(-k*(x-Ta)))
                /(1-exp(-k*(Tb-Ta))))), data=Data, start=G.st, trace=TRUE))
stopifnot(identical(out[1], "347023.0    (4.36e+00): par = (0.005 50 550)"))
stopifnot(identical(out[2], "78907.68    (2.04e+00): par = (-0.02991565 93.57375 171.0867)"))
stopifnot(identical(out[8], "{last}"))
stopifnot(identical(fit$convInfo$finIter, 7L))
wout <- capture.output(wfit <- nls(y ~ ((g1)*exp((log(g2/g1))*(1-exp(-k*(x-Ta)))/(1-exp(-k*(Tb-Ta))))),
    data = Data, start = G.st, trace = TRUE, weights = weight))
stopifnot(identical(wout[1], "35178.40    (4.10e+00): par = (0.005 50 550)"))
stopifnot(identical(wout[8], "{weighted_last}"))
stopifnot(identical(wfit$convInfo$finIter, 7L), !is.null(wfit$weights))
"#
        );
        session
            .eval_script(&script)
            .expect("nls weighted Gauss-Newton regression");
    }

    /// Data-frame bracket indexing follows GNU's exact-match, NA-row-name,
    /// and single-margin column-selection lattice; Date sequences generated
    /// with length.out retain their class; Shapiro's n=3 p-value clamps
    /// rounding residue exactly as swilk.
    #[test]
    fn dataframe_indexing_date_sequence_and_shapiro_boundaries_regression() {
        let mut session = Session::new();
        let script = r#"
dd <- data.frame(ii = 1:10, xx = pi * -3:6)
t1 <- try(dd[, "x"], silent = TRUE)
t2 <- try(dd[, "C"], silent = TRUE)
stopifnot(inherits(t1, "try-error"), inherits(t2, "try-error"))
stopifnot(identical(dd$x, dd[, "xx"]))

x <- data.frame(x = 1:3, y = 2:4, row.names = c("a", "b", "NA"))
y <- x[c(2:3, NA), ]
y.ok <- data.frame(x = c(2:3, NA), y = c(3:4, NA), row.names = c("b", "NA", "NA.1"))
stopifnot(identical(y, y.ok))

df3 <- data.frame(a = 0:10, b = 10:20, c = 20:30)
names(df3) <- c("A", "B", NA)
stopifnot(identical(df3[-2], df3[, -2]))
stopifnot(identical(df3[c(TRUE, FALSE, TRUE)], df3[, c(TRUE, FALSE, TRUE)]))
stopifnot(identical(names(df3[-2]), c("A", NA)))

today <- structure(20791, class = "Date")
ds <- seq(from = today, by = 1, length = 4)
stopifnot(inherits(ds, "Date"), identical(as.numeric(ds), c(20791, 20792, 20793, 20794)))
stopifnot(identical(shapiro.test(c(0, 0, 1))$p.value, 0))
"#;
        session
            .eval_script(script)
            .expect("data-frame indexing/date/shapiro regression");
    }

    /// GNU's factor NA-level lattice exactly: explicit NA is a level whose
    /// placeholder compares equal to itself in Ops.factor, while genuine
    /// missing codes still poison equality; derived levels resolve through
    /// GNU's Scollate — the UTF-8 locale families' alphabetic collation
    /// places string "NA" after lowercase letters exactly as the pinned
    /// oracle answers in LC_ALL=en_US.UTF-8.
    #[test]
    fn factor_na_level_equality_and_locale_level_order_regression() {
        let mut session = Session::new();
        // The collation lattice is locale-sensitive exactly as GNU's; pin
        // the en_US.UTF-8 oracle evidence explicitly instead of depending
        // on whichever locale the test process inherited.
        session.heap.io.locale_collate = "en_US.UTF-8".to_owned();
        let script = r#"
f1 <- factor(c(1, 2, NA), levels = 1:2)
f2 <- factor(c(1, 2, NA), exclude = NULL)
stopifnot(identical(as.integer(f2), c(1L, 2L, 3L)))
stopifnot(identical(levels(f2), c("1", "2", NA)))
stopifnot(identical(f2 == f2, c(TRUE, TRUE, TRUE)))
stopifnot(identical(f2 != f2, c(FALSE, FALSE, FALSE)))
stopifnot(identical(f1 == f1, c(TRUE, TRUE, NA)))
stopifnot(identical(f2 == "NA", c(FALSE, FALSE, FALSE)))
stopifnot(identical("2" == f2, c(FALSE, TRUE, FALSE)))

input <- c(letters[c(1:3, 3:1)], "NA", "d", "d", NA)
f <- factor(input, exclude = NULL)
stopifnot(identical(levels(f), c("a", "b", "c", "d", "NA", NA)))
stopifnot(identical(as.integer(f), c(1L, 2L, 3L, 3L, 2L, 1L, 5L, 4L, 4L, 6L)))
stopifnot(identical(sort(c("a", "NA", "b", "B", "z", "Z")),
    c("a", "b", "B", "NA", "z", "Z")))
stopifnot(identical("a" < "NA", TRUE), identical("A" < "a", FALSE))
stopifnot(identical(order(c("a", "NA", "b", "B")), c(1L, 3L, 4L, 2L)))
stopifnot(identical(xtfrm(c("b", "NA", "a")), c(2L, 3L, 1L)))
"#;
        session
            .eval_script(script)
            .expect("factor NA-level regression");
    }

    /// The pinned oracle in LC_ALL=C answers every collation question in
    /// unsigned byte order exactly: string "NA" precedes lowercase letters
    /// in factor level derivation, sort/order/xtfrm and the character
    /// relational operators, while ==/!= stay byte-exact regardless.
    /// Evidence: oracle bac583951b probe_exact.R under LC_ALL=C.
    #[test]
    fn c_locale_collation_is_unsigned_byte_order_regression() {
        let mut session = Session::new();
        let mut sibling = Session::new();
        session.heap.io.locale_collate = "en_US.UTF-8".to_owned();
        sibling.heap.io.locale_collate = session.heap.io.locale_collate.clone();
        let script = r#"
invisible(Sys.setlocale("LC_COLLATE","C"))
stopifnot(identical(Sys.getlocale("LC_COLLATE"),"C"))
input <- c(letters[c(1:3, 3:1)], "NA", "d", "d", NA)
f <- factor(input, exclude = NULL)
stopifnot(identical(levels(f), c("NA", "a", "b", "c", "d", NA)))
stopifnot(identical(as.integer(f), c(2L, 3L, 4L, 4L, 3L, 2L, 1L, 5L, 5L, 6L)))
stopifnot(identical(sort(c("a", "NA", "b", "B", "z", "Z")),
    c("B", "NA", "Z", "a", "b", "z")))
stopifnot(identical("a" < "NA", FALSE), identical("A" < "a", TRUE))
stopifnot(identical("a" > "b", FALSE), identical("b" < "a", FALSE))
stopifnot(identical(order(c("a", "NA", "b", "B")), c(4L, 2L, 1L, 3L)))
stopifnot(identical(xtfrm(c("b", "NA", "a")), c(3L, 1L, 2L)))
stopifnot(identical("a" == "a", TRUE), identical("NA" == "a", FALSE))
"#;
        session
            .eval_script(script)
            .expect("C-locale collation regression");
        assert_eq!(sibling.heap.io.locale_collate, "en_US.UTF-8");
        session
            .eval_script(r#"invisible(Sys.setlocale("LC_COLLATE",""))"#)
            .unwrap();
        assert_eq!(
            session.heap.io.locale_collate,
            r_core::locale::initial_collate_locale()
        );
    }

    #[test]
    fn math_group_preserves_gnu_attribute_chains() {
        let mut session = Session::new();
        let script = r#"
x <- ts(1:12, frequency = 12)
for (z in list(log10(x), sin(x), sign(x), round(x, 1), signif(x, 2))) {
    stopifnot(inherits(z, "ts"), identical(frequency(z), 12))
}
y <- structure(1:3, foo = "bar", names = c("a", "b", "c"))
for (z in list(abs(y), round(y), atan2(y, 2), beta(y, c(2, 3, 4)))) {
    stopifnot(identical(attr(z, "foo"), "bar"), identical(names(z), c("a", "b", "c")))
}
stopifnot(inherits(try(sign(1+1i), silent = TRUE), "try-error"))
stopifnot(inherits(try(sign("x"), silent = TRUE), "try-error"))
"#;
        session
            .eval_script(script)
            .expect("Math group attribute regression");
    }

    #[test]
    fn tanpi_half_integer_nan_lattice_matches_gnu() {
        let mut session = Session::new();
        let script = r#"
stopifnot(identical(tanpi(c(0, 1, -1, 0.25, -0.25)), c(0, 0, 0, 1, -1)))
stopifnot(identical(1 / tanpi(-0), Inf))
stopifnot(all(is.nan(tanpi(c(0.5, -0.5, 10.5, -10.5,
    123456789.5, -123456789.5, Inf, -Inf)))))
nanout <- tanpi(NaN)
naout <- tanpi(NA_real_)
stopifnot(is.nan(nanout), is.na(nanout), !is.nan(naout), is.na(naout))
stopifnot(is.nan(sqrt(NaN)), !is.nan(sqrt(NA_real_)))
"#;
        session
            .eval_script(script)
            .expect("tanpi half-integer NaN lattice regression");
    }

    #[test]
    fn stats_fft_filter_native_oracle_regression() {
        let mut session = Session::new();
        let script = r#"
cf <- get("C_fft", asNamespace("stats"))
i <- 0:15
z <- complex(real = (i %% 7) * .25 - .5, imaginary = (i %% 5) * .125 + .375)
y <- .Call(cf, z, FALSE)
stopifnot(identical(sprintf("%.17e", Re(y)[1:4]),
    c("2.75000000000000000e+00", "-1.48914558533432340e+00",
      "-4.49632034355964194e+00", "5.81399006909864791e-01")))
stopifnot(identical(sprintf("%.17e", Im(y)[1:4]),
    c("9.75000000000000000e+00", "-2.51907818394777050e-01",
      "2.28553390593273675e-01", "-2.49682901769941301e+00")))
yi <- .Call(cf, z, TRUE)
stopifnot(identical(sprintf("%.17e", Re(yi)[1:3]),
    c("2.75000000000000000e+00", "-1.48572814881859228e+00",
      "-4.45342712474618985e+00")))
xn <- 1:8
names(xn) <- letters[1:8]
stopifnot(identical(names(.Call(cf, xn, FALSE)), letters[1:8]))
cm <- get("C_mvfft", asNamespace("stats"))
mv <- .Call(cm, matrix(1:12 + 0i, 3), FALSE)
stopifnot(identical(sprintf("%.17e", Im(mv)[1:3]),
    c("0.00000000000000000e+00", "8.66025403784438597e-01",
      "-8.66025403784438597e-01")))
cn <- get("C_nextn", asNamespace("stats"))
stopifnot(identical(.Call(cn, c(11L, 12L, 1L), c(2L, 3L, 5L)), c(12L, 12L, 1L)))
cc <- get("C_cfilter", asNamespace("stats"))
cfout <- .Call(cc, as.numeric(1:6), c(.5, .25), 2L, FALSE)
stopifnot(identical(sprintf("%.17e", cfout[1:5]),
    c("1.25000000000000000e+00", "2.00000000000000000e+00",
      "2.75000000000000000e+00", "3.50000000000000000e+00",
      "4.25000000000000000e+00")))
stopifnot(is.na(cfout[6]))
rr <- get("C_rfilter", asNamespace("stats"))
out <- c(.2, .1, double(5))
rfout <- .Call(rr, as.numeric(1:5), c(.5), out)
stopifnot(identical(rfout, out))
stopifnot(identical(sprintf("%.17e", out[1:4]),
    c("2.00000000000000011e-01", "1.10000000000000009e+00",
      "2.54999999999999982e+00", "4.27500000000000036e+00")))
## The consuming public lattice rides the same registrations exactly.
stopifnot(identical(sprintf("%.17e", convolve(1:4, c(1, 2), type = "open")),
    c("2.00000000000000044e+00", "4.99999999999999822e+00",
      "8.00000000000000000e+00", "1.10000000000000000e+01",
      "4.00000000000000178e+00")))
x <- ts(1:8, start = 2000, frequency = 4)
fc <- filter(x, c(.5, .25))
stopifnot(identical(class(fc), "ts"), identical(as.numeric(tsp(fc)), c(2000, 2001.75, 4)))
stopifnot(identical(sprintf("%.17e", as.numeric(fc)[1:5]),
    c("1.25000000000000000e+00", "2.00000000000000000e+00",
      "2.75000000000000000e+00", "3.50000000000000000e+00",
      "4.25000000000000000e+00")))
fr <- filter(x, c(.5), method = "recursive")
stopifnot(identical(sprintf("%.17e", as.numeric(fr)[1:4]),
    c("1.00000000000000000e+00", "2.50000000000000000e+00",
      "4.25000000000000000e+00", "6.12500000000000000e+00")))
xm <- ts(matrix(1:12, 4), start = 2000, frequency = 4)
fm <- filter(xm, c(.5), method = "recursive")
stopifnot(identical(class(fm), c("mts", "ts")), identical(dim(fm), c(4L, 3L)))
"#;
        session
            .eval_script(script)
            .expect("stats fft filter native oracle regression");
    }

    #[test]
    fn closure_environment_printing_matches_gnu_lattice() {
        let mut session = Session::new();
        let script = r#"
out <- capture.output(print(local(function(x) x)))
stopifnot(identical(out[1:2], c('function (x) ', 'x')))
stopifnot(grepl('^<environment: 0x[0-9a-f]+>$', out[3]))
global.fun <- function(x) x
out <- capture.output(print(global.fun))
stopifnot(!any(grepl('^<environment:', out)))
ns.fun <- function(x) x
environment(ns.fun) <- asNamespace('stats')
out <- capture.output(print(ns.fun))
stopifnot(identical(out[length(out)], '<environment: namespace:stats>'))
pkg.fun <- function(x) x
environment(pkg.fun) <- as.environment('package:stats')
out <- capture.output(print(pkg.fun))
stopifnot(identical(out[length(out)], '<environment: package:stats>'))
base.fun <- function(x) x
environment(base.fun) <- baseenv()
out <- capture.output(print(base.fun))
stopifnot(identical(out[length(out)], '<environment: base>'))
txt <- 'sfun <- function(x)\n{\n    # inside comment\n    x +\n        1\n}\n'
local({
    eval(parse(text = txt, keep.source = TRUE), envir = environment())
    out <- capture.output(print.default(sfun))
    stopifnot(identical(out[1], 'function(x)'))
    stopifnot(any(out == '    # inside comment'))
    stopifnot(grepl('^<environment: 0x[0-9a-f]+>$', out[length(out)]))
})
"#;
        session
            .eval_script(script)
            .expect("closure environment printing regression");
    }

    #[test]
    fn print_ts_dispatch_and_calendar_layout_match_gnu() {
        let mut session = Session::new();
        let script = r#"
stopifnot(!is.primitive(print))
q <- capture.output(print(ts(1:10, start = c(1959, 2), frequency = 4)))
stopifnot(identical(q, c(
'     Qtr1 Qtr2 Qtr3 Qtr4',
'1959         1    2    3',
'1960    4    5    6    7',
'1961    8    9   10     '
)))
short <- capture.output(print(ts(1:3, start = c(1959, 2), frequency = 4)))
stopifnot(identical(short, c(
'     Qtr2 Qtr3 Qtr4',
'1959    1    2    3'
)))
monthly <- capture.output(print(ts(1:8, start = c(1959, 3), frequency = 12)))
stopifnot(identical(monthly, c(
'     Mar Apr May Jun Jul Aug Sep Oct',
'1959   1   2   3   4   5   6   7   8'
)))
plain <- capture.output(print(ts(1:10, start = c(1959, 2), frequency = 4), calendar = FALSE))
stopifnot(identical(plain, c(
'Time Series:',
'Start = c(1959, 2) ',
'End = c(1961, 3) ',
'Frequency = 4 ',
' [1]  1  2  3  4  5  6  7  8  9 10'
)))
annual <- capture.output(print(ts(1:5, start = 2001, frequency = 1)))
stopifnot(identical(annual, c(
'Time Series:',
'Start = 2001 ',
'End = 2005 ',
'Frequency = 1 ',
'[1] 1 2 3 4 5'
)))
m <- ts(matrix(1:12, ncol = 2), start = c(1959, 2), frequency = 4)
stopifnot(identical(class(m), c('mts', 'ts', 'matrix', 'array')))
stopifnot(identical(colnames(m), c('Series 1', 'Series 2')))
mm <- capture.output(print(m))
stopifnot(identical(mm, c(
'        Series 1 Series 2',
'1959 Q2        1        7',
'1959 Q3        2        8',
'1959 Q4        3        9',
'1960 Q1        4       10',
'1960 Q2        5       11',
'1960 Q3        6       12'
)))
print.foo <- function(x, ...) cat('foo method\n')
stopifnot(identical(capture.output(print(structure(1, class = 'foo'))), 'foo method'))
stopifnot(identical(capture.output(ts(1:3, start = c(1959, 2), frequency = 4)), short))
print.ts <- 42
stopifnot(identical(capture.output(print(ts(1:3, start = c(1959, 2), frequency = 4))), short))
rm(print.ts)
print <- function(x, ...) cat('hijack\n')
stopifnot(inherits(try(.Primitive('print'), silent = TRUE), 'try-error'))
stopifnot(identical(capture.output(ts(1:3, start = c(1959, 2), frequency = 4)), short))
"#;
        session
            .eval_script(script)
            .expect("print.ts dispatch regression");

        let autoprint = session
            .eval_script("ts(1:3, start = c(1959, 2), frequency = 4)\n")
            .expect("ts autoprint");
        assert_eq!(
            autoprint, "     Qtr2 Qtr3 Qtr4\n1959    1    2    3\n",
            "autoprint did not dispatch through print.ts: {autoprint:?}"
        );
    }

    #[test]
    fn condition_objects_print_through_gnus_rlevel_condition_method() {
        let mut session = Session::new();
        let output = session
            .eval_script(
                r#"print(simpleError("boom"))
print(simpleError("boom", quote(foo(x))))
print(simpleWarning("warn", quote(foo(x))))
print(simpleMessage("msg"))
print(errorCondition("oops", class="myerr", extra=42, call=quote(foo(x))))
print(structure(list(message="nested", call=quote(g(1))), class=c("aaa","simpleError","error","condition")))
x <- simpleError("boom", quote(foo(x))); attr(x, "extraattr") <- 1:3; print(x)
print(structure(list(message=c("a","b"), call=NULL), class=c("simpleError","error","condition")))
print(structure(list(message="m", call="foo(x)"), class=c("simpleError","error","condition")))
r <- try(stop("x"), silent=TRUE); print(r)
conditionMessage.myerr <- function(c) paste0("OVERRIDE:", c$message)
print(structure(list(message="oops", call=NULL), class=c("myerr","error","condition")))
conditionCall.myerr2 <- function(c) quote(customcall(1))
print(structure(list(message="oops", call=NULL), class=c("myerr2","error","condition")))
cat(as.character(simpleError("boom", quote(foo(x)))))
cat("exists:", exists("print.condition"), exists("print.warning"), exists("print.message"), "\n")
tab <- get(".__S3MethodsTable__.", asNamespace("base"), inherits=FALSE)
cat("primitive:", is.primitive(conditionMessage), is.primitive(conditionCall), "\n")
cat("table:", exists("print.condition", tab, inherits=FALSE), exists("print.warning", tab, inherits=FALSE), "\n")
"#,
            )
            .expect("condition print lattice");
        let expected = concat!(
            "<simpleError: boom>\n",
            "<simpleError in foo(x): boom>\n",
            "<simpleWarning in foo(x): warn>\n",
            "<simpleMessage: msg>\n",
            "<myerr in foo(x): oops>\n",
            "<aaa in g(1): nested>\n",
            "<simpleError in foo(x): boom>\n",
            "<simpleError: ab>\n",
            "<simpleError in \"foo(x)\": m>\n",
            "[1] \"Error in try(stop(\\\"x\\\"), silent = TRUE) : x\\n\"\n",
            "attr(,\"class\")\n",
            "[1] \"try-error\"\n",
            "attr(,\"condition\")\n",
            "<simpleError in doTryCatch(return(expr), name, parentenv, handler): x>\n",
            "<myerr: OVERRIDE:oops>\n",
            "<myerr2 in customcall(1): oops>\n",
            "Error in foo(x): boom\n",
            "exists: TRUE FALSE FALSE \n",
            "primitive: FALSE FALSE \n",
            "table: TRUE FALSE \n",
        );
        assert_eq!(output, expected);
    }

    #[test]
    fn canonical_environments_do_not_print_synthetic_name_attributes() {
        let mut session = Session::new();
        let output = session
            .eval_script(
                r#"print(.GlobalEnv)
print(attributes(.GlobalEnv))
print(environmentName(.GlobalEnv))
print(asNamespace("stats"))
print(attributes(asNamespace("stats")))
print(environmentName(asNamespace("stats")))
attr(.GlobalEnv, "name") <- "userglobal"
print(.GlobalEnv)
print(environmentName(.GlobalEnv))
"#,
            )
            .expect("environment name lattice");
        let expected = concat!(
            "<environment: R_GlobalEnv>\n",
            "NULL\n",
            "[1] \"R_GlobalEnv\"\n",
            "<environment: namespace:stats>\n",
            "NULL\n",
            "[1] \"stats\"\n",
            "<environment: R_GlobalEnv>\n",
            "attr(,\"name\")\n",
            "[1] \"userglobal\"\n",
            "[1] \"R_GlobalEnv\"\n",
        );
        assert_eq!(output, expected);
    }

    #[test]
    fn eval_full_preserves_stdout_before_an_uncaught_error() {
        let mut session = Session::new();
        let full = session.eval_full("cat(\"before\\n\")\nprint(2)\nstop(\"boom\")\n");
        assert_eq!(full.stdout, "before\n[1] 2\n");
        assert_eq!(full.stderr, "Error: boom\n");
        assert_eq!(full.output, "before\n[1] 2\nError: boom\n");
        assert!(full.error.is_some());
    }

    /// GNU options.c validates catch.script.errors through check_TRUE_FALSE,
    /// and main.c's non-interactive top-level gate continues the script when
    /// the option is TRUE instead of halting at the first uncaught error.
    #[test]
    fn catch_script_errors_validates_and_continues_top_level_script() {
        let mut session = Session::new();
        let full = session.eval_full("options(catch.script.errors = NA)\n");
        assert!(full.error.is_some());
        assert!(
            full.stderr
                .contains("invalid value for 'catch.script.errors'"),
            "{}",
            full.stderr
        );

        let mut session = Session::new();
        let full = session.eval_full(
            "options(catch.script.errors = TRUE)\nstop(\"caught at top level\")\nprint(2)\n",
        );
        assert_eq!(full.stdout, "[1] 2\n");
        assert_eq!(full.stderr, "Error: caught at top level\n");
        assert_eq!(full.output, "Error: caught at top level\n[1] 2\n");
        assert!(full.error.is_none());
    }

    /// GNU's warning default-action lattice exactly: warn=0 defers with
    /// PrintWarnings' trailing blank on unattributed messages, warn=1 prints
    /// immediately through the `Warning in <call> :` form, immediate. can
    /// promote warn<=0 but never warn<0, and warn>=2 converts at emission
    /// time with the warning's settled call.
    #[test]
    fn warning_emission_lattice_matches_gnu() {
        let mut session = Session::new();
        let full = session.eval_full(
            "options(warn=1)\nwarning(\"top\")\nf <- function(x) { warning(\"inside\"); x }\ninvisible(f(1))\ng <- function() { warning(\"nocall\", call.=FALSE); 1 }\ninvisible(g())\noptions(warn=0)\nwarning(\"promoted\", immediate.=TRUE)\n",
        );
        assert_eq!(
            full.stderr,
            "Warning: top\nWarning in f(1) : inside\nWarning: nocall\nWarning: promoted\n"
        );
        assert!(full.error.is_none());

        let mut session = Session::new();
        let full = session.eval_full("warning(\"top\")\n");
        assert_eq!(full.stderr, "Warning message:\ntop \n");
        assert!(full.error.is_none());

        let mut session = Session::new();
        session
            .eval_script(
                r#"
options(warn=-1)
warning("hidden", immediate.=TRUE)
options(warn=2)
direct <- try(warning("boom"))
stopifnot(direct == 'Error in try(warning("boom")) : (converted from warning) boom
')
r <- try(rnorm(2, numeric()))
stopifnot(r == 'Error in rnorm(2, numeric()) : (converted from warning) NAs produced
')
seen <- NULL
withCallingHandlers(warning("w"), warning=function(c) {
    seen <<- conditionCall(c)
    invokeRestart("muffleWarning")
})
stopifnot(identical(as.character(seen[[1]]), "withCallingHandlers"))
f <- function() warning("inner")
withCallingHandlers(f(), warning=function(c) {
    seen <<- conditionCall(c)
    invokeRestart("muffleWarning")
})
stopifnot(identical(as.character(seen[[1]]), "f"))
options(warn=0)
"#,
            )
            .expect("warning emission regression");
    }

    /// GNU's structure special-name deprecation exactly as structure.R and
    /// PrintWarnings arrange: sQuote follows useFancyQuotes, and the deferred
    /// warning is attributed to the structure invocation through the same
    /// first-line deparse and LONGWARN line break as the oracle.
    #[test]
    fn structure_special_name_deprecation_warning_matches_gnu() {
        let mut session = Session::new();
        let full = session.eval_full(
            "invisible(structure(1:4, .Dim = c(2, 2), .Dimnames = list(c(\"r1\", \"r2\"), c(\"c1\", \"c2\"))))\n",
        );
        assert_eq!(
            full.stderr,
            "Warning message:\nIn structure(1:4, .Dim = c(2, 2), .Dimnames = list(c(\"r1\", \"r2\"),  :\n  Replacing special names ‘.Dim’, ‘.Dimnames’ is deprecated; use ‘dim’, ‘dimnames’ instead.\n"
        );
        assert!(full.error.is_none());

        let mut session = Session::new();
        let full = session.eval_full(
            "options(useFancyQuotes=FALSE)\ninvisible(structure(1, .Dim=1))\noptions(useFancyQuotes='TeX')\ninvisible(structure(1, .Dim=1))\n",
        );
        assert_eq!(
            full.stderr,
            "Warning message:\nIn structure(1, .Dim = 1) :\n  Replacing special names '.Dim' is deprecated; use 'dim' instead.\nWarning message:\nIn structure(1, .Dim = 1) :\n  Replacing special names `.Dim' is deprecated; use `dim' instead.\n"
        );
        assert!(full.error.is_none());
    }

    /// GNU's globalCallingHandlers duplicate discipline: registering an
    /// equivalent handler moves it to the top and emits exactly one
    /// simpleMessage naming the duplicated class, while the surviving stack
    /// contains only the new handler closure.
    #[test]
    fn global_calling_handlers_report_duplicate_replacement_like_gnu() {
        let mut session = Session::new();
        let full = session.eval_full(
            r#"
hnd1 <- structure(function(...) { NULL })
hnd2 <- structure(function(...) { NULL })
globalCallingHandlers(NULL)
globalCallingHandlers(error = hnd1)
globalCallingHandlers(error = hnd2)
stopifnot(identical(globalCallingHandlers(), list(error = hnd2)))
globalCallingHandlers(NULL)
"#,
        );
        assert_eq!(
            full.stderr,
            "pushing duplicate `error` handler on top of the stack\n"
        );
        assert!(full.error.is_none());
    }

    #[test]
    fn rounding_uses_gnu_endpoints_and_binary64_scales() {
        Session::new()
            .eval_script(
                r#"
stopifnot(identical(round(0.45, 1), 0.4),
          identical(round(0.005+0i, 2), 0+0i),
          identical(signif(0x1.36713ae2248c6p+1023, 2), 0x1.394a579b68fe5p+1023),
          identical(signif(0x1.79468b83210b9p-1013+0i, 10), 0x1.79468b83210b8p-1013+0i))
"#,
            )
            .expect("GNU fround and fprec bit patterns");
    }

    /// GNU's complex inverse-trigonometric and z_prec lattice: circular
    /// inverse round trips stay on their principal branches, inverse
    /// hyperbolics use complex.c's rotated forms, and signif's subnormal
    /// path pre-scales before fround rather than leaving the input unrounded.
    #[test]
    fn complex_inverse_trig_and_subnormal_signif_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
Meps <- .Machine$double.eps
# z_prec and fround use binary64 R_pow_di even when R_strtod5 uses
# extended precision and parses the decimal 1.6789e-305 three ulps higher.
stopifnot(identical(signif(1.678932e-305+0i, 5), 0x1.7944b441fc27bp-1013+0i))
stopifnot(abs(Im(cos(acos(1i))) - 1) < 2*Meps)
stopifnot(abs(Im(sin(asin(1i))) - 1) < 2*Meps)
stopifnot(abs(Im(asin(sin(1i))) - 1) < 2*Meps)
stopifnot(abs(abs(Im(acos(cos(1i)))) - 1) < 4*Meps)
z <- c(2+0i, 2-0.0001i, -2+0i, -2+0.0001i)
stopifnot(all(abs(Im(asin(z)) - c(-1.316958, -1.316951, 1.316958, 1.316951)) < 1e-5))
"#,
            )
            .expect("complex inverse/signif regression");
    }

    /// GNU arithmetic edge regressions: R_pow's explicit negative-infinity
    /// table produces NaN for fractional exponents, math2 warns once when a
    /// psigamma kernel creates NaNs, and seq.int interpolation pins exact
    /// endpoints before interior multiplication rounding.
    #[test]
    fn arithmetic_power_psigamma_and_seq_endpoint_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r#"
rn <- -rev(c(1:2, Inf))
stopifnot(all(is.nan(rn ^ .5)))
s <- seq.int(-1, 0.4, length.out = 8)
stopifnot(identical(s[1], -1), identical(s[8], 0.4))
t <- seq.int(-0.4, 1, length.out = 8)
stopifnot(identical(t[1], -0.4), identical(t[8], 1))
"#,
            )
            .expect("power/seq endpoint regression");

        let mut session = Session::new();
        let full = session.eval_full("invisible(psigamma(c(-3, 1), 0))\n");
        assert_eq!(
            full.stderr,
            "Warning message:\nIn psigamma(c(-3, 1), 0) : NaNs produced\n"
        );
        assert!(full.error.is_none());
    }

    #[test]
    fn deferred_diagnostics_share_the_console_byte_limit() {
        let mut session = Session::new();
        session.heap.io.output_byte_cap = Some(32);
        let full = session.eval_full("cat('before'); warning(strrep('x', 128)); warning('second')");
        assert_eq!(full.stderr.len(), 32 - "before".len());
        assert!(full.output.contains("truncated by runtime limit"));
        let full = session.eval_full("stop(strrep('x', 128))");
        assert!(full.error.is_some());
        assert_eq!(full.stderr.len(), 32);
        assert_eq!(session.eval_full("1+1").stdout, "[1] 2\n");
    }

    #[test]
    fn stderr_connection_writes_join_the_chronological_transcript() {
        let mut session = Session::new();
        let full = session.eval_full(
            "cat(\"out1\\n\")\ncat(\"err1\\n\", file=stderr())\ncat(\"out2\\n\")\ntry(stop(\"boom\"))\ncat(\"out3\\n\")\n",
        );
        assert_eq!(full.stdout, "out1\nout2\nout3\n");
        assert_eq!(
            full.output,
            "out1\nerr1\nout2\nError in try(stop(\"boom\")) : boom\nout3\n"
        );
        assert!(full.error.is_none());
    }

    #[test]
    fn eval_full_exposes_user_emissions_without_warning_diagnostics() {
        let mut session = Session::new();
        let full = session.eval_full(
            "cat(\"a\\n\")\nmessage(\"m\")\ncat(\"b\\n\")\nwarning(\"careful\")\ncat(\"after\\n\")\n",
        );
        assert_eq!(full.stdout, "a\nb\nafter\n");
        assert_eq!(full.emission_output, "a\nm\nb\nafter\n");
        assert!(full.stderr.starts_with("m\n"), "{}", full.stderr);
        assert!(full.stderr.contains("careful"), "{}", full.stderr);
        assert!(full.output.contains("m\n"), "{}", full.output);
        assert!(full.output.contains("careful"), "{}", full.output);
        assert!(!full.emission_output.contains("careful"));
        assert!(full.error.is_none());
    }

    /// GNU's installed datasets package carries morley.tab as a real
    /// resource below system.file's package root. The baked installation
    /// exposes the same bytes through the session filesystem: the probe
    /// path exists, readLines sees all 102 installed lines verbatim, and
    /// missing resources/package names still answer the empty string.
    #[test]
    fn baked_system_file_morley_resource_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
mor <- system.file('data/morley.tab', package='datasets')
stopifnot(nchar(mor) > 0, file.exists(mor))
ll <- readLines(mor)
stopifnot(length(ll) == 102L)
stopifnot(identical(ll[1], '    Expt  Run  Speed'))
stopifnot(identical(ll[2], '001    1    1    850'))
stopifnot(identical(ll[101], '100    5   20    870'))
stopifnot(identical(ll[102], ''))
stopifnot(system.file('no-such-resource', package='datasets') == '')
stopifnot(system.file('data/morley.tab', package='no_such_package') == '')
"##,
            )
            .expect("baked system.file morley resource regression");
    }

    /// GNU read.table's missing-header inference: one fewer field on the
    /// first line means that line names the data columns and the first data
    /// field is the row-name column. Leading whitespace is separator, never
    /// an empty field. morley.tab thereby round-trips into the identical
    /// dataset object, including integer columns and character row names.
    #[test]
    fn read_table_infers_row_name_header_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
mor <- system.file('data/morley.tab', package='datasets')
x <- read.table(mor)
stopifnot(identical(x, morley))
stopifnot(identical(dim(x), c(100L, 3L)))
stopifnot(identical(names(x), c('Expt', 'Run', 'Speed')))
stopifnot(identical(row.names(x)[1:3], c('001', '002', '003')))
txt <- '  a b\n1 2\n'
y <- read.table(text = txt, header = TRUE)
stopifnot(identical(names(y), c('a', 'b')), identical(dim(y), c(1L, 2L)))
tf <- tempfile()
writeLines(c('\"B1', 'B2\"', 'B3'), tf)
z <- read.table(tf, header = TRUE)
stopifnot(identical(z, data.frame(B1.B2 = 'B3')))
"##,
            )
            .expect("read.table row-name header oracle regression");
    }

    /// GNU compressed connections encode complete gzip/bzip2/xz members
    /// on close. The oracle byte streams are exact for the small probe —
    /// including gzip's mtime-zero Unix header and xz's CRC32 check — and
    /// morley.tab's compressed sizes are GNU's 582/482/476 bytes while
    /// transparent read.table inflation round-trips the identical frame.
    /// A write through a closed connection is transiently open exactly as
    /// GNU's connection lattice arranges.
    #[test]
    fn compressed_file_connections_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
tf <- tempfile()
writeLines(c('a','bb'), con <- gzfile(tf))
stopifnot(!isOpen(con))
close(con)
bytes <- readBin(tf, 'raw', 100)
stopifnot(identical(bytes, as.raw(c(
    0x1f,0x8b,0x08,0x00,0x00,0x00,0x00,0x00,0x00,0x03,
    0x4b,0xe4,0x4a,0x4a,0xe2,0x02,0x00,0xf1,0xb6,0x80,
    0xf1,0x05,0x00,0x00,0x00))))
stopifnot(identical(readLines(tf), c('a', 'bb')))
writeLines(c('a','bb'), con <- bzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 41, identical(readLines(tf), c('a', 'bb')))
writeLines(c('a','bb'), con <- xzfile(tf, compression=-9)); close(con)
stopifnot(file.info(tf)$size == 60, identical(readLines(tf), c('a', 'bb')))
bytes <- readBin(tf, 'raw', 100)
stopifnot(identical(bytes[1:12], as.raw(c(0xfd,0x37,0x7a,0x58,0x5a,0x00,0x00,0x01,0x69,0x22,0xde,0x36))))
mor <- system.file('data/morley.tab', package='datasets')
ll <- readLines(mor)
writeLines(ll, con <- gzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 582, identical(read.table(tf), morley))
writeLines(ll, con <- bzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 482, identical(read.table(tf), morley))
writeLines(ll, con <- xzfile(tf, compression=-9)); close(con)
stopifnot(file.info(tf)$size == 476, identical(read.table(tf), morley))
for (ctor in c(gzfile, bzfile, xzfile)) {
    con <- ctor(tf, "w"); writeLines(as.character(1:50), con); close(con)
    con <- ctor(tf, "a"); writeLines(as.character(51:70), con); close(con)
    stopifnot(length(readLines(tf)) == 70)
}
unlink(tf)
"##,
            )
            .expect("compressed file connection GNU oracle regression");
    }

    /// GNU memCompress/memDecompress codec lattice. The compressed bytes
    /// are exact oracle streams: gzip is zlib's RFC1950 level-6 stream,
    /// bzip2 level 9, xz liblzma preset 9|EXTREME with CRC32. Character
    /// input collapses with newlines, explicit and unknown-type decoding
    /// round-trip, and asChar materializes the character payload.
    #[test]
    fn mem_compress_memdecompress_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
char <- paste(replicate(200, '1234567890'), collapse='')
raw.driver <- charToRaw(char)
gz <- memCompress(raw.driver, 'gzip')
stopifnot(identical(gz, as.raw(c(
    0x78,0x9c,0x33,0x34,0x32,0x36,0x31,0x35,0x33,0xb7,0xb0,0x34,
    0x30,0x1c,0x65,0x8d,0xb2,0x46,0x59,0xa3,0xac,0x51,0xd6,0x28,
    0x6b,0x94,0x35,0x44,0x59,0x00,0x41,0xc5,0x9a,0x38))))
bz <- memCompress(raw.driver, 'bzip2')
stopifnot(identical(bz, as.raw(c(
    0x42,0x5a,0x68,0x39,0x31,0x41,0x59,0x26,0x53,0x59,0xf1,0xa2,
    0xf7,0xf4,0x00,0x00,0xc7,0x88,0x00,0x7f,0xe0,0x20,0x00,0x50,
    0x80,0x18,0x05,0x2a,0x86,0x13,0x38,0x22,0xf0,0x45,0xe8,0x8b,
    0xe1,0x16,0x04,0x59,0x11,0x68,0x45,0xb1,0x17,0xe2,0x2e,0x08,
    0xba,0x2e,0xe4,0x8a,0x70,0xa1,0x21,0xe3,0x45,0xef,0xe8))))
xz <- memCompress(raw.driver, 'xz')
stopifnot(identical(xz, as.raw(c(
    0xfd,0x37,0x7a,0x58,0x5a,0x00,0x00,0x01,0x69,0x22,0xde,0x36,
    0x02,0x00,0x21,0x01,0x1c,0x00,0x00,0x00,0x10,0xcf,0x58,0xcc,
    0xe0,0x07,0xcf,0x00,0x1c,0x5d,0x00,0x18,0x8c,0x82,0xb6,0xc4,
    0x11,0x34,0x5c,0x4e,0xe1,0xdd,0x73,0xb3,0x3f,0x62,0x14,0x77,
    0xb7,0x5a,0x65,0x2b,0x05,0x70,0xb3,0x4b,0x45,0xde,0x00,0x00,
    0x9b,0x88,0xb9,0x10,0x00,0x01,0x34,0xd0,0x0f,0x00,0x00,0x00,
    0x69,0xfe,0x28,0x8d,0x3e,0x30,0x0d,0x8b,0x02,0x00,0x00,0x00,
    0x00,0x01,0x59,0x5a))))
stopifnot(identical(memCompress(raw.driver, 'none'), raw.driver))
for (codec in c('gzip', 'bzip2', 'xz', 'none')) {
    compressed <- memCompress(raw.driver, codec)
    stopifnot(identical(memDecompress(compressed, codec), raw.driver))
    stopifnot(identical(memDecompress(compressed, 'unknown'), raw.driver))
    stopifnot(identical(memDecompress(compressed, codec, asChar=TRUE), char))
}
hello <- charToRaw('hello')
stopifnot(identical(memCompress(hello, 'gzip'), as.raw(c(
    0x78,0x9c,0xcb,0x48,0xcd,0xc9,0xc9,0x07,0x00,0x06,0x2c,0x02,0x15))))
stopifnot(identical(memCompress(c('a', 'b'), 'none'), charToRaw('a\nb')))
err <- tryCatch(memCompress(1, 'gzip'), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'from' must be raw or character"))
"##,
            )
            .expect("memCompress/memDecompress GNU oracle regression");
    }

    /// GNU's ls/objects closure lattice and missing-formal forwarding:
    /// ls.str forwards its omitted name through ls without forcing it,
    /// print.ls_str renders the frame's missing binding through the classed
    /// getMissingError path, unsorted frame scans are newest-first, and the
    /// variadic extreme treats NULL as integer(0). Package attachments expose
    /// exports only, so registered non-exported S3 methods keep their GNU
    /// visibility stars in methods()/.S3methods().
    #[test]
    fn ls_missing_forwarding_and_print_ls_str_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
E <- environment((function(miss)function(){})())
E$i <- 2:4
E$o <- as.name('foobar')
E$cl <- expression(sin(x))[[1]]
x <- ls.str(E)
stopifnot(identical(as.character(x), c('cl','i','miss','o')))
stopifnot(identical(capture.output(print(x)), c(
    'cl :  language sin(x)',
    'i :  int [1:3] 2 3 4',
    'miss : <missing>',
    'o :  symbol foobar')))
stopifnot(identical(ls(E), c('cl','i','miss','o')))
stopifnot(identical(ls(envir=E, sorted=FALSE), c('cl','o','i','miss')))
stopifnot(identical(ls(envir=E, pattern='^i'), 'i'))
stopifnot(identical(ls, objects), !is.primitive(ls))
f <- function(x) missing(x)
g <- function(y) f(y)
stopifnot(identical(g(), TRUE))
e <- tryCatch(get('miss', envir=E), error=function(e)e)
stopifnot(inherits(e, 'getMissingError'), inherits(e, 'missingArgError'),
          identical(conditionMessage(e), 'argument "miss" is missing, with no default'))
e0 <- tryCatch((function(x)x)(), error=function(e)e)
stopifnot(inherits(e0, 'evalError'), inherits(e0, 'missingArgError'))
stopifnot(identical(typeof(max(1, NULL)), 'double'),
          identical(typeof(max(1L, NULL)), 'integer'),
          identical(typeof(sum(NULL)), 'integer'),
          identical(typeof(prod(NULL)), 'double'))
m1 <- methods(na.omit)
setClass('bla')
setMethod('na.omit', 'bla', function(object, ...) 'na.omit(<bla>)')
stopifnot(identical(m1, .S3methods('na.omit')))
stopifnot(!exists('na.omit.data.frame', envir=as.environment('package:stats'), inherits=FALSE))
"##,
            )
            .expect("ls missing-forwarding GNU oracle regression");
    }

    /// GNU regression lattice around the compressed-file block:
    /// weighted.mean accepts na.rm with weighted.mean.default's missingness
    /// propagation, zero-column frames measure compact automatic row names
    /// in complete.cases, and ls never enumerates unreachable empty names
    /// produced from partially unnamed list environments.
    #[test]
    fn weighted_mean_zero_column_and_unnamed_environment_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
stopifnot(identical(101.5, weighted.mean(c(101, 102, NA), na.rm=TRUE)))
stopifnot(identical(NA_real_, weighted.mean(c(101, 102, NA))))
stopifnot(identical(NA_real_, weighted.mean(c(1, 2), w=c(1, NA), na.rm=TRUE)))
stopifnot(identical(NaN, weighted.mean(0[0])))
stopifnot(identical(NaN, weighted.mean(rep(NA_real_, 2), na.rm=TRUE)))
cc <- complete.cases(data.frame(1:10)[-1])
stopifnot(identical(length(cc), 10L), all(cc), is.null(names(cc)))
stopifnot(identical(with(list(a=1, 2), ls()), 'a'))
"##,
            )
            .expect("weighted.mean/zero-column/unnamed environment oracle regression");
    }

    /// GNU's two-sample chisq.test builds the factor contingency table,
    /// computes Pearson's statistic and df from the margins, preserves the
    /// long-call data.name, and blanks an over-long row dimname exactly as
    /// the PR-fixed oracle arranges.
    #[test]
    fn chisq_test_two_way_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
x <- y <- rep(c(1000, 1001, 1002), each=5)
z <- eval(substitute(chisq.test(x,y), list(x=x)))
stopifnot(abs(as.numeric(z$statistic) - 30) < 1e-12)
stopifnot(abs(as.numeric(z$parameter) - 4) < 1e-12)
stopifnot(abs(z$p.value - 4.8944371280292126e-06) < 1e-12)
stopifnot(identical(z$method, "Pearson's Chi-squared test"))
stopifnot(identical(names(dimnames(z$observed)), c('', 'y')))
stopifnot(identical(as.numeric(rowSums(z$observed)), c(5,5,5)))
"##,
            )
            .expect("two-way chisq.test GNU oracle regression");
    }

    /// GNU's datetime diff lattice differences classed datetimes through
    /// their subtraction methods, preserving NA cells rather than throwing
    /// the modulo probe's missing truth value; mean.difftime forwards na.rm,
    /// units conversion rescales exactly, and the cumulative scale vector in
    /// units<-.difftime keeps its names exactly as do_cum arranges.
    #[test]
    fn datetime_diff_mean_units_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
z <- as.POSIXct(c('1980-01-01','1980-02-01',NA,'1980-03-01','1980-04-01'), tz='UTC')
zz <- diff(z)
stopifnot(inherits(zz, 'difftime'))
stopifnot(identical(attr(zz,'units'), 'days'))
stopifnot(identical(as.numeric(zz), c(31, NA, NA, 31)))
mz <- mean(zz, na.rm=TRUE)
stopifnot(inherits(mz, 'difftime'), identical(attr(mz,'units'), 'days'), identical(as.numeric(mz), 31))
d <- as.Date(c('1980-01-01','1980-02-01',NA,'1980-03-01','1980-04-01'))
dd <- diff(d)
stopifnot(inherits(dd, 'difftime'), identical(attr(dd,'units'), 'days'), identical(as.numeric(dd), c(31, NA, NA, 31)))
dh <- diff(d, units='hours')
stopifnot(identical(attr(dh,'units'), 'hours'), identical(as.numeric(dh), c(744, NA, NA, 744)))
err <- tryCatch(diff(z, lag=0), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'lag' and 'differences' must be integers >= 1"))
sc <- cumprod(c(secs=1,mins=60,hours=60,days=24,weeks=7))
stopifnot(identical(names(sc), c('secs','mins','hours','days','weeks')))
"##,
            )
            .expect("datetime diff/mean/units GNU oracle regression");
    }

    /// GNU's R-level quantile lattice preserves classed order statistics:
    /// ordered factors answer factors for types 1/3, Dates answer Dates
    /// rather than epoch-day numerics, and all nine numeric interpolation
    /// types retain GNU's exact values including NA probability propagation.
    #[test]
    fn quantile_classed_and_numeric_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
x <- c(9, 1, 4, 7, 2, 8, 3, 6, 5, 0)
pr <- c(0, 0.1, 0.25, 0.5, 0.75, 0.9, 1, NA)
expected <- list(
    c(0, 0, 2, 4, 7, 8, 9, NA),
    c(0.0, 0.5, 2.0, 4.5, 7.0, 8.5, 9.0, NA),
    c(0, 0, 1, 4, 7, 8, 9, NA),
    c(0.0, 0.0, 1.5, 4.0, 6.5, 8.0, 9.0, NA),
    c(0.0, 0.5, 2.0, 4.5, 7.0, 8.5, 9.0, NA),
    c(0.00, 0.10, 1.75, 4.50, 7.25, 8.90, 9.00, NA),
    c(0.00, 0.90, 2.25, 4.50, 6.75, 8.10, 9.00, NA),
    c(0, 11/30, 23/12, 4.5, 85/12, 8.633333333333333, 9, NA),
    c(0.0, 0.4, 1.9375, 4.5, 7.0625, 8.6, 9.0, NA)
)
for (tp in 1:9) {
    qs <- quantile(x, probs=pr, type=tp, names=FALSE)
    stopifnot(isTRUE(all.equal(as.numeric(qs), expected[[tp]], tolerance=1e-12)))
}
ll <- seq(as.Date('2000-1-7'), as.Date('1997-12-17'), by='-1 month')
q1 <- quantile(ll, type=1)
q3 <- quantile(ll, type=3)
stopifnot(inherits(q1, 'Date'), inherits(q3, 'Date'))
stopifnot(identical(unname(format(q1)), c('1998-01-07','1998-07-07','1999-01-07','1999-07-07','2000-01-07')))
stopifnot(identical(unname(format(q3)), c('1998-01-07','1998-06-07','1998-12-07','1999-07-07','2000-01-07')))
stopifnot(identical(names(q1), c('0%','25%','50%','75%','100%')))
xo <- ordered(1:11, labels=letters[1:11])
stopifnot(is.ordered(quantile(xo, type=1)), is.ordered(quantile(xo, type=3)))
err <- tryCatch(quantile(x, type=0), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'type' must be an integer in 1..9"))
"##,
            )
            .expect("classed/numeric quantile GNU oracle regression");
    }

    /// GNU's asymptotic Wilcox confidence intervals invert the continuity-corrected
    /// rank statistic through Brent's uniroot arrangement, giving identical
    /// point estimates across alternatives exactly as the PR-fixed oracle.
    #[test]
    fn wilcox_asymptotic_and_uniroot_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
alt <- eval(formals(stats:::wilcox.test.default)$alternative)
Z <- c(-2, 0, 1, 1, 2, 2, 3, 5, 5, 5, 7)
E1 <- sapply(alt, function(a.) wilcox.test(Z, conf.int=TRUE, alternative=a., exact=FALSE)$estimate)
stopifnot(identical(names(wilcox.test(Z, conf.int=TRUE, exact=FALSE)$estimate), '(pseudo)median'))
stopifnot(max(abs(E1 - 2.500088)) < 1e-4)
X <- c(6.5, 6.8, 7.1, 7.3, 10.2)
Y <- c(5.8, 5.8, 5.9, 6, 6, 6, 6.3, 6.3, 6.4, 6.5, 6.5)
E2 <- sapply(alt, function(a.) wilcox.test(X,Y, conf.int=TRUE, alternative=a., exact=FALSE)$estimate)
stopifnot(identical(names(wilcox.test(X,Y, conf.int=TRUE, exact=FALSE)$estimate), 'difference in location'))
stopifnot(max(abs(E2 - 0.9000572)) < 1e-4)
w <- wilcox.test(Z, conf.int=TRUE, exact=FALSE)
stopifnot(abs(w$p.value - 0.015789428614746) < 1e-12)
stopifnot(abs(w$conf.int[1] - 0.999983358339658) < 1e-8)
stopifnot(abs(w$conf.int[2] - 4.999959448117009) < 1e-8)
u <- uniroot(function(x) x^2 - 2, c(0,2))
stopifnot(abs(u$root - sqrt(2)) < 1e-4)
stopifnot(u$iter == 6, is.na(u$init.it), abs(u$estim.prec - 6.103516e-05) < 1e-8)
"##,
            )
            .expect("asymptotic wilcox/uniroot GNU oracle regression");
    }

    /// GNU's exact two-sample Smirnov probabilities use the path-counting
    /// recursions after rounding the statistic onto the 1/(m*n) lattice;
    /// utf8 conversion propagates scalar NA inputs exactly.
    #[test]
    fn exact_smirnov_and_utf8_na_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
ks5 <- ks.test(1:5, c(2.5,4.5))
stopifnot(all.equal(20/21, ks5$p.value, tol=1e-15))
stopifnot(abs(ks.test(1:5, c(2.5,4.5), alternative='greater')$p.value - 0.571428571428571) < 1e-12)
stopifnot(abs(ks.test(c(1,2), c(3,4))$p.value - 1/3) < 1e-12)
stopifnot(identical(utf8ToInt(NA_character_), NA_integer_))
stopifnot(identical(intToUtf8(NA_integer_), NA_character_))
stopifnot(identical(intToUtf8(NA_integer_, multiple=TRUE), NA_character_))
"##,
            )
            .expect("exact smirnov/utf8 GNU oracle regression");
    }

    /// GNU matrix multiplication promotes a dimensionless operand in whichever
    /// orientation is conformable against a matrix, while det's zero-column
    /// shortcut only applies when a finite zero was actually present.
    #[test]
    fn matrix_vector_promotion_and_det_na_oracle_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
u <- 1:3 ; v <- 1:5
U <- as.matrix(u)
stopifnot(identical(tcrossprod(u,v), tcrossprod(U,v)))
stopifnot(identical(tcrossprod(u,v), u %*% t(v)))
stopifnot(identical(tcrossprod(v,u), tcrossprod(v,U)))
stopifnot(identical(tcrossprod(v,u), v %*% t(u)))
m <- matrix(c(0, NA, 0, NA, NA, 0, 0, 0, 1), 3,3)
m0 <- rbind(0, cbind(0, m))
stopifnot(identical(c(det.m=det(m), det.m0=det(m0)), c(det.m=0, det.m0=0)))
stopifnot(is.na(det(matrix(c(1,NA,0,1),2))))
"##,
            )
            .expect("matrix-vector promotion/det GNU oracle regression");
    }

    /// Round-20 reg-tests-1b lattice: the resident GNU splines package loads
    /// through its NAMESPACE, NextMethod preserves named optional arguments,
    /// model.frame drops unused factor levels, and expression replacement
    /// preserves EXPRSXP type.
    #[test]
    fn splines_nextmethod_modelframe_expression_regression() {
        let mut session = Session::new();
        session
            .eval_script(
                r##"
h <- function(object, x, nseg=50, deriv=0, ...) UseMethod("h")
h.a <- function(object, x, nseg=50, deriv=0, ...) NextMethod("h")
h.b <- function(object, x, nseg=50, deriv=0, ...) deriv
stopifnot(identical(h(structure(1,class=c("a","b")),2,deriv=3), 3))

f <- factor(c(NA, 1, 2), levels = 1:3, labels = 1:3)
mf <- model.frame(~ f, na.action = na.pass, drop.unused.levels = TRUE)
stopifnot(identical(mf$f, f[,drop=TRUE]))

x1 <- x2 <- x3 <- expression(a = pi, b = pi^2)
x1["b"] <- expression(pi^3)
stopifnot(is.expression(x1))
x1["a"] <- NULL
stopifnot(is.expression(x1))
x2[["b"]] <- quote(pi^3)
stopifnot(is.expression(x2))
x2[["a"]] <- NULL
stopifnot(is.expression(x2))
x3$a <- NULL
stopifnot(is.expression(x3))

stopifnot(require(splines))
d1 <- c(616.1, 570.1, 523.7, 477.3, 431.3, 386.2, 342.4, 300.4, 260.4,
        222.7, 187.8, 155.7, 126.7, 100.8,  78.1,  58.6,  42.2,  28.7,
         18.1,  10.2)
r1 <- c(104.4, 110  , 115.5, 121,   126.6, 132.1, 137.7, 143.2, 148.8,
        154.3, 159.9, 165.4, 170.9, 176.5, 182,   187.6, 193.1, 198.7,
        204.2, 209.8)
sp1 <- interpSpline(r1,d1)
psp1 <- predict(sp1)
bsp1 <- backSpline(sp1)
dy <- diff(predict(bsp1, .5 + 18:30)$y)
stopifnot(-.9 < dy, dy < -.35)
stopifnot(identical(sprintf('%a', dy), c(
'-0x1.2cea3d280d3p-1', '-0x1.202083f625cp-1', '-0x1.1356cac43e6p-1',
'-0x1.068d119256ep-1', '-0x1.f386b0c0dfp-2', '-0x1.d9f33e5d102p-2',
'-0x1.c05fcbf9414p-2', '-0x1.a6cc5995726p-2', '-0x1.8d38e731a38p-2',
'-0x1.73a574cdd4ap-2', '-0x1.be9c99f2944p-1', '-0x1.d3e3b8d92c6p-2')))
detach("package:splines")
"##,
            )
            .expect("splines/model.frame/expression GNU regression");
    }

    #[test]
    fn multivariate_acf_and_ccf_print_gnus_lag_lattice() {
        let mut session = Session::new();
        let output = session
            .eval_script(
                r#"
set.seed(99)
z <- matrix(rnorm(50),,2); z[6,] <- NA; z <- ts(z)
acf(z, na.action=na.pass, plot = FALSE)
ccf(z[,1], z[,2], na.action=na.pass, plot=FALSE)
"#,
            )
            .expect("multivariate acf/ccf regression");
        assert_eq!(
            output,
            "\nAutocorrelations of series ‘z’, by lag\n\n, , Series 1\n\n Series 1     Series 2    \n  1.000 (  0) -0.137 (  0)\n  0.266 (  1) -0.001 ( -1)\n -0.278 (  2)  0.156 ( -2)\n  0.031 (  3)  0.383 ( -3)\n  0.238 (  4)  0.223 ( -4)\n -0.072 (  5)  0.294 ( -5)\n -0.307 (  6)  0.030 ( -6)\n -0.213 (  7)  0.057 ( -7)\n  0.077 (  8)  0.008 ( -8)\n  0.077 (  9) -0.290 ( -9)\n -0.090 ( 10) -0.152 (-10)\n\n, , Series 2\n\n Series 1     Series 2    \n -0.137 (  0)  1.000 (  0)\n -0.050 (  1)  0.129 (  1)\n -0.439 (  2)  0.040 (  2)\n -0.034 (  3) -0.137 (  3)\n  0.192 (  4) -0.100 (  4)\n  0.076 (  5) -0.380 (  5)\n -0.003 (  6)  0.038 (  6)\n  0.194 (  7)  0.054 (  7)\n -0.005 (  8) -0.009 (  8)\n -0.350 (  9)  0.082 (  9)\n -0.168 ( 10)  0.088 ( 10)\n\n\nAutocorrelations of series ‘X’, by lag\n\n   -10     -9     -8     -7     -6     -5     -4     -3     -2     -1      0 \n-0.152 -0.290  0.008  0.057  0.030  0.294  0.223  0.383  0.156 -0.001 -0.137 \n     1      2      3      4      5      6      7      8      9     10 \n-0.050 -0.439 -0.034  0.192  0.076 -0.003  0.194 -0.005 -0.350 -0.168 \n",
            "multivariate acf/ccf byte lattice changed: {output:?}"
        );
    }

    #[test]
    fn finalizer_warnings_flush_after_finalizer_output_and_main_warnings() {
        let mut session = Session::new();
        session
            .eval_script("fin <- function(x) { cat('fin\\n'); warning('wfin') }")
            .expect("finalizer definition");
        queue_dead_key_finalizer(&mut session, "fin");

        let output = session
            .eval_script("{ cat('statement\\n'); warning('wmain') }")
            .expect("statement");
        let statement = output.find("statement\n").expect("statement output");
        let main_warning = output.find("wmain").expect("main warning");
        let finalizer_output = output.find("fin\n").expect("finalizer output");
        let finalizer_warning = output.find("wfin").expect("finalizer warning");
        assert!(
            statement < main_warning
                && main_warning < finalizer_output
                && finalizer_output < finalizer_warning,
            "unexpected ordering: {output:?}"
        );
    }
}

#[cfg(test)]
mod projected_error_tests {
    use super::*;

    #[test]
    fn raw_and_escaped_projection_charge_their_owner_through_collection() {
        let mut session = Session::new();
        session.heap.conditions.error_call = ValueId::NO_CALL;
        let base = session.heap.payload_bytes();
        let raw = b"Error: \xff\xe2\x82\n";
        let display = "Error: \\xff\\xe2\\x82\n";
        let (signal, source) =
            session.hold_uncaught(EvalError::ByteCondition(vec![0xff, 0xe2, 0x82]).into());
        assert_eq!(session.heap.payload_bytes(), base + 3);
        session.heap.limits.memory_cap_bytes = Some(base + 3 + raw.len() + display.len() - 1);
        let rejected = session.compose_uncaught_error(&signal);
        assert_eq!(rejected.text, "Error: memory limit exceeded\n");
        assert_eq!(session.heap.payload_bytes(), base + 3);
        assert!(!session.heap.limits.memory_cap_tripped);

        session.heap.limits.memory_cap_bytes = Some(base + 3 + 2 * (raw.len() + display.len()));
        let rendered = session.compose_uncaught_error(&signal);
        assert_eq!(rendered.text, display);
        assert_eq!(session.heap.error_message_bytes(), raw);
        assert_eq!(session.uncaught_error_text(), Some(display));
        let collections = session.heap.collection_count();
        session.boundary_maintenance(ValueId::NIL, &[]).unwrap();
        assert!(session.heap.collection_count() > collections);
        let held = session.heap.payload_bytes();
        drop(rendered);
        assert_eq!(session.heap.payload_bytes(), held - display.len());
        drop(signal);
        drop(source);
        assert_eq!(session.heap.payload_bytes(), held - display.len() - 3);
        assert_eq!(session.uncaught_error_text(), Some(display));
    }

    #[test]
    fn denied_call_rendering_reports_memory_limit_and_recovers() {
        let mut session = Session::new();
        let input = format!("f(\"{}\")", "x".repeat(2048));
        let call =
            parse_native_expressions(&input, &mut session.heap, &mut session.interner).unwrap()[0];
        session.heap.conditions.error_call = call;
        let base = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(base + 256);
        let signal = RSignal::Error(EvalError::TypeError("problem"));
        let failure = session.compose_uncaught_error(&signal);
        assert_eq!(failure.text, "Error: memory limit exceeded\n");
        assert_eq!(session.heap.payload_bytes(), base);
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
        let recovered = session.compose_uncaught_error(&signal);
        assert!(recovered.text.starts_with("Error in f("));
        assert!(recovered.text.ends_with("problem\n"));
    }

    #[test]
    fn host_escape_checks_the_raw_buffer_and_returned_projection_together() {
        let mut session = Session::new();
        let base = session.heap.payload_bytes();
        for (available, expected) in [(9, "memory limit exceeded"), (10, "\\xff\\xff")] {
            session.heap.limits.memory_cap_bytes = Some(base + available);
            let (signal, source) =
                session.hold_uncaught(EvalError::ByteCondition(vec![255, 255]).into());
            let projected = project_signal(&mut session.heap, signal, source);
            assert_eq!(projected.text, expected);
            assert_eq!(
                session.heap.payload_bytes(),
                base + if available == 10 { 8 } else { 0 }
            );
            drop(projected);
            assert_eq!(session.heap.payload_bytes(), base);
        }
    }

    #[test]
    fn finalizer_diagnostic_and_table_survive_gc_or_report_denial_without_storage() {
        let mut session = Session::new();
        let mut errors = FinalizerErrors::default();
        let base = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(base);
        for _ in 0..2 {
            errors.record(&mut session.heap, 2, EvalError::TypeError("failed").into());
        }
        assert!(errors.lines().eq([FinalizerErrors::DENIED; 2]));
        assert_eq!(session.heap.payload_bytes(), base);
        assert!(!session.heap.limits.memory_cap_tripped);
        let mut errors = FinalizerErrors::default();
        session.heap.limits.memory_cap_bytes = Some(base + 4096);
        errors.record(
            &mut session.heap,
            1,
            EvalError::Condition("failed".into()).into(),
        );
        session.boundary_maintenance(ValueId::NIL, &[]).unwrap();
        assert!(errors.lines().eq(["Error in finalizer: failed\n"]));
        let cost =
            errors.lines.capacity() * size_of::<ProjectedError>() + errors.lines[0].text.len();
        let held = session.heap.payload_bytes();
        drop(errors);
        assert_eq!(session.heap.payload_bytes(), held - cost);
    }

    #[test]
    fn parse_projection_admits_source_capacity_and_rendering_together() {
        let mut session = Session::new();
        let mut text = String::with_capacity(4096);
        text.push_str("bad");
        let error = ParseError(text, None);
        let base = session.heap.payload_bytes();
        let rendered = "Error: bad\n";
        session.heap.limits.memory_cap_bytes = Some(base + error.0.capacity() + rendered.len() - 1);
        assert_eq!(
            session.render_parse_error(&error).text,
            "Error: memory limit exceeded\n"
        );
        assert_eq!(session.heap.payload_bytes(), base);
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = Some(base + error.0.capacity() + 2 * rendered.len());
        assert_eq!(session.render_parse_error(&error).text, rendered);
        assert_eq!(session.uncaught_error_text(), Some(rendered));
        assert_eq!(session.heap.payload_bytes(), base + rendered.len());
    }

    #[test]
    fn matrix_index_subsetting_skips_zero_rows_and_rejects_negatives() {
        Session::new()
            .eval_script(
                r#"
x <- matrix(1:6, ncol = 2L)
stopifnot(identical(x[rbind(c(1, 1), c(2, 2), c(0, 1))], c(1L, 5L)),
          identical(x[rbind(c(1, 1), c(0, NA), c(2, NA), c(0, 99))], c(1L, NA_integer_)),
          identical(x[rbind(c(1, 1), c(0, -4))], 1L),
          identical(x[rbind(c(NA, 0), c(NA, -1))], c(NA_integer_, NA_integer_)))
err_neg <- tryCatch(x[rbind(c(1, 1), c(-1, 2))], error = conditionMessage)
stopifnot(identical(err_neg, "negative values are not allowed in a matrix subscript"))
err_oob <- tryCatch(x[rbind(c(4, 0))], error = conditionMessage)
stopifnot(identical(err_oob, "subscript out of bounds"))
"#,
            )
            .expect("PR#7824 matrix index subsetting semantics");
    }

    #[test]
    fn options_error_handler_continues_script_and_runs_callbacks() {
        let mut session = Session::new();
        let full = session.eval_full(
            r#"
options(error = expression(NULL))
f <- function(x) stop("boom")
f(1)
cat("after_expr\n")
options(error = function() cat("fn_handler\n"))
f(2)
cat("after_fn\n")
options(error = quote(cat("call_handler\n")))
f(3)
cat("after_call\n")
"#,
        );
        assert!(full.error.is_none(), "expected error= handler to continue");
        assert!(full.stdout.contains("after_expr\n"));
        assert!(full.stdout.contains("fn_handler\nafter_fn\n"));
        assert!(full.stdout.contains("call_handler\nafter_call\n"));
    }

    #[test]
    fn nls_plinear_selfstart_and_summary_rmat_regression() {
        Session::new()
            .eval_script(
                r#"
Lob.329 <- Loblolly[Loblolly$Seed == "329", ]
init <- getInitial(height ~ SSasympOrig(age, Asym, lrc), data = Lob.329)
stopifnot(identical(names(init), c("Asym", "lrc")),
          abs(init["Asym"] - 315.045535) < 1e-3,
          abs(init["lrc"] - (-4.813893)) < 1e-3)
fm1 <- nls(height ~ SSasympOrig(age, Asym, lrc), data = Lob.329)
sm <- summary(fm1)
stopifnot(inherits(sm, "summary.nls"),
          identical(rownames(sm$coefficients), c("Asym", "lrc")),
          all(is.finite(sm$coefficients)))
Chick.1 <- ChickWeight[ChickWeight$Chick == 1, ]
fm_logis <- nls(weight ~ SSlogis(Time, Asym, xmid, scal), data = Chick.1)
warned <- FALSE
fm_warn <- withCallingHandlers(
    update(fm_logis, control = nls.control(maxiter = 1, tol = 1e-12, warnOnly = TRUE)),
    warning = function(w) { warned <<- TRUE; invokeRestart("muffleWarning") }
)
stopifnot(inherits(fm_warn, "nls"), warned, !fm_warn$convInfo$isConv)
"#,
            )
            .expect("nls plinear, selfStart, summary.nls Rmat, and warnOnly regression");
    }

    #[test]
    fn constr_optim_barrier_gradient_and_axis_expression_labels_regression() {
        Session::new()
            .eval_script(
                r#"
fr <- function(x) {
    x1 <- x[1]
    x2 <- x[2]
    100 * (x2 - x1 * x1)^2 + (1 - x1)^2
}
grr <- function(x) {
    x1 <- x[1]
    x2 <- x[2]
    c(-400 * x1 * (x2 - x1 * x1) - 2 * (1 - x1),
       200 *      (x2 - x1 * x1))
}
res <- constrOptim(c(-1.2, 0.9), fr, grr, ui = rbind(c(-1, 0), c(0, -1)), ci = c(-1, -1))
stopifnot(identical(res$convergence, 0L),
          all(abs(res$par - c(1, 1)) < 1e-3),
          res$value < 1e-5)

plot(0:5, 0:5, type = "n", axes = FALSE)
axis(2, at = c(2.5, 5), labels = expression(frac(phi[1], 2), phi[1]), pos = 0, las = 1)
axis(1, at = 1, labels = quote(alpha + beta))
"#,
            )
            .expect("constrOptim analytic barrier gradient and axis plotmath labels regression");
    }

    #[test]
    fn readlines_preserves_raw_bytes_and_inline_script_stdin() {
        let mut session = Session::new();
        let mut script = Vec::new();
        script.extend_from_slice(b"inp <- readLines(n = 2)\n");
        script.extend_from_slice(b"caf\xe9\n");
        script.extend_from_slice(b"\xe9\xe8\n");
        script.extend_from_slice(
            b"stopifnot(identical(charToRaw(inp[1]), as.raw(c(0x63, 0x61, 0x66, 0xe9))),\n",
        );
        script
            .extend_from_slice(b"          identical(charToRaw(inp[2]), as.raw(c(0xe9, 0xe8))))\n");
        script.extend_from_slice(b"tf <- tempfile()\nwriteBin(as.raw(c(0xe9, 0x0a)), tf)\n");
        script.extend_from_slice(b"from_file <- readLines(tf, encoding = \"latin1\")\n");
        script.extend_from_slice(b"stopifnot(identical(charToRaw(from_file), as.raw(0xe9)),\n");
        script.extend_from_slice(
            b"          identical(Encoding(from_file), \"latin1\"))\nunlink(tf)\n",
        );
        let full = session.eval_full_bytes(&script);
        assert!(
            full.error.is_none(),
            "expected raw-byte readLines and inline script stdin to succeed: {:?}",
            full.error
        );
    }

    #[test]
    fn merge_factor_keys_and_print_attr_and_list_matrix_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
authors <- data.frame(
    surname = c("Tukey", "Venables", "Tierney", "Ripley", "McNeil"),
    nationality = c("US", "Australia", "US", "UK", "Australia"),
    stringsAsFactors = TRUE)
books <- data.frame(
    surname = c("Tukey", "Venables", "Tierney", "Ripley", "Ripley", "McNeil", "R Core"),
    title = c("EDA", "MASS", "LISP", "Spatial", "Stochastic", "Interactive", "Intro"),
    stringsAsFactors = TRUE)
m_all_x <- merge(authors, books, all.x = TRUE)
m_all_y <- merge(authors, books, all.y = TRUE)
m_empty <- merge(authors, books[7, ])
stopifnot(
    is.factor(m_all_x$surname),
    identical(as.character(m_all_x$surname),
              c("McNeil", "Ripley", "Ripley", "Tierney", "Tukey", "Venables")),
    identical(as.character(m_all_x$title),
              c("Interactive", "Spatial", "Stochastic", "LISP", "EDA", "MASS")),
    is.factor(m_all_y$surname),
    identical(as.character(m_all_y$surname),
              c("McNeil", "Ripley", "Ripley", "Tierney", "Tukey", "Venables", "R Core")),
    identical(levels(m_all_y$surname),
              c("McNeil", "Ripley", "Tierney", "Tukey", "Venables", "R Core")),
    is.factor(m_empty$surname),
    nrow(m_empty) == 0L
)

x <- 1
attr(x, "scaled:center") <- 2
print(x)
m <- matrix(list(NULL, factor("foo"), factor(c("a", "b")), factor(NA, levels = "a")), nrow = 1)
print(m)
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
        assert!(
            output.stdout.contains("attr(,\"scaled:center\")"),
            "unexpected attr print:\n{}",
            output.stdout
        );
        assert!(
            !output.stdout.contains("`scaled:center`"),
            "attr name should not be backtick-quoted:\n{}",
            output.stdout
        );
        assert!(
            output.stdout.contains("NULL foo  factor,2 NA"),
            "unexpected list matrix print:\n{}",
            output.stdout
        );
    }

    #[test]
    fn reg_plot_graphics_warnings_and_points_validation_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
options(warn = 1)
t1 <- ts(0:100)
plot(t1, log = "y")
plot(cbind(t1, 10 * t1, t1 - 4), log = "y", plot.type = "single")
stopifnot(par("usr")[4] > 3)
err <- tryCatch(points(4, pch = c(NA, FALSE)), error = function(e) e)
stopifnot(identical(conditionMessage(err), "only NA allowed in logical plotting symbol"),
          grepl("^plot\\.xy\\(", deparse1(conditionCall(err))))
dotchart(table(infert$education))
y74 <- 2^(-1074 + 0:7)
plot(y74, log = "y", xlab = "", ylab = "", xaxt = "n")
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
        assert!(
            output
                .output
                .contains("1 y value <= 0 omitted from logarithmic plot"),
            "missing plot.ts single warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("7 y values <= 0 omitted from logarithmic plot"),
            "missing plot.ts multi warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("Warning in dotchart(table(infert$education)) :"),
            "missing dotchart warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("Warning in plot.window(...) :\n  R_pretty(): very small range"),
            "missing plot.window R_pretty warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("Warning in axis(side = side, at = at, labels = labels, ...) :\n  CreateAtVector [log-axis()]: small axp[0] = 4.94066e-324"),
            "missing axis CreateAtVector warning:\n{}",
            output.output
        );
    }

    #[test]
    fn env_profile_debug_browser_and_deparse_cutoff_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
n <- 123L
l <- setNames(vector("list", n), seq_len(n))
ehLs <- lapply(1:6, function(sz) list2env(l, hash = TRUE, size = sz))
stopifnot(identical(vapply(ehLs, \(.) env.profile(.)$size, 0), c(146, 146, 146, 146, 146, 143)))
stopifnot(is.null(env.profile(new.env(hash = FALSE))))
err_ep <- tryCatch(env.profile(1L), error = conditionMessage)
stopifnot(identical(err_ep, "argument is not an environment"))

f <- function(x) x + 1
stopifnot(!isdebugged(f))
vis <- withVisible(debug(f))
stopifnot(!vis$visible, is.null(vis$value), isdebugged(f))
undebug(f)
stopifnot(!isdebugged(f))

Sys.setenv("_R_CHECK_BROWSER_NONINTERACTIVE_" = "true")
err_br <- tryCatch(browser(), error = conditionMessage)
stopifnot(identical(err_br, "non-interactive browser() -- left over from debugging?"))
stopifnot(is.null(browser(expr = FALSE)))
Sys.unsetenv("_R_CHECK_BROWSER_NONINTERACTIVE_")

op <- options(deparse.cutoff = 100L)
stopifnot(identical(op$deparse.cutoff, 60L), identical(getOption("deparse.cutoff"), 100L))
options(op)
stopifnot(identical(getOption("deparse.cutoff"), 60L))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
    }

    #[test]
    fn rank_deficient_vcov_confint_logic_warn_stem_hist_and_arima_xreg_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
options(warn = 1, useFancyQuotes = FALSE)
# Rank-deficient lm vcov/confint
x <- 1:6
x2 <- 2 * x
y <- c(1, 3, 2, 5, 4, 6)
fit <- lm(y ~ x + x2)
vc <- vcov(fit)
stopifnot(identical(dim(vc), c(3L, 3L)), all(is.na(vc["x2", ])), all(is.na(vc[, "x2"])))
ci <- confint(fit)
stopifnot(identical(dim(ci), c(3L, 2L)), all(is.na(ci["x2", ])), all(is.finite(ci["x", ])))

# Elementwise & / | recycling warning
z1 <- c(TRUE, FALSE, TRUE)
z2 <- c(TRUE, TRUE, FALSE, FALSE)
invisible(z1 & z2)
invisible(z1 | as.matrix(z2))

# stem(123) decimal point and hist(plot = FALSE) unused argument warnings
stem(123)
invisible(hist(1:10, plot = FALSE, col = "red"))
invisible(hist(1:10, plot = FALSE, col = "red", xlab = "x"))

# arima with 1D vector xreg
set.seed(1)
ts_x <- ts(cumsum(rnorm(40)), frequency = 1)
xreg_vec <- seq_len(40) / 40
afit <- arima(ts_x, xreg = xreg_vec, order = c(1, 0, 0))
stopifnot("xreg_vec" %in% names(coef(afit)))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
        assert!(
            output
                .output
                .contains("Warning in z1 & z2 :\n  longer object length is not a multiple of shorter object length"),
            "missing & recycling warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("Warning in z1 | as.matrix(z2) :\n  longer object length is not a multiple of shorter object length"),
            "missing | matrix recycling warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("The decimal point is 2 digit(s) to the right of the |"),
            "wrong stem(123) decimal point:\n{}",
            output.output
        );
        assert!(
            output.output.contains("argument 'col' is not made use of"),
            "missing singular hist warn.unused:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("arguments 'col', 'xlab' are not made use of"),
            "missing plural hist warn.unused:\n{}",
            output.output
        );
    }

    #[test]
    fn complex_log_base_round_missing_scipen_missing_subscript_and_s3method_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
options(warn = 1)

# 1. Two-argument complex log(x, base)
z1 <- log(0+1i, 10)
z2 <- log(10, 0+1i)
stopifnot(is.complex(z1), abs(Re(z1)) < 1e-12, abs(Im(z1) - (pi / 2) / log(10)) < 1e-12)
stopifnot(is.complex(z2), abs(Re(z2)) < 1e-12, abs(Im(z2) + log(10) / (pi / 2)) < 1e-12)

# 2. round/signif missing x vs missing digits
stopifnot(identical(round(, x = 1.4), 1), identical(signif(, x = 1.4), 1.4))
stopifnot(identical((function(...) round(..., 1.6, ))(), 2))
stopifnot(identical((function(...) signif(..., 1.6, ))(), 1.6))
err_r <- tryCatch(round(digits = 1, x = ), error = conditionMessage)
err_s <- tryCatch(signif(digits = 1, x = ), error = conditionMessage)
stopifnot(identical(err_r, 'argument "x" is missing, with no default'),
          identical(err_s, 'argument "x" is missing, with no default'))

# 3. options(scipen = ...) validation & clamping
sc0 <- getOption("scipen")
stopifnot(identical(tryCatch(options(scipen = NULL), error = conditionMessage),
                    "option 'scipen' cannot be deleted"))
stopifnot(identical(tryCatch(options(scipen = 1:2), error = conditionMessage),
                    "invalid 'scipen'"))
stopifnot(identical(tryCatch(options(scipen = 1e99), error = conditionMessage),
                    "setting scipen=1e+99 is out of range"))
stopifnot(identical(getOption("scipen"), sc0))
options(scipen = -100)
stopifnot(identical(getOption("scipen"), -9L))
options(scipen = 100000)
stopifnot(identical(getOption("scipen"), 9999L))
options(scipen = NA_real_)
stopifnot(identical(getOption("scipen"), 0L))
options(scipen = sc0)

# 4. MissingSubscriptError for [[]], NULL[[]], and [[]] <-
e1 <- tryCatch(c(a = 1, 2)[[]], error = identity)
en <- tryCatch(NULL[[]], error = identity)
xx <- c(a = 1, 2:3)
e2 <- tryCatch(xx[[]] <- pi, error = identity)
stopifnot(inherits(e1, "MissingSubscriptError"),
          identical(e1$call, quote(c(a = 1, 2)[[]])),
          identical(class(e1), class(en)),
          identical(class(e1), class(e2)),
          identical(conditionMessage(en), "missing subscript"),
          identical(en[c("call", "object")], list(call = quote(NULL[[]]), object = NULL)),
          identical(e2$object, xx))

# 5. base::.S3method registration
coef.foo <- function(object, ...) "the coef.foo() method"
.S3method("coef", "foo", coef.foo)
rm(coef.foo)
stopifnot(identical(coef(structure(1, class = "foo")), "the coef.foo() method"))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
        assert!(
            output.output.contains("invalid 'scipen' -100, used -9"),
            "missing scipen min clamp warning:\n{}",
            output.output
        );
        assert!(
            output.output.contains("invalid 'scipen' 100000, used 9999"),
            "missing scipen max clamp warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("invalid 'scipen' -2147483648, used 0"),
            "missing scipen NA warning:\n{}",
            output.output
        );
    }

    #[test]
    fn expression_duplicated_summary_dup_narm_colon_length_and_predict_newdata_regression() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
options(warn = 1)

# 1. duplicated / anyDuplicated / unique on expressions
expr9 <- expression(1, 0+1, x+1, x+2, x+1, (x)+1, 1, (1), (x+1))
l9 <- as.list(expr9)
ch9 <- vapply(l9, deparse, "")
stopifnot(identical(anyDuplicated(l9), 5L),
          identical(anyDuplicated(l9), anyDuplicated(expr9)),
          identical(duplicated(expr9), duplicated(ch9)),
          identical(unique(expr9), expr9[-c(5, 7)]))

# 2. Summary-group duplicate na.rm / finite error
mT <- tryCatch(sum(3, 4, na.rm = 5, 6, NA, 8, na.rm = TRUE), error = identity)
mF <- tryCatch(min(3, 4, na.rm = 5, 6, NA, 8, na.rm = FALSE), error = identity)
mR <- tryCatch(range(1:3, finite = TRUE, finite = FALSE), error = identity)
stopifnot(inherits(mT, "error"),
          inherits(mF, "error"),
          isTRUE(all.equal(mT, mF)),
          grepl('formal argument "na.rm" matched by multiple', conditionMessage(mT)),
          grepl('formal argument "finite" matched by multiple', conditionMessage(mR)))

# 3. colon length > 1 warning and _R_CHECK_LENGTH_COLON_ error
a <- 1:2
Sys.setenv("_R_CHECK_LENGTH_COLON_" = "true")
stopifnot(identical(tryCatch(a:1, error = conditionMessage), "numerical expression has length > 1"),
          identical(tryCatch(2:a, error = conditionMessage), "numerical expression has length > 1"))
Sys.unsetenv("_R_CHECK_LENGTH_COLON_")
stopifnot(identical(a:1, 1L), identical(2:a, 2:1))

# 4. predict.lm newdata row-count mismatch warning
x <- 1:10
y <- 2 * x + 1
fit <- lm(y ~ x)
invisible(predict(fit, newdata = data.frame(z = 1:2)))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
        assert!(
            output.output.contains(
                "Warning in a:1 :\n  numerical expression has 2 elements: only the first used"
            ),
            "missing a:1 length warning:\n{}",
            output.output
        );
        assert!(
            output.output.contains(
                "Warning in 2:a :\n  numerical expression has 2 elements: only the first used"
            ),
            "missing 2:a length warning:\n{}",
            output.output
        );
        assert!(
            output
                .output
                .contains("'newdata' had 2 rows but variables found have 10 rows"),
            "missing predict.lm newdata warning:\n{}",
            output.output
        );
    }

    #[test]
    fn eval_full_bytes_streaming_preserves_keep_source_srcref() {
        let mut session = Session::new();
        let script = br#"
line <- readLines(n = 1)
hello-inline
stopifnot(identical(line, "hello-inline"))
op <- options(keep.source = TRUE)
f <- function(x=1) { # 'x' not really needed
    x+x + 2*x+1 # (note spaces)
}
stopifnot(exprs = {
    identical(capture.output(f) -> fsrc, capture.output(print(f)))
    length(fsrc) == 3
    grepl("(x=1)", fsrc[1], fixed = TRUE)
    grepl("really needed", fsrc[1], fixed = TRUE)
    grepl("x + 2*x+1 # (note", fsrc[2], fixed = TRUE)
})
options(op)
"#;
        let output = session.eval_full_bytes(script);
        assert!(output.error.is_none(), "{}", output.output);
    }

    #[test]
    fn modern_base_r4_functions_and_internals_match_gnu() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
# sort_by (R 4.4)
df <- data.frame(g = c("b", "a", "a", "b"), x = c(2, 3, 1, 1))
s1 <- sort_by(df, ~ g + x)
stopifnot(identical(s1$g, c("a", "a", "b", "b")),
          identical(s1$x, c(1, 3, 1, 2)),
          identical(sort_by(c("c", "a", "b"), c(3, 1, 2)), c("a", "b", "c")))

# grepv (R 4.5)
stopifnot(identical(grepv("^a", c("apple", "banana", "apricot")), c("apple", "apricot")),
          identical(grepv("^a", c("apple", "banana"), invert = TRUE), "banana"))

# slice.index and array2DF (R 4.3)
a <- array(1:6, dim = c(2, 3), dimnames = list(r = c("r1", "r2"), c = c("c1", "c2", "c3")))
stopifnot(identical(slice.index(a, 1L), matrix(c(1L, 2L, 1L, 2L, 1L, 2L), 2, 3)),
          identical(slice.index(a, "c"), matrix(c(1L, 1L, 2L, 2L, 3L, 3L), 2, 3)))
adf <- array2DF(a)
stopifnot(is.data.frame(adf), identical(nrow(adf), 6L), identical(adf$Value, 1:6))

# unique.matrix / unique.array
m <- matrix(c(1, 2, 1, 3, 4, 3), nrow = 3)
stopifnot(identical(nrow(unique(m)), 2L), identical(nrow(unique.matrix(m)), 2L))

# as.data.frame.* methods
stopifnot(identical(as.data.frame.logical(c(TRUE, FALSE)), data.frame(`c(TRUE, FALSE)` = c(TRUE, FALSE), check.names = FALSE)),
          identical(as.data.frame.ts(ts(1:3)), data.frame(x = ts(1:3))),
          identical(dim.data.frame(df), c(4L, 2L)),
          identical(levels.default(factor(c("a", "b"))), c("a", "b")))

# sys.parents & sys.status
f_inner <- function() sys.parents()
f_outer <- function() f_inner()
p <- f_outer()
stopifnot(is.integer(p), length(p) >= 2L, tail(p, 1L) == length(p) - 1L)
st <- sys.status()
stopifnot(identical(names(st), c("sys.calls", "sys.parents", "sys.frames")))

# Sys.sleep, Sys.glob, readRenviron, readline, isatty, isIncomplete
stopifnot(is.null(Sys.sleep(0)))
d <- tempfile("globdir")
dir.create(d)
writeLines("FOO=bar_from_renv", file.path(d, "a.renv"))
writeLines("hi", file.path(d, "b.txt"))
g <- Sys.glob(file.path(d, "*.txt"))
stopifnot(length(g) == 1L, endsWith(g, "b.txt"))
stopifnot(isTRUE(readRenviron(file.path(d, "a.renv"))),
          identical(Sys.getenv("FOO"), "bar_from_renv"),
          identical(readline("> "), ""),
          identical(isatty(stdin()), FALSE))
unlink(d, recursive = TRUE)

# chooseOpsMethod, .standard_regexps, conflicts, packageNotFoundError, suspendInterrupts, La_version, R_compiled_by
stopifnot(isFALSE(chooseOpsMethod(1, 2, "+", "+", NULL, FALSE)),
          is.list(.standard_regexps()),
          is.character(conflicts()),
          inherits(packageNotFoundError("no_such_pkg", NULL), "packageNotFoundError"),
          identical(suspendInterrupts(42L), 42L),
          identical(allowInterrupts(42L), 42L),
          nzchar(La_version()),
          nzchar(R_compiled_by()),
          inherits(tryCatch(as.qr(1), error = identity), "error"),
          inherits(tryCatch(unix.time(1), error = identity), "defunctError"))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
    }

    #[test]
    fn remaining_base_s3_methods_and_system_internals_match_gnu() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
# Date, POSIX, difftime, ordered, factor, noquote S3 methods
d <- as.Date(c("2025-01-01", "2025-01-03", "2025-01-02"))
stopifnot(inherits(rep(d, 2L), "Date"), length(rep(d, 2L)) == 6L)
sp_d <- split(d, c("a", "b", "a"))
stopifnot(identical(names(sp_d), c("a", "b")), inherits(sp_d$a, "Date"), length(sp_d$a) == 2L)
ct <- as.POSIXct(c("2025-01-02 00:00:00", "2025-01-01 00:00:00"), tz = "UTC")
sp_ct <- split(ct, c("x", "y"))
stopifnot(inherits(sp_ct$x, "POSIXct"), length(sp_ct$x) == 1L)
lt <- as.POSIXlt(ct)
stopifnot(identical(as.POSIXct(sort(lt)), sort(ct)))
stopifnot(is.matrix(as.matrix(lt)))

dt1 <- as.difftime(2, units = "mins")
dt2 <- as.difftime(30, units = "secs")
dt_all <- c(dt1, dt2)
stopifnot(inherits(dt_all, "difftime"), identical(as.numeric(dt_all), c(120, 30)),
          identical(attr(dt_all, "units"), "secs"))
stopifnot(identical(as.numeric(sum(dt1, dt2)), 150),
          identical(as.numeric(min(dt1, dt2)), 30),
          identical(as.numeric(max(dt1, dt2)), 120),
          identical(as.numeric(range(dt1, dt2)), c(30, 120)))

ord <- ordered(c("med", "low", "high"), levels = c("low", "med", "high"))
stopifnot(identical(as.character(min(ord)), "low"),
          identical(as.character(max(ord)), "high"),
          identical(as.character(range(ord)), c("low", "high")))

d2 <- d; length(d2) <- 5L
stopifnot(inherits(d2, "Date"), length(d2) == 5L, is.na(d2[5L]))
f2 <- factor(c("a", "b")); length(f2) <- 4L
stopifnot(is.factor(f2), length(f2) == 4L, is.na(f2[4L]))

nq <- noquote(c("a", "b", "c"))
stopifnot(inherits(nq[1:2], "noquote"), identical(unclass(nq[1:2]), c("a", "b")))
stopifnot(inherits(as.matrix(nq), "noquote"), is.matrix(as.matrix(nq)))

stopifnot(identical(range.default(c(3, 1, 2)), c(1, 3)),
          inherits(as.POSIXct.Date(d[1L]), "POSIXct"),
          inherits(as.POSIXlt.numeric(0, tz = "UTC", origin = "1970-01-01"), "POSIXlt"))

# Time/memory limits, debuggingState, ICU, browser context errors, libcurlVersion
stopifnot(is.null(setTimeLimit()), is.null(setSessionTimeLimit()),
          identical(mem.maxNSize(), Inf), identical(mem.maxVSize(), Inf),
          identical(mem.maxNSize(1024), Inf), identical(mem.maxNSize(), 1024),
          identical(mem.maxNSize(Inf), 1024), identical(mem.maxNSize(), Inf),
          identical(debuggingState(), TRUE),
          identical(debuggingState(FALSE), TRUE),
          identical(debuggingState(), FALSE),
          identical(debuggingState(TRUE), FALSE),
          identical(icuGetCollate(), "ICU not in use"),
          is.null(icuSetCollate()),
          identical(libcurlVersion(), ""),
          identical(tryCatch(browserText(), error = conditionMessage), "no browser context to query"),
          identical(tryCatch(browserCondition(), error = conditionMessage), "no browser context to query"),
          identical(tryCatch(browserSetDebug(), error = conditionMessage), "no browser context to query"))

# parseNamespaceFile & namespaceImportFrom
pkgdir <- tempfile("pkgtest")
dir.create(file.path(pkgdir, "demo"), recursive = TRUE)
writeLines(c("export(foo, bar)", "S3method(print, demo_cls)"), file.path(pkgdir, "demo", "NAMESPACE"))
parsed <- parseNamespaceFile("demo", pkgdir)
stopifnot(identical(parsed$exports, c("foo", "bar")),
          identical(nrow(parsed$S3methods), 1L),
          identical(parsed$S3methods[1L, 1L:2L], c("print", "demo_cls")))
unlink(pkgdir, recursive = TRUE)
e <- new.env(parent = emptyenv())
namespaceImportFrom(e, asNamespace("stats"), "median")
stopifnot(exists("median", envir = e, inherits = FALSE))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
    }

    #[test]
    fn graphics_utils_100pct_and_grid_core_primitives_work_end_to_end() {
        let mut session = Session::new();
        let output = session.eval_full(
            r#"
# graphics::plot and utils::osVersion
stopifnot(is.function(graphics::plot),
          is.character(utils::osVersion), length(utils::osVersion) == 1L, nzchar(utils::osVersion))

# grid core primitives, drawing, units, viewports, and grob trees
library(grid)
stopifnot(identical(unitType(unit(1:2, "inches")), c("inches", "inches")),
          identical(unit.length(unit.c(unit(1, "cm"), unit(2, "inches"))), 2L),
          is.unit(unit.rep(unit(1, "mm"), 3L)),
          is.unit(unit.pmin(unit(1, "inches"), unit(2, "cm"))),
          is.unit(unit.pmax(unit(1, "inches"), unit(2, "cm"))),
          is.unit(unit.psum(unit(1, "inches"), unit(2, "cm"))),
          inherits(arrow(), "arrow"))

tf <- tempfile(fileext = ".svg")
svg(tf, width = 5, height = 5)
grid.newpage()
pushViewport(plotViewport(c(3, 3, 2, 2), name = "plot_vp"))
stopifnot(identical(current.viewport()$name, "plot_vp"),
          identical(explode(current.vpPath()), "plot_vp"))
grid.rect(name = "bg", gp = gpar(col = "black", fill = "white"))
grid.lines(x = c(0.1, 0.5, 0.9), y = c(0.2, 0.8, 0.3), name = "ln", gp = gpar(col = "blue", lwd = 2))
grid.segments(x0 = 0.1, y0 = 0.1, x1 = 0.9, y1 = 0.9, name = "sg", gp = gpar(col = "red"))
grid.polygon(x = c(0.2, 0.4, 0.3), y = c(0.2, 0.2, 0.5), name = "pg", gp = gpar(fill = "green", col = "black"))
grid.points(x = unit(c(0.3, 0.7), "npc"), y = unit(c(0.4, 0.6), "npc"), name = "pt", gp = gpar(col = "purple"))
grid.xaxis(at = c(0, 0.5, 1), name = "xa")
grid.yaxis(at = c(0, 0.5, 1), name = "ya")
grid.abline(intercept = 0.1, slope = 0.5, units = "npc")
grid.grill()
grid.null(name = "nl")
nms <- getNames()
stopifnot("bg" %in% nms, "ln" %in% nms, "sg" %in% nms, "pg" %in% nms, "pt" %in% nms)
stopifnot(inherits(grid.get("ln"), "lines"))
grabbed <- grid.grab()
stopifnot(inherits(grabbed, "gTree"), length(childNames(grabbed)) >= 5L)
popViewport()
dev.off()
svg_text <- paste(readLines(tf), collapse = "\n")
stopifnot(nchar(svg_text) > 200L, grepl("<path", svg_text, fixed = TRUE))
unlink(tf)

# grob trees, frames, vpStack / vpList / vpTree
gt <- gTree(name = "root")
gt <- addGrob(gt, rectGrob(name = "r1"))
gt <- addGrob(gt, linesGrob(name = "l1"))
stopifnot(identical(childNames(gt), c("r1", "l1")))
gt <- setGrob(gt, "r1", circleGrob(name = "c1"))
stopifnot(identical(childNames(gt), c("c1", "l1")))
gt <- removeGrob(gt, "l1")
stopifnot(identical(childNames(gt), "c1"))
fg <- placeGrob(frameGrob(layout = grid.layout(2, 2)), rectGrob(name = "cell"), row = 1, col = 2)
stopifnot(inherits(fg, "frame"), "cell" %in% childNames(fg))
stopifnot(identical(depth(vpStack(viewport(), viewport())), 2L),
          inherits(vpList(viewport(), viewport()), "vpList"),
          inherits(vpTree(viewport(), vpList(viewport())), "vpTree"))
"#,
        );
        assert!(output.error.is_none(), "{}", output.output);
    }
}
