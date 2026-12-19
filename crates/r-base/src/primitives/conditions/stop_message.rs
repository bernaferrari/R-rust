use super::super::*;
use super::handlers::{signal_simple_message_text, signal_with_muffle};
use super::warnings::signal_warning;

pub(in crate::primitives) fn message_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let msg_call = heap.eval.primitive_call;
    let srcref = heap.eval.current_srcref;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(srcref);
    roots.protect(args);
    roots.protect(caller_env);
    roots.protect(msg_call);
    // After ... only exact names match. Delay the controls until the
    // message arguments have been forced, as in base::.makeMessage.
    let mut domain = None;
    let mut append_lf = None;
    let mut dots = Vec::new();
    for (expr, tag) in raw_args_tagged(heap, args) {
        let name = pairlist_tag_text(heap, interner, tag);
        let slot = match name.as_str() {
            "domain" => &mut domain,
            "appendLF" => &mut append_lf,
            _ => {
                dots.push(expr);
                continue;
            }
        };
        if slot.replace(expr).is_some() {
            return Err(EvalError::Condition(format!(
                "formal argument \"{name}\" matched by multiple actual arguments"
            ))
            .into());
        }
    }
    let mut text = String::new();
    for &expr in &dots {
        let evaluated = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        roots.protect(value);
        if dots.len() == 1 && is_condition(heap, interner, value) {
            if domain.is_some() || append_lf.is_some() {
                signal_warning(
                    heap,
                    interner,
                    "additional arguments ignored in message()",
                    caller_env,
                )?;
            }
            let muffled = r_core::apply::has_condition_handlers(heap)
                && signal_with_muffle(heap, interner, value, caller_env, "muffleMessage")?;
            if !muffled && heap.conditions.message_suppressed == 0 {
                let body = condition_text(heap, interner, value);
                heap.io.emit_message(&body);
            }
            heap.eval.visible = false;
            return Ok(ValueId::NIL);
        }
        if value != ValueId::NIL {
            let strings = crate::primitives::coercion::coerce_character(heap, interner, value)?;
            for piece in string_vec(heap, interner, strings) {
                text.push_str(if piece == "\0NA" { "NA" } else { &piece });
            }
        }
    }
    if !dots.is_empty()
        && let Some(expr) = domain
    {
        let value = eval(heap, interner, expr, caller_env)?;
        force_if_promise(heap, interner, value)?;
    }
    let newline = if let Some(expr) = append_lf {
        let value = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        gnu_boolean_scalar(heap, interner, value)?
    } else {
        true
    };
    if newline {
        text.push('\n');
    }
    // GNU message.R uses sys.call(). Its shallow copy carries the
    // caller's source location, leaving the parsed expression untouched.
    let msg_call = if srcref != ValueId::NIL
        && matches!(heap.object(msg_call), Some(RObject::Language { .. }))
        && r_core::apply::has_condition_handlers(heap)
    {
        let call = copy_with_attrib(heap, interner, msg_call, "srcref", srcref)?;
        roots.protect(call);
        call
    } else {
        msg_call
    };
    signal_simple_message_text(heap, interner, &text, caller_env, Some(msg_call))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn condition_message_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // The condition object is a list with a message element —
    // extraction mirrors dollar access exactly.
    match heap.object(operands[0]) {
        Some(RObject::List(items)) => {
            let message_pos = get_attrib(heap, interner, operands[0], "names").and_then(|id| {
                match heap.object(id) {
                    Some(RObject::String(entries)) => entries
                        .iter()
                        .position(|e| interner.string_text(*e) == "message"),
                    _ => None,
                }
            });
            match message_pos {
                Some(pos) if pos < items.len() => Ok(items[pos]),
                _ => Ok(heap.alloc(RObject::String(vec![interner.intern_string("")]))),
            }
        }
        _ => Err(EvalError::TypeError("conditionMessage requires a condition").into()),
    }
}

pub(super) fn is_condition(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    get_attrib(heap, names, value, "class")
        .is_some_and(|id| matches!(heap.object(id), Some(RObject::String(classes)) if classes.iter().any(|&class| names.string_text(class) == "condition")))
}

fn condition_text(heap: &Heap, names: &SymbolInterner, value: ValueId) -> String {
    stats_native::named_list_element(heap, names, value, "message")
        .and_then(|v| string_operand(heap, names, v))
        .unwrap_or_default()
}

// Exiting handlers receive the existing condition object. Preserve its
// original message ID across calling handlers and GC, then copy the bytes
// only if the signal must continue unwinding as an owned EvalError.
pub(super) fn stop_condition(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> EvalResult {
    let message = stats_native::named_list_element(heap, names, value, "message").and_then(|v| {
        match heap.object(v) {
            Some(RObject::String(vals)) => vals.first().copied(),
            _ => None,
        }
    });
    // GNU stop(condition) attributes the condition's own call, including
    // the deliberately call-less NULL case.
    match stats_native::named_list_element(heap, names, value, "call") {
        Some(call)
            if call != ValueId::NIL && !matches!(heap.object(call), Some(RObject::Nil) | None) =>
        {
            r_core::eval::set_error_call(heap, names, call);
        }
        _ => heap.conditions.error_call = ValueId::NO_CALL,
    }
    r_core::apply::signal_condition(heap, names, value, env)?;
    heap.conditions.error_signaled = true;
    let source = message.map(|id| names.string_bytes(id)).unwrap_or_default();
    heap.check_allocation(source.len(), 1)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(source.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(bytes.capacity(), 1)?;
    bytes.extend_from_slice(source);
    Err(stop_error_signal(bytes).into())
}

/// GNU's error-object channel exactly: valid UTF-8 messages ride the text
/// variant exactly as before, while bytes that are not valid UTF-8 own
/// the byte-carrying variant so the boundary rendering escapes them
/// explicitly rather than flattening through replacement characters.
pub(super) fn stop_error_signal(bytes: Vec<u8>) -> EvalError {
    match String::from_utf8(bytes) {
        Ok(text) => EvalError::Condition(text),
        Err(error) => EvalError::ByteCondition(error.into_bytes()),
    }
}

pub(in crate::primitives) fn stop_builtin(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
    internal: bool,
) -> EvalResult {
    let mut show_call = true;
    let roots = heap.eval.eval_roots.frame();
    let mut args = raw_args_tagged(heap, args);
    let mut domain = None;
    for (i, (expr, tag)) in args.iter_mut().enumerate() {
        let tag = pairlist_tag_text(heap, names, *tag);
        if tag == "domain" {
            domain = Some(*expr);
            *expr = ValueId::MISSING;
            continue;
        }
        let value = eval(heap, names, *expr, env)?;
        if (internal && i == 0) || tag == "call." {
            show_call = gnu_boolean_scalar(heap, names, value)?;
            *expr = ValueId::MISSING;
            continue;
        }
        if is_condition(heap, names, value) {
            return stop_condition(heap, names, value, env);
        }
        *expr = roots.protect(coercion::coerce_character(heap, names, value)?);
    }
    // GNU .makeMessage coerces each argument before checking the domain.
    // With domain = NA it skips gettext(unlist(args)), so each vector
    // remains one list element when the pieces are pasted together.
    let keep_vectors = if let Some(expr) = domain {
        let domain = eval(heap, names, expr, env)?;
        types::element_is_na(heap, names, domain, 0)
    } else {
        false
    };
    if keep_vectors {
        for (value, _) in &mut args {
            if *value != ValueId::MISSING && vector_length(heap, *value) != Some(1) {
                let list = roots.protect(heap.alloc(RObject::List(vec![*value])));
                *value = roots.protect(coercion::coerce_character(heap, names, list)?);
            }
        }
    }
    // paste() promotes the entire row when any element is marked UTF-8.
    // In a C locale this substitutes unrepresentable native bytes before
    // do_stop converts the joined message back to the native encoding.
    use r_core::intern::EncMark;
    let promote_ascii = heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii
        && args.iter().any(|&(value, _)| value != ValueId::MISSING &&
            matches!(heap.object(value), Some(RObject::String(parts)) if parts.iter().any(|&id| names.enc_mark(id) == EncMark::Utf8)));
    // GNU do_stop leaves 8190 payload bytes. Measure and copy the same
    // bounded prefix, plus one byte to detect overflow across arguments.
    // No message buffer is live while coercion may re-enter R.
    let visit = |write: &mut dyn FnMut(&[u8])| -> Result<(), EvalError> {
        let mut remaining = 8191;
        for &(value, _) in &args {
            if value == ValueId::MISSING {
                continue;
            }
            if let Some(RObject::String(parts)) = heap.object(value) {
                for &part in parts {
                    let bytes = names.string_bytes(part);
                    let bytes = if bytes == b"\0NA" {
                        b"NA".as_slice()
                    } else {
                        bytes
                    };
                    let emit = |chunk: &[u8]| {
                        let take = chunk.len().min(remaining);
                        write(&chunk[..take]);
                        remaining -= take;
                        remaining != 0
                    };
                    let mark = names.enc_mark(part);
                    if promote_ascii && mark == EncMark::Unknown {
                        strings::visit_ascii_as_utf8(bytes, emit);
                    } else {
                        r_core::locale::visit_native_bytes(
                            bytes,
                            mark,
                            heap.io.native_encoding,
                            emit,
                        )
                        .map_err(EvalError::TypeError)?;
                    }
                    if remaining == 0 {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    };
    let mut len = 0;
    visit(&mut |bytes| len += bytes.len())?;
    heap.check_allocation(len, 1)?;
    let mut text_bytes = Vec::new();
    text_bytes
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(text_bytes.capacity(), 1)?;
    visit(&mut |bytes| text_bytes.extend_from_slice(bytes))?;
    if text_bytes.len() > 8190 {
        text_bytes.truncate(
            heap.io
                .native_encoding
                .diagnostic_tail(&text_bytes[..8190])
                .len(),
        );
    }
    let _pending = heap.reserve_diagnostic(text_bytes.capacity())?;
    heap.retain_error_message(&text_bytes)?;
    // GNU's do_stop attribution exactly: the condition carries the
    // innermost closure's call when call. affirms, the deliberately
    // call-less NO_CALL when denied — and no closure frames existing at
    // all settles the same call-less rendering exactly as stop() at the
    // top level arranges. The settlement precedes the unwind so the
    // frame scan never re-attributes the user's own condition.
    if heap.conditions.error_call == ValueId::NIL {
        let scanned = if show_call {
            r_core::apply::condition_call(heap, names)
        } else {
            ValueId::NIL
        };
        // GNU stop is a closure: its call belongs to .Traceback even
        // when call.=FALSE suppresses the diagnostic call. Our direct
        // primitive has no closure context, so supply that frame here.
        let call = if scanned == ValueId::NIL {
            ValueId::NO_CALL
        } else {
            scanned
        };
        let frame = if internal {
            None
        } else {
            r_core::eval::TraceFrame::from_call(
                heap,
                names,
                heap.eval.primitive_call,
                heap.eval.current_srcref,
            )
        };
        r_core::eval::set_error_call_with_frames(heap, names, call, frame.as_slice());
    }
    if r_core::apply::has_condition_handlers(heap) {
        let call = if show_call {
            r_core::apply::condition_call(heap, names)
        } else {
            ValueId::NIL
        };
        let condition = r_core::apply::make_condition_bytes(
            heap,
            names,
            &text_bytes,
            call,
            &["simpleError", "error", "condition"],
            None,
        )?;
        r_core::apply::signal_condition(heap, names, condition, env)?;
        heap.conditions.error_signaled = true;
    }
    Err(stop_error_signal(text_bytes).into())
}
