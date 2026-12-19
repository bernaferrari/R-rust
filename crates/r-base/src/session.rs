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
mod tests;
