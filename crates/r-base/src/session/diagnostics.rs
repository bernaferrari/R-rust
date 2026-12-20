//! Session error projection, uncaught error composition, traceback publishing,
//! parse-error rendering, and warning block formatting.

use super::Session;
use r_core::env;
use r_core::eval::{EvalError, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::parser::ParseError;

/// Until the host takes the text, it may remain live across traceback
/// construction, boundary collection and finalizers.
pub(super) struct ProjectedError {
    pub(super) text: std::borrow::Cow<'static, str>,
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
pub(super) fn project_signal(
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
pub(super) struct FinalizerErrors {
    pub(super) lines: Vec<ProjectedError>,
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

    pub(super) fn record(&mut self, heap: &mut Heap, count: usize, signal: RSignal) {
        let mut outcome = Err(signal);
        let source = heap.hold_pending_error(&mut outcome);
        if self.denied != 0 || (self.storage.is_none() && self.admit_table(heap, count).is_err()) {
            self.denied += 1;
            return;
        }
        let signal = match outcome {
            Err(signal) => signal,
            Ok(_) => {
                self.denied += 1;
                return;
            }
        };
        let message = project_signal(heap, signal, source);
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

    pub(super) const DENIED: &'static str = "Error in finalizer: memory limit exceeded\n";

    pub(super) fn lines(&self) -> impl Iterator<Item = &str> {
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
pub(super) struct FinalizerDrain {
    pub(super) errors: FinalizerErrors,
    pub(super) warnings: Option<String>,
}

impl Session {
    /// The source signal belongs to this runtime until it is returned
    /// to the host. On denial drop its dynamic text before running cleanup.
    pub(super) fn hold_uncaught(
        &mut self,
        signal: RSignal,
    ) -> (RSignal, Option<r_core::heap::DiagnosticCharge>) {
        let mut outcome = Err(signal);
        let charge = self.heap.hold_pending_error(&mut outcome);
        let signal = match outcome {
            Err(signal) => signal,
            Ok(_) => RSignal::Error(EvalError::Condition("memory limit exceeded".to_string())),
        };
        (signal, charge)
    }

    pub(super) fn compose_uncaught_error(&mut self, signal: &RSignal) -> ProjectedError {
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
    /// Rvsnprintf budget limit before the width measure, invalid bytes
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

    pub(super) fn render_parse_error(&mut self, error: &ParseError) -> ProjectedError {
        let project = |heap: &mut Heap| -> Result<ProjectedError, EvalError> {
            let _source = heap.reserve_diagnostic(error.0.capacity())?;
            let text = r_core::diagnostic::checked_message(heap, ["Error: ", &error.0, "\n"])?;
            let charge = heap.reserve_diagnostic(text.capacity())?;
            let _ = heap.retain_uncaught_error(None, &text);
            Ok(ProjectedError::owned(text, charge))
        };
        project(&mut self.heap).unwrap_or_else(|_| ProjectedError::denied(&mut self.heap))
    }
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
pub(super) fn visit_warning_block(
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
            // as the printing module arranges — replacement characters
            // would destroy the offending input the diagnostic exists to
            // show.
            r_core::diagnostic::escape_diagnostic_bytes(bytes)
        }
        // Control-flow signals reaching top level are evaluator bugs in
        // disguise; surface them readably rather than panicking.
        other => format!("{other:?}"),
    }
}
