use super::super::*;
use super::handlers::{signal_classes_at, signal_with_muffle};
use super::stop_message::{is_condition, stop_error_signal};
use r_core::apply::build_restart_object;

/// Fire the calling handlers registered for a condition class — the
/// condition object carries the message and the class chain exactly as
/// GNU's simpleWarning/simpleMessage records.
/// GNU's warning() default-action semantics in one place: the signal is
/// guarded by a muffleWarning restart, class-inherited calling handlers
/// fire first, and an un-muffled warning escalates to an error when
/// options(warn) >= 2, defers into the pending buffer otherwise — exactly
/// as GNU's end-of-task warning collection.
pub fn signal_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    signal_warning_conditional_newline(heap, interner, text, caller_env, false)
}

/// Attribute this warning to its primitive invocation. A handler may
/// emit its own warnings, each with an independent call.
pub fn signal_warning_with_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
    call: ValueId,
) -> Result<(), RSignal> {
    signal_warning_control(
        heap,
        interner,
        text,
        caller_env,
        WarningControls {
            condition_newline: false,
            immediate: false,
            no_break: false,
            call: if call == ValueId::NIL {
                WarningCall::Context
            } else {
                WarningCall::Explicit(call)
            },
        },
    )
}

/// The newline-flagged variant exactly as GNU's two-level scheme arranges —
/// mathlib warnings carry the trailing newline inside the condition while
/// R-level warning() messages never do.
pub fn signal_warning_conditional_newline(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
    condition_newline: bool,
) -> Result<(), RSignal> {
    signal_warning_control(
        heap,
        interner,
        text,
        caller_env,
        WarningControls {
            condition_newline,
            immediate: false,
            no_break: false,
            call: WarningCall::Context,
        },
    )
}

/// R helpers which explicitly request warning(..., call. = FALSE).
pub(in crate::primitives) fn signal_warning_without_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    signal_warning_control(
        heap,
        interner,
        text,
        caller_env,
        WarningControls {
            condition_newline: false,
            immediate: false,
            no_break: false,
            call: WarningCall::Suppressed,
        },
    )
}

#[derive(Clone, Copy)]
enum WarningCall {
    Context,
    Explicit(ValueId),
    Suppressed,
}

/// warning()'s complete default-action controls exactly as GNU's
/// call./immediate./noBreaks. controls arrange. Internally generated
/// warnings use immediate.=FALSE and call.=TRUE; the R-level primitive
/// passes the user's flags through this one default-action funnel.
#[derive(Clone, Copy)]
struct WarningControls {
    condition_newline: bool,
    immediate: bool,
    no_break: bool,
    call: WarningCall,
}

fn signal_warning_control(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
    controls: WarningControls,
) -> Result<(), RSignal> {
    signal_warning_bytes(heap, interner, text.as_bytes(), caller_env, controls)
}

// GNU's signal and converted-error buffers hold at most BUFSIZE - 2 bytes.
// warning.length is a separate limit, applied after calling handlers run.
const WARNING_BUFFER: usize = 8190;

fn warning_buffer(heap: &Heap, size: usize) -> Result<Vec<u8>, EvalError> {
    heap.check_allocation(size, 1)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(out.capacity(), 1)?;
    Ok(out)
}

fn warning_join(heap: &Heap, parts: &[&[u8]]) -> Result<Vec<u8>, EvalError> {
    let size = parts.iter().fold(0usize, |n, s| n.saturating_add(s.len()));
    let mut out = warning_buffer(heap, size)?;
    for part in parts {
        out.extend_from_slice(part);
    }
    Ok(out)
}

pub(in crate::primitives) fn warning_deparse1s(
    heap: &Heap,
    interner: &SymbolInterner,
    call: ValueId,
) -> Result<String, EvalError> {
    let mut text = r_core::print::try_deparse_with_control(
        heap,
        interner,
        call,
        // GNU warning calls print the value of a forced promise without
        // structure() wrappers for its class, dimensions or levels.
        r_core::print::DEFAULT_DEPARSE_OPTS & !r_core::print::SHOWATTRIBUTES,
    )?;
    if let Some(end) = text.find('\n') {
        text.truncate(end);
    }
    Ok(text)
}

/// GNU vwarningcall_dflt's warn=1 rendering exactly: no call prints
/// `Warning: msg`; an attributed call prints `Warning in <call> : msg`,
/// breaking onto the two-space continuation line when the first message
/// line cannot fit in LONGWARN unless noBreaks. suppresses the break.
fn emit_immediate_warning(
    heap: &mut Heap,
    interner: &SymbolInterner,
    text: &[u8],
    call: ValueId,
    no_break: bool,
) -> Result<(), EvalError> {
    const LONGWARN: usize = 75;
    let out = if call == ValueId::NIL || matches!(heap.object(call), Some(RObject::Nil) | None) {
        warning_join(heap, &[b"Warning: ", text, b"\n"])?
    } else {
        let dcall = warning_deparse1s(heap, interner, call)?;
        let _call = heap.reserve_diagnostic(dcall.capacity())?;
        let first_line_width = text.iter().position(|&b| b == b'\n').unwrap_or(text.len());
        let fits = 18
            + r_core::diagnostic::gnu_diagnostic_width(dcall.as_bytes())
            + r_core::diagnostic::gnu_diagnostic_width(&text[..first_line_width])
            <= LONGWARN as i64;
        let sep = if !no_break && !fits { " :\n  " } else { " : " };
        warning_join(
            heap,
            &[
                b"Warning in ",
                dcall.as_bytes(),
                sep.as_bytes(),
                text,
                b"\n",
            ],
        )?
    };
    let _render = heap.reserve_diagnostic(out.capacity())?;
    if let Ok(valid) = std::str::from_utf8(&out) {
        heap.io.emit_message(valid);
    } else {
        heap.io.emit_message_bytes(&out);
    }
    Ok(())
}

fn signal_warning_bytes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &[u8],
    caller_env: ValueId,
    controls: WarningControls,
) -> Result<(), RSignal> {
    // The call is settled once at emission exactly as warningcall's `call`
    // argument: primitive/mathlib warnings carry their explicit invocation,
    // warning(call.=FALSE) deliberately carries NULL, and otherwise the
    // innermost function frame (or the transparent handler form's GNU
    // implementation frame) answers.
    let call = match controls.call {
        WarningCall::Context => r_core::apply::condition_call(heap, interner),
        WarningCall::Explicit(call) => call,
        WarningCall::Suppressed => ValueId::NIL,
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(call);
    let text = heap
        .io
        .native_encoding
        .printf_prefix(text, WARNING_BUFFER + 1);
    if r_core::apply::has_condition_handlers(heap) {
        let with_newline;
        let _message;
        let message = if controls.condition_newline {
            with_newline = warning_join(heap, &[text, b"\n"])?;
            _message = heap.reserve_diagnostic(with_newline.capacity())?;
            with_newline.as_slice()
        } else {
            text
        };
        let condition = r_core::apply::make_condition_bytes(
            heap,
            interner,
            message,
            call,
            &["simpleWarning", "warning", "condition"],
            None,
        )?;
        if signal_with_muffle(heap, interner, condition, caller_env, "muffleWarning")? {
            return Ok(());
        }
    }
    if heap.conditions.warn_suppressed {
        return Ok(());
    }
    warning_default(heap, interner, text, caller_env, controls, call)
}

// Both the simple and explicit condition paths settle and root the call
// before user code runs. Translation happens only after an explicit
// condition has had a chance to be muffled.
fn warning_default(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &[u8],
    caller_env: ValueId,
    controls: WarningControls,
    call: ValueId,
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    // The hook replaces the default action after handlers have had an
    // opportunity to muffle. It can clear itself, collect, and signal a
    // nested warning with a new policy. Keep its expression alive throughout.
    if let Some(hook) = lookup_option(heap, interner, "warning.expression")
        && hook != ValueId::NIL
    {
        roots.protect(hook);
        let visible = heap.eval.visible;
        let result = eval(heap, interner, hook, caller_env);
        heap.eval.visible = visible;
        return result.map(|_| ());
    }
    let mut warn_level = lookup_option(heap, interner, "warn")
        .and_then(|v| first_real(heap, v).ok())
        .unwrap_or(0.0);
    if warn_level.is_nan() {
        warn_level = 0.0;
    }
    warn_level = warn_level.trunc();
    if warn_level <= 0.0 && controls.immediate {
        warn_level = 1.0;
    }
    if warn_level < 0.0
        || (warn_level == 0.0 && heap.conditions.pending_warnings.len() >= heap.warning_limit())
    {
        return Ok(());
    }
    let limit = lookup_option(heap, interner, "warning.length")
        .and_then(|v| first_real(heap, v).ok())
        .unwrap_or(1000.0) as usize;
    let truncated;
    let _truncated;
    let text = if text.len() > limit {
        truncated = warning_join(
            heap,
            &[
                heap.io.native_encoding.printf_prefix(text, limit + 1),
                b" [... truncated]",
            ],
        )?;
        _truncated = heap.reserve_diagnostic(truncated.capacity())?;
        truncated.as_slice()
    } else {
        text
    };
    if warn_level >= 2.0 {
        const PREFIX: &[u8] = b"(converted from warning) ";
        let error = warning_join(
            heap,
            &[
                PREFIX,
                heap.io
                    .native_encoding
                    .diagnostic_tail(&text[..text.len().min(WARNING_BUFFER - PREFIX.len())]),
            ],
        )?;
        // GNU's escalation happens in the warning default action at emission
        // time. errorcall receives the warning's settled call, so a caught or
        // uncaught error is not re-attributed to the warning primitive that
        // happened to surface it.
        heap.conditions.error_call =
            if call == ValueId::NIL || matches!(heap.object(call), Some(RObject::Nil) | None) {
                ValueId::NO_CALL
            } else {
                call
            };
        return Err(stop_error_signal(error).into());
    }
    // A replacement setter has an already evaluated RHS promise. Use its
    // cached value for diagnostics only. Handlers and substitute() still
    // see the original call and expression.
    let setter = super::super::subassign::setter_diagnostic(heap, call);
    let call = setter.map_or(call, |(_, display)| display);
    if warn_level >= 1.0 {
        emit_immediate_warning(heap, interner, text, call, controls.no_break)?;
    } else {
        let attribution =
            if call == ValueId::NIL || matches!(heap.object(call), Some(RObject::Nil) | None) {
                None
            } else {
                Some(warning_deparse1s(heap, interner, call)?)
            };
        let _call = heap.reserve_diagnostic(attribution.as_ref().map_or(0, String::capacity))?;
        let before = heap.conditions.warnings_queued;
        heap.defer_warning_bytes((warning_join(heap, &[text])?, attribution));
        // A full warning queue discards this entry. Its predecessor may
        // belong to a handler or a completely different replacement.
        if heap.conditions.warnings_queued != before
            && let Some((head, _)) = setter
        {
            heap.conditions
                .setter_warnings
                .push((heap.conditions.warnings_queued, head));
        }
    }
    Ok(())
}

/// The call GNU's `.Deprecated` receives through `sys.call(sys.parent())`.
/// Native fast paths stand in for their R-level wrapper activation, so the
/// primitive invocation itself is the wrapper call; a direct unit-test lane
/// without primitive dispatch falls back to the innermost visible context.
fn deprecated_condition_call(heap: &Heap) -> ValueId {
    let primitive_call = heap.eval.primitive_call;
    if matches!(heap.object(primitive_call), Some(RObject::Language { .. })) {
        primitive_call
    } else {
        heap.eval
            .contexts
            .last()
            .map(|ctx| ctx.call)
            .unwrap_or(ValueId::NIL)
    }
}

/// GNU's .Deprecated discipline: the deprecation warning signals through
/// the calling-handler chain carrying deprecatedWarning in its class
/// vector before warning and condition, the muffleWarning restart armed
/// exactly as simple warnings arrange.
pub fn signal_deprecated_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let warning_call = deprecated_condition_call(heap);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(warning_call);
    let id = heap.conditions.next_restart_id.max(1);
    heap.conditions.next_restart_id = id + 1;
    let object = build_restart_object(heap, interner, "muffleWarning", ValueId::NIL);
    let depth = heap.conditions.restart_stack.len();
    heap.conditions
        .restart_stack
        .push(r_core::heap::RestartEntry {
            id,
            handler: ValueId::NIL,
            object,
        });
    let fired = signal_classes_at(
        heap,
        interner,
        &["deprecatedWarning", "warning", "condition"],
        text,
        caller_env,
        false,
        warning_call,
    );
    heap.conditions.restart_stack.truncate(depth);
    match fired {
        Err(RSignal::RestartInvoke { id: invoked, .. }) if invoked == id => return Ok(()),
        Err(other) => return Err(other),
        Ok(()) => {}
    }
    if heap.conditions.warn_suppressed {
        return Ok(());
    }
    let attribution = if warning_call == ValueId::NIL {
        None
    } else {
        Some(warning_deparse1s(heap, interner, warning_call)?)
    };
    let _call = heap.reserve_diagnostic(attribution.as_ref().map_or(0, String::capacity))?;
    heap.defer_warning_bytes((warning_join(heap, &[text.as_bytes()])?, attribution));
    Ok(())
}

pub(in crate::primitives) fn suppress_warnings_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Warnings raised inside are dropped rather than buffered —
    // save/restore keeps the flag exact across reentry.
    let raw = raw_args(heap, args);
    let prior = heap.conditions.warn_suppressed;
    heap.conditions.warn_suppressed = true;
    let mut result = Ok(ValueId::NIL);
    for expr in &raw {
        result = eval(heap, interner, *expr, caller_env);
        if result.is_err() {
            break;
        }
    }
    heap.conditions.warn_suppressed = prior;
    result
}

// .makeMessage returns the full paste result, while do_warning translates
// only the signal to native bytes. Character marks and undecodable native
// bytes must survive both steps. Two passes avoid cloning each argument.
fn warning_message(
    heap: &Heap,
    names: &SymbolInterner,
    args: &[(ValueId, ValueId)],
) -> Result<(Vec<u8>, r_core::intern::EncMark), EvalError> {
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let native = heap.io.native_encoding;
    let pieces = || {
        args.iter()
            .filter_map(|&(v, _)| {
                if v == ValueId::MISSING {
                    return None;
                }
                match heap.object(v) {
                    Some(RObject::String(items)) => Some(items.as_slice()),
                    _ => None,
                }
            })
            .flatten()
            .copied()
    };
    let utf8 = pieces().any(|id| names.enc_mark(id) == EncMark::Utf8);
    let known = utf8
        || native == NativeEncoding::Utf8
            && pieces().any(|id| names.enc_mark(id) == EncMark::Latin1);
    let visit = |write: &mut dyn FnMut(&[u8])| -> Result<(), EvalError> {
        for id in pieces() {
            let bytes = names.string_bytes(id);
            let mark = names.enc_mark(id);
            if bytes == b"\0NA" {
                write(b"NA");
            } else if utf8 && mark == EncMark::Unknown && native == NativeEncoding::Ascii {
                strings::visit_ascii_as_utf8(bytes, |chunk| {
                    write(chunk);
                    true
                });
            } else {
                let (source, target) = match (utf8, native, mark) {
                    (true, _, EncMark::Utf8) => (mark, NativeEncoding::Utf8),
                    (true, NativeEncoding::Latin1, EncMark::Unknown) => {
                        (EncMark::Latin1, NativeEncoding::Utf8)
                    }
                    _ => (mark, native),
                };
                r_core::locale::visit_native_bytes(bytes, source, target, |chunk| {
                    write(chunk);
                    true
                })
                .map_err(EvalError::TypeError)?;
            }
        }
        Ok(())
    };
    let mut size = 0usize;
    visit(&mut |piece| size = size.saturating_add(piece.len()))?;
    if size > i32::MAX as usize {
        return Err(EvalError::TypeError("result would exceed 2^31-1 bytes"));
    }
    let mut message = warning_buffer(heap, size)?;
    visit(&mut |piece| message.extend_from_slice(piece))?;
    let mark = if known && !message.is_ascii() {
        EncMark::Utf8
    } else {
        EncMark::Unknown
    };
    Ok((message, mark))
}

// A C-locale translation can expand each UTF-8 scalar. Only the vsignalWarning
// prefix plus one byte of overflow information can affect the condition.
fn native_warning_prefix(
    heap: &Heap,
    bytes: &[u8],
    mark: r_core::intern::EncMark,
) -> Result<Vec<u8>, EvalError> {
    let visit = |write: &mut dyn FnMut(&[u8])| {
        let mut remaining = WARNING_BUFFER + 1;
        r_core::locale::visit_native_bytes(bytes, mark, heap.io.native_encoding, |chunk| {
            let take = chunk.len().min(remaining);
            write(&chunk[..take]);
            remaining -= take;
            remaining != 0
        })
        .map_err(EvalError::TypeError)
    };
    let mut size = 0;
    visit(&mut |chunk| size += chunk.len())?;
    let mut out = warning_buffer(heap, size)?;
    visit(&mut |chunk| out.extend_from_slice(chunk))?;
    Ok(out)
}

pub(in crate::primitives) fn warning_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Transparent-extent rooting exactly as the core forms arrange:
    // dots splicing can rebuild the operand pairlist into nodes no
    // rooted expression reaches, and argument evaluation plus the
    // signaling extent are user-code windows.
    let warning_roots = heap.eval.eval_roots.frame();
    warning_roots.protect(args);
    warning_roots.protect(caller_env);
    let mut raw = raw_args_tagged(heap, args);
    let single = raw.len() == 1;
    let mut call_enabled = true;
    let mut immediate = false;
    let mut no_break = false;
    for (expr, tag_id) in &mut raw {
        let evaluated = warning_roots.protect(eval(heap, interner, *expr, caller_env)?);
        let v = warning_roots.protect(force_if_promise(heap, interner, evaluated)?);
        *expr = ValueId::MISSING;
        if single && is_condition(heap, interner, v) {
            let result = stats_native::named_list_element(heap, interner, v, "message")
                .unwrap_or(ValueId::NIL);
            warning_roots.protect(result);
            let call = warning_roots.protect(
                stats_native::named_list_element(heap, interner, v, "call").unwrap_or(ValueId::NIL),
            );
            let muffled = r_core::apply::has_condition_handlers(heap)
                && signal_with_muffle(heap, interner, v, caller_env, "muffleWarning")?;
            if !muffled && !heap.conditions.warn_suppressed {
                let (text, mark) = match heap.object(result) {
                    Some(RObject::String(items)) if !items.is_empty() => {
                        let id = items[0];
                        (interner.string_bytes(id), interner.enc_mark(id))
                    }
                    _ => (&[][..], r_core::intern::EncMark::Unknown),
                };
                let text = if text == b"\0NA" {
                    b"NA".as_slice()
                } else {
                    text
                };
                let message = native_warning_prefix(heap, text, mark)?;
                let _message = heap.reserve_diagnostic(message.capacity())?;
                warning_default(
                    heap,
                    interner,
                    &message,
                    caller_env,
                    WarningControls {
                        condition_newline: false,
                        immediate: false,
                        no_break: false,
                        call: WarningCall::Explicit(call),
                    },
                    call,
                )?;
            }
            heap.eval.visible = false;
            return Ok(result);
        }
        // warning is an ordinary R closure in GNU — call./immediate./noBreaks./domain
        // are formals, never message text — while every remaining dot concatenates
        // paste0-style into the warning message.
        let tag = pairlist_tag_text(heap, interner, *tag_id);
        if tag == "call." {
            call_enabled = gnu_boolean_scalar(heap, interner, v)?;
            continue;
        }
        if tag == "immediate." {
            immediate = gnu_boolean_scalar(heap, interner, v)?;
            continue;
        }
        if tag == "noBreaks." {
            no_break = gnu_boolean_scalar(heap, interner, v)?;
            continue;
        }
        if tag == "domain" {
            continue;
        }
        if v != ValueId::NIL {
            *expr = if matches!(heap.object(v), Some(RObject::String(_))) {
                v
            } else {
                warning_roots.protect(coercion::coerce_character(heap, interner, v)?)
            };
        }
    }
    let (message, mark) = warning_message(heap, interner, &raw)?;
    let _pending = heap.reserve_diagnostic(message.capacity())?;
    let translated;
    let _translation;
    let native = if mark == r_core::intern::EncMark::Utf8
        && heap.io.native_encoding != r_core::locale::NativeEncoding::Utf8
    {
        translated = native_warning_prefix(heap, &message, mark)?;
        _translation = heap.reserve_diagnostic(translated.capacity())?;
        translated.as_slice()
    } else {
        message.as_slice()
    };
    signal_warning_bytes(
        heap,
        interner,
        native,
        caller_env,
        WarningControls {
            condition_newline: false,
            immediate,
            no_break,
            call: if call_enabled {
                WarningCall::Context
            } else {
                WarningCall::Suppressed
            },
        },
    )?;
    heap.eval.visible = false;
    // GNU's do_warning returns the message string itself — the
    // invisibility keeping it silent at top level exactly as
    // `v <- warning("w")` binding "w" arranges.
    let interned = interner.intern_bytes_marked_checked(heap, &message, mark, 0)?;
    heap.check_allocation(1, 8)?;
    Ok(heap.alloc(RObject::String(vec![interned])))
}
