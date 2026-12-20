//! Top-level script parsing and evaluation loops (`eval_script`, `eval_value`,
//! `eval_to_streams`, `eval_full`, and `eval_full_bytes`).

use super::Session;
use super::diagnostics::{
    ProjectedError, SessionError, format_warning_block, project_signal, save_last_warning,
};
use super::maintenance::{FullEval, append_capture_to_full};
use r_core::eval::{EvalError, RSignal, eval};
use r_core::id::ValueId;
use r_core::object::RObject;
use r_core::parser::{ParseError, parse_native_expressions};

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

impl Session {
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

    /// evaluate in order against the shared global environment, visible
    /// results auto-print, and deferred warnings flush after each
    /// expression's output. The first error aborts the remaining script.
    /// Returns the accumulated standard output.
    pub fn eval_script(&mut self, source: &str) -> Result<String, SessionError> {
        self.heap.io.output_bytes_emitted = 0;
        self.heap.io.output_capture_truncated = false;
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
                let block = format_warning_block(&pending, self.heap.warning_limit());
                self.heap.emit(&block);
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
        self.heap.io.output_bytes_emitted = 0;
        self.heap.io.output_capture_truncated = false;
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
        self.heap.io.set_track_message_ranges(true);
        let full = self.eval_full(source);
        self.heap.io.set_track_message_ranges(false);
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
            stderr_ranges: self.heap.io.tracking_message_ranges().then(Vec::new),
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
            stderr_ranges: self.heap.io.tracking_message_ranges().then(Vec::new),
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
