use super::{condition_frame_call, promise_args};
use crate::attrib::get_attrib;
use crate::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use crate::heap::{CallingHandlerEntry, Heap};
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;
use crate::roots::RootFrame;

pub(super) fn register_handlers(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    entries: &[(Option<String>, ValueId)],
    env: ValueId,
    frame: &RootFrame,
    exiting: bool,
    call: ValueId,
) -> Result<Vec<CallingHandlerEntry>, RSignal> {
    let mut handlers = Vec::new();
    for (name, expr) in entries {
        let Some(class) = name.as_deref().filter(|class| !class.is_empty()) else {
            continue;
        };
        if exiting && class == "finally" {
            continue;
        }
        let value = eval(heap, names, *expr, env)?;
        let handler = force_if_promise(heap, names, value)?;
        frame.protect(handler);
        let exit = exiting.then(|| {
            let id = heap.conditions.next_restart_id.max(1);
            heap.conditions.next_restart_id = id + 1;
            id
        });
        handlers.push(CallingHandlerEntry {
            exit,
            context_depth: heap.eval.contexts.len(),
            call,
            handler,
            class_name: names.intern_string(class),
        });
    }
    handlers.reverse();
    Ok(handlers)
}

pub fn has_condition_handlers(heap: &Heap) -> bool {
    !heap.conditions.calling_handlers.is_empty() || !heap.conditions.global_handlers.is_empty()
}

pub fn condition_call(heap: &mut Heap, names: &mut SymbolInterner) -> ValueId {
    // GNU's findCall answers the innermost active closure frame. The
    // evaluator-transparent condition forms do not materialize their
    // implementation closures, so when no deeper user closure has been
    // entered since registration the innermost dynamic handler extent
    // supplies the frame GNU would have had: doTryCatch for tryCatch's
    // R-level implementation, the user-visible withCallingHandlers call
    // for the calling-handler form.
    // A deeper closure or a handler installed inside withRestarts
    // takes precedence over its implementation frame.
    if let Some(restart) = heap.conditions.restart_context
        && heap.eval.contexts.len() <= restart.context_depth
        && heap.conditions.calling_handlers.len() <= restart.handler_depth
    {
        return restart.call;
    }
    for entry in heap.conditions.calling_handlers.iter().rev() {
        if heap.eval.contexts.len() <= entry.context_depth {
            if entry.exit.is_some() {
                return condition_frame_call(
                    heap,
                    names,
                    "doTryCatch",
                    &["name", "parentenv", "handler"],
                );
            }
            if entry.call != ValueId::NIL {
                return entry.call;
            }
        }
    }
    heap.eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| {
            if let Some(RObject::Language { car, .. }) = heap.object(ctx.call)
                && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
            {
                let head = names.symbol_name(*name);
                return !head.starts_with(".rport") && !head.starts_with(".rbg_");
            }
            true
        })
        .map_or(ValueId::NIL, |ctx| ctx.call)
}

pub fn make_condition(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    text: &str,
    call: ValueId,
    classes: &[&str],
    lookup: Option<(&str, &str)>,
) -> EvalResult {
    let message_id = names.intern_retained_bytes(heap, text.as_bytes())?;
    make_condition_with_message_id(
        heap,
        names,
        message_id,
        call,
        classes,
        lookup.map(|(name, mode)| (name, Some(mode))),
    )
}

/// The byte-oriented constructor exactly as make_condition arranges over
/// text, interning the message bytes directly so a condition carrying
/// invalid UTF-8 round-trips through conditionMessage and charToRaw
/// verbatim rather than flattening through a lossy display string.
pub fn make_condition_bytes(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    bytes: &[u8],
    call: ValueId,
    classes: &[&str],
    lookup: Option<(&str, &str)>,
) -> EvalResult {
    // GNU builds the diagnostic from the native errbuf with mkChar.
    // Valid UTF-8 bytes do not imply an explicit UTF-8 mark.
    let message_id =
        names.intern_bytes_marked_checked(heap, bytes, crate::intern::EncMark::Unknown, 0)?;
    make_condition_with_message_id(
        heap,
        names,
        message_id,
        call,
        classes,
        lookup.map(|(name, mode)| (name, Some(mode))),
    )
}

// The formatted text and the interner's retained copy are live at
// the same time. Keep both admitted until the temporary is dropped.
fn formatted_condition(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    parts: [&str; 3],
    call: ValueId,
    classes: &[&str],
    lookup: (&str, Option<&str>),
) -> EvalResult {
    let text = crate::diagnostic::checked_message(heap, parts)?;
    let id = names.intern_owned_text(heap, text)?;
    make_condition_with_message_id(heap, names, id, call, classes, Some(lookup))
}

fn missing_argument_condition(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    call: ValueId,
    name: &str,
    class: &str,
) -> EvalResult {
    formatted_condition(
        heap,
        names,
        crate::diagnostic::missing_argument(name),
        call,
        &[class, "missingArgError", "error", "condition"],
        (name, None),
    )
}

fn make_condition_with_message_id(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    message_id: crate::intern::InternedStr,
    call: ValueId,
    classes: &[&str],
    lookup: Option<(&str, Option<&str>)>,
) -> EvalResult {
    let mut fields = vec!["message", "call"];
    let message = heap.alloc(RObject::String(vec![message_id]));
    let mut values = vec![message, call];
    if let Some((name, mode)) = lookup {
        fields.push("name");
        values.push(heap.alloc(RObject::Symbol {
            name: names.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        }));
        if let Some(mode) = mode {
            fields.push("mode");
            values.push(heap.alloc(RObject::String(vec![names.intern_string(mode)])));
        }
    }
    let condition = heap.alloc(RObject::List(values));
    let fields = heap.alloc(RObject::String(
        fields.into_iter().map(|s| names.intern_string(s)).collect(),
    ));
    let condition = crate::prim::copy_with_attrib(heap, names, condition, "names", fields)?;
    let classes = heap.alloc(RObject::String(
        classes.iter().map(|s| names.intern_string(s)).collect(),
    ));
    Ok(crate::prim::copy_with_attrib(
        heap, names, condition, "class", classes,
    )?)
}

pub(super) fn invoke_handler(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    handler: ValueId,
    condition: ValueId,
    env: ValueId,
) -> EvalResult {
    let args = promise_args(heap, &[condition], env);
    let call = heap.alloc(RObject::Language {
        car: handler,
        cdr: args,
        tag: ValueId::NIL,
    });
    eval(heap, names, call, env)
}

/// While a handler runs, only older entries may handle a nested signal.
pub fn signal_condition(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    condition: ValueId,
    env: ValueId,
) -> Result<(), RSignal> {
    let root = heap.eval.eval_roots.frame();
    root.protect(condition);
    // Keep the original class vector across callbacks without copying
    // arbitrary class names into an uncharged temporary.
    let classes = get_attrib(heap, names, condition, "class").map(|id| root.protect(id));
    let mut local = std::mem::take(&mut heap.conditions.calling_handlers);
    let mut global = std::mem::take(&mut heap.conditions.global_handlers);
    for entry in local.iter().chain(&global) {
        root.protect_all(&[entry.handler, entry.call]);
    }
    let mut outcome = Ok(());
    let mut cursor = local.len() + global.len();
    while cursor > 0 {
        cursor -= 1;
        let entry = if cursor < global.len() {
            global[cursor]
        } else {
            local[cursor - global.len()]
        };
        if !matches!(classes.and_then(|id| heap.object(id)), Some(RObject::String(ids))
            if ids.iter().any(|&id| names.string_text(id) == names.string_text(entry.class_name)))
        {
            continue;
        }
        if let Some(id) = entry.exit {
            outcome = Err(RSignal::RestartInvoke {
                id,
                args: vec![condition],
            });
            break;
        }
        heap.conditions
            .global_handlers
            .extend_from_slice(&global[..cursor.min(global.len())]);
        heap.conditions
            .calling_handlers
            .extend_from_slice(&local[..cursor.saturating_sub(global.len())]);
        let result = invoke_handler(heap, names, entry.handler, condition, env);
        heap.conditions.calling_handlers.clear();
        heap.conditions.global_handlers.clear();
        if let Err(signal) = result {
            outcome = Err(signal);
            break;
        }
    }
    std::mem::swap(&mut heap.conditions.calling_handlers, &mut local);
    std::mem::swap(&mut heap.conditions.global_handlers, &mut global);
    outcome
}

fn error_warning_length(heap: &Heap) -> usize {
    heap.eval
        .options
        .iter()
        .find(|(name, _)| name == "warning.length")
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
                values.first().copied()
            }
            Some(RObject::Real(values)) => values.first().map(|v| *v as i32),
            _ => None,
        })
        .unwrap_or(1000)
        .clamp(100, 8170) as usize
}

/// errors.c formats through a byte-limited buffer and then refuses to end
/// the prefix inside a multibyte sequence. Invalid bytes already inside
/// the prefix remain verbatim; only the truncation boundary retreats.
fn byte_error_prefix_len(bytes: &[u8], limit: usize) -> usize {
    let mut end = bytes.len().min(limit);
    while end > 0 {
        let last = bytes[end - 1];
        if last.is_ascii() {
            return end;
        }
        let mut start = end - 1;
        while start > 0 && (bytes[start] & 0xc0) == 0x80 {
            start -= 1;
        }
        let lead = bytes[start];
        let needed = match lead {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        let width = end - start;
        if needed > 1
            && width >= needed
            && std::str::from_utf8(&bytes[start..start + needed]).is_ok()
        {
            return start + needed;
        }
        if needed == 1 && width > 1 {
            // Stray continuation bytes after a complete ASCII byte are
            // invalid at the boundary and drop away one byte at a time.
            end = start + 1;
        } else {
            // Either a partial multibyte sequence or an invalid leading
            // byte is the final sequence fragment: retreat before it.
            end = start;
        }
    }
    0
}

fn truncate_byte_error<'a>(heap: &Heap, bytes: &'a [u8]) -> &'a [u8] {
    let budget = error_warning_length(heap).saturating_sub(1);
    let end = if bytes.len() > budget {
        byte_error_prefix_len(bytes, budget)
    } else {
        bytes.len()
    };
    &bytes[..end]
}

/// The backing errbuf stores bytes, including invalid bytes in the middle
/// of a message. Its public setter trims incomplete trailing UTF-8.
pub fn set_error_message_bytes(heap: &mut Heap, bytes: &[u8]) -> Result<(), EvalError> {
    let end = byte_error_prefix_len(bytes, 8191);
    heap.retain_error_message(&bytes[..end])
}

pub(crate) fn signal_eval_error(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    error: EvalError,
    env: ValueId,
) -> EvalResult {
    let _pending = heap.reserve_diagnostic(error.dynamic_capacity())?;
    let carried_call = if heap.conditions.error_call != ValueId::NIL {
        heap.conditions.error_call
    } else {
        condition_call(heap, names)
    };
    // NO_CALL is the composer-only sentinel for GNU's deliberately call-less
    // error rendering; condition objects carry NULL exactly as errorcall(NULL)
    // arranges, never the sentinel itself.
    let call = if carried_call == ValueId::NO_CALL {
        ValueId::NIL
    } else {
        carried_call
    };
    let message_bytes = match &error {
        EvalError::ByteCondition(bytes) => Some(truncate_byte_error(heap, bytes)),
        _ => None,
    };
    let condition = match &error {
        error if let Some((class, message)) = error.stack_overflow() => make_condition(
            heap,
            names,
            message,
            ValueId::NIL,
            &[class, "stackOverflowError", "error", "condition"],
            None,
        )?,
        EvalError::UnboundFunction(name) => formatted_condition(
            heap,
            names,
            crate::diagnostic::unbound_function(name),
            call,
            &[
                "functionNotFoundError",
                "objectNotFoundError",
                "error",
                "condition",
            ],
            (name, Some("function")),
        )?,
        EvalError::UnboundVariable(name) => formatted_condition(
            heap,
            names,
            crate::diagnostic::unbound_variable(name),
            call,
            &["objectNotFoundError", "error", "condition"],
            (name, Some("any")),
        )?,
        EvalError::MissingArgument(name) => {
            missing_argument_condition(heap, names, call, name, "evalError")?
        }
        EvalError::GetMissingArgument(name) => {
            missing_argument_condition(heap, names, call, name, "getMissingError")?
        }
        EvalError::ByteCondition(_) | EvalError::Condition(_) => {
            let bytes = match &error {
                EvalError::Condition(text) => text.as_bytes(),
                _ => message_bytes.unwrap_or_default(),
            };
            make_condition_bytes(
                heap,
                names,
                bytes,
                call,
                &["simpleError", "error", "condition"],
                None,
            )?
        }
        other => {
            let fallback;
            let _rendering;
            let message: &str = match other {
                EvalError::TypeError(text) => text,
                EvalError::NotCallable => crate::diagnostic::NOT_CALLABLE,
                EvalError::RecursiveForcing => crate::diagnostic::RECURSIVE_FORCING,
                other => {
                    fallback = format!("{other:?}");
                    _rendering = heap.reserve_diagnostic(fallback.capacity())?;
                    &fallback
                }
            };
            make_condition(
                heap,
                names,
                message,
                call,
                &["simpleError", "error", "condition"],
                None,
            )?
        }
    };
    if let Some(bytes) = message_bytes {
        heap.retain_error_message(bytes)?;
    }
    let outcome = signal_condition(heap, names, condition, env);
    if let Some(bytes) = message_bytes
        && (outcome.is_ok()
            || matches!(&outcome, Err(RSignal::RestartInvoke { args, .. }) if args.as_slice() == [condition]))
    {
        heap.retain_error_message(bytes)?;
    }
    outcome?;
    heap.conditions.error_signaled = true;
    Err(error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_diagnostics_admit_source_format_and_interned_text_together() {
        let name = "名".repeat(128);
        for (error, parts) in [
            (
                EvalError::UnboundVariable(name.clone()),
                crate::diagnostic::unbound_variable(&name),
            ),
            (
                EvalError::UnboundFunction(name.clone()),
                crate::diagnostic::unbound_function(&name),
            ),
            (
                EvalError::MissingArgument(name.clone()),
                crate::diagnostic::missing_argument(&name),
            ),
            (
                EvalError::GetMissingArgument(name.clone()),
                crate::diagnostic::missing_argument(&name),
            ),
        ] {
            let mut heap = Heap::new();
            let mut names = SymbolInterner::new();
            heap.conditions.error_call = ValueId::NO_CALL;
            let base = heap.payload_bytes();
            let len = parts.concat().len();
            heap.limits.memory_cap_bytes = Some(base + error.dynamic_capacity() + 2 * len - 1);
            let result = signal_eval_error(&mut heap, &mut names, error, ValueId::NIL);
            assert!(matches!(
                result,
                Err(RSignal::Error(EvalError::TypeError(
                    "memory limit exceeded"
                )))
            ));
            assert_eq!(heap.payload_bytes(), base);
            assert!(!heap.limits.memory_cap_tripped);
            heap.limits.memory_cap_bytes = Some(base + 2 * len);
            let text = crate::diagnostic::checked_message(&heap, parts).unwrap();
            let id = names.intern_owned_text(&mut heap, text).unwrap();
            assert_eq!(names.string_text(id), parts.concat());
            assert_eq!(heap.payload_bytes(), base + len);
            drop(names);
            assert_eq!(heap.payload_bytes(), base);
        }
    }
}
