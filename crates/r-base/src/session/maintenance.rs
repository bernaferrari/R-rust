//! Statement-boundary GC, finalizer draining, console output capture,
//! `FullEval` stream assembly, task callbacks, and auto-printing.

use super::Session;
use super::diagnostics::{
    FinalizerDrain, FinalizerErrors, format_warning_block, save_last_warning, visit_warning_block,
};
use r_core::eval::{EvalError, RSignal, eval};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::object::RObject;

impl Session {
    /// Boundary maintenance after one top-level expression — the safe
    /// point where no evaluator locals exist, so the root set is exactly
    /// the session's reachable state. Collection runs when pressured or
    /// whenever admission caps are configured; the sticky budget flags
    /// then decide whether the expression answered over budget. The
    /// flags clear here so one transgression poisons exactly one
    /// expression, never the session.
    pub(super) fn boundary_maintenance(
        &mut self,
        value: ValueId,
        pending: &[ValueId],
    ) -> Result<(), String> {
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
    pub(super) fn drain_finalizers_into_output(&mut self) {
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
    pub(super) fn take_output_capture(&mut self) -> OutputCapture {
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
    pub(super) fn drain_finalizers_into_full(&mut self, full: &mut FullEval) {
        let drain = self.drain_pending_finalizers(None);
        append_capture_to_full(full, self.take_output_capture());
        for line in drain.errors.lines() {
            full.append_diagnostic(line, &mut self.heap.io);
        }
        if let Some(warnings) = drain.warnings {
            full.append_diagnostic(&warnings, &mut self.heap.io);
        }
    }

    pub(super) fn run_task_callbacks(
        &mut self,
        expr: ValueId,
        value: ValueId,
        ok: bool,
        visible: bool,
    ) {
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
    pub(super) fn auto_print_value(&mut self, value: ValueId) -> Result<(), RSignal> {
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
                r_core::print::KEEPINTEGER
                    | r_core::print::KEEPNA
                    | r_core::print::NICE_NAMES
                    | r_core::print::USESOURCE,
            );
            self.heap.emit(&text);
            self.heap.emit("\n");
            return Ok(());
        }
        // GNU's PrintObjectS4: when an S4 object is auto-printed and methods
        // dispatch is active, invoke methods::show(value) rather than base::print.
        if self.heap.get(value).is_some_and(|slot| slot.flags.s4())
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
        // PrintObjectS3's mask arrangement lives in the printing module so
        // every auto-printing host uses the same base-generic invocation.
        crate::primitives::printing::print_value_through_base_print(
            &mut self.heap,
            &mut self.interner,
            value,
            self.global_env,
        )?;
        Ok(())
    }
}

pub(super) struct OutputCapture {
    pub(super) stdout: String,
    stdout_bytes: Vec<u8>,
    messages: String,
    transcript: String,
    transcript_bytes: Vec<u8>,
    message_ranges: Vec<std::ops::Range<usize>>,
}

pub(super) fn append_capture_to_full(full: &mut FullEval, capture: OutputCapture) {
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
    pub(super) fn append_warnings(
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

    pub(super) fn append_diagnostic(&mut self, text: &str, io: &mut r_core::heap::IoState) {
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
    pub(super) stderr_ranges: Option<Vec<std::ops::Range<usize>>>,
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
