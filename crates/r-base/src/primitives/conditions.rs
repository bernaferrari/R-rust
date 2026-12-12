use super::*;

/// Read one named field of a restart object as a plain string.
pub fn restart_field_string(
    heap: &Heap,
    interner: &SymbolInterner,
    restart: ValueId,
    field: &str,
) -> Option<String> {
    if let Some(RObject::List(items)) = heap.object(restart) {
        let names =
            get_attrib(heap, interner, restart, "names").and_then(|id| match heap.object(id) {
                Some(RObject::String(entries)) => Some(entries.clone()),
                _ => None,
            })?;
        let pos = names
            .iter()
            .position(|e| interner.string_text(*e) == field)?;
        if pos < items.len() {
            return string_operand(heap, interner, items[pos]);
        }
    }
    None
}

pub use r_core::apply::build_restart_object;

/// GNU errors.c supplies this final unnamed pair after the dynamic
/// stack. It has no handler, description or exit environment.
pub(super) fn abort_restart(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let name = heap.alloc(RObject::String(vec![interner.intern_string("abort")]));
    let object = heap.alloc(RObject::List(vec![name, ValueId::NIL]));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("restart")]));
    Ok(copy_with_attrib(heap, interner, object, "class", class)?)
}

fn restart_exit(heap: &Heap, restart: ValueId) -> Option<ValueId> {
    let RObject::List(items) = heap.object(restart)? else {
        return None;
    };
    items.get(1).copied()
}

/// Wrap values as pre-forced promise arguments exactly as the active-
/// binding invocation does — the receiver's formals bind directly.
pub fn promise_args(heap: &mut Heap, values: &[ValueId], env: ValueId) -> ValueId {
    let mut head = ValueId::NIL;
    for value in values.iter().rev() {
        let forced = heap.alloc(RObject::Promise {
            expr: *value,
            env,
            value: *value,
        });
        head = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: head,
            tag: ValueId::NIL,
        });
    }
    head
}

/// Apply a closure value to already-computed argument values.
pub fn apply_closure_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let arg_node = promise_args(heap, values, caller_env);
            r_core::eval::apply_closure_public(
                heap, interner, formals, body, env, arg_node, caller_env,
            )
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// withRestarts(expr, ...) — register the tagged restart handlers for the
/// dynamic extent of the expression. An invokeRestart matching one of the
/// frame's restarts unwinds here and the handler's value becomes the whole
/// form's value exactly as GNU.
pub fn with_restarts_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let call = heap.eval.primitive_call;
    r_core::apply::with_restarts_form(heap, interner, args, caller_env, call)
}

/// invokeRestart/tryInvokeRestart — unwind to the owning frame with the
/// argument values. The try form returns NULL quietly when no restart
/// answers exactly as GNU.
pub fn invoke_restart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    try_form: bool,
) -> EvalResult {
    // Resolve r before forcing ... . A missing restart must not run
    // side effects from a handler's arguments, including in the try form.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let mut rest = raw_args_tagged(heap, args);
    let mut named = rest.iter().enumerate().filter(|&(_, &(_, tag))| {
        matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "r")
    }).map(|(i, _)| i);
    let index = named
        .next()
        .or_else(|| rest.iter().position(|&(_, tag)| tag == ValueId::NIL));
    if named.next().is_some() {
        return Err(EvalError::TypeError(
            "formal argument \"r\" matched by multiple actual arguments",
        )
        .into());
    }
    let Some(index) = index.filter(|&i| rest[i].0 != ValueId::MISSING) else {
        return Err(EvalError::TypeError("argument \"r\" is missing, with no default").into());
    };
    let target = eval(heap, interner, rest.remove(index).0, caller_env)?;
    let target = roots.protect(force_if_promise(heap, interner, target)?);
    let found = if types::inherits_any_class(heap, interner, target, &["restart"]) {
        target
    } else {
        let len = vector_length(heap, target).unwrap_or(0);
        if len > 1 {
            return Err(EvalError::Condition(format!(
                "'length = {len}' in coercion to 'logical(1)'"
            ))
            .into());
        }
        if len == 0 || types::element_is_na(heap, interner, target, 0) {
            return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
        }
        let names = strings_of_value(heap, interner, target)?;
        let name = names
            .first()
            .map(|s| interner.string_text(*s))
            .unwrap_or_default();
        if let Some(entry) = heap.conditions.restart_stack.iter().rev().find(|entry| {
            restart_field_string(heap, interner, entry.object, "name").as_deref() == Some(name)
        }) {
            entry.object
        } else if name == "abort" {
            roots.protect(abort_restart(heap, interner)?)
        } else if try_form {
            heap.eval.visible = false;
            return Ok(ValueId::NIL);
        } else {
            return Err(EvalError::Condition(format!("no 'restart' '{name}' found")).into());
        }
    };
    let mut values = Vec::with_capacity(rest.len());
    for (expr, tag) in rest {
        let value = eval(heap, interner, expr, caller_env)?;
        values.push((roots.protect(force_if_promise(heap, interner, value)?), tag));
    }
    // GNU .invokeRestart forces the argument list before jumping.
    let exit = restart_exit(heap, found).ok_or(EvalError::TypeError("bad restart"))?;
    if exit == ValueId::NIL {
        return Err(RSignal::Abort);
    }
    let id = heap
        .conditions
        .restart_stack
        .iter()
        .rev()
        .find(|entry| restart_exit(heap, entry.object) == Some(exit))
        .map(|entry| entry.id)
        .ok_or(EvalError::TypeError("restart not on stack"))?;
    Err(RSignal::RestartInvoke { id, args: values })
}

/// findRestart(name) — the innermost matching restart object or NULL.
pub fn find_restart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let wanted = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v));
    if let Some(name) = wanted {
        for entry in heap.conditions.restart_stack.iter().rev() {
            if restart_field_string(heap, interner, entry.object, "name").as_deref()
                == Some(name.as_str())
            {
                return Ok(entry.object);
            }
        }
        if name == "abort" {
            return abort_restart(heap, interner);
        }
    }
    Ok(ValueId::NIL)
}

/// withCallingHandlers(expr, ...) — register condition-class handlers for
/// the dynamic extent. Handlers fire at signal time without unwinding
/// exactly as GNU.
pub fn with_calling_handlers_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_core::apply::with_calling_handlers_form(
        heap,
        interner,
        args,
        caller_env,
        heap.eval.primitive_call,
    )
}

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

/// The newline-flagged variant exactly as GNU's two-level lattice arranges —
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
pub(super) fn signal_warning_without_call(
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
/// call./immediate./noBreaks. lattice arranges. Internally generated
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

fn signal_with_muffle(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    condition: ValueId,
    caller_env: ValueId,
    restart: &str,
) -> Result<bool, RSignal> {
    let id = heap.conditions.next_restart_id.max(1);
    heap.conditions.next_restart_id = id + 1;
    let object = build_restart_object(heap, interner, restart, ValueId::NIL);
    let depth = heap.conditions.restart_stack.len();
    heap.conditions
        .restart_stack
        .push(r_core::heap::RestartEntry {
            id,
            handler: ValueId::NIL,
            object,
        });
    let fired = r_core::apply::signal_condition(heap, interner, condition, caller_env);
    heap.conditions.restart_stack.truncate(depth);
    match fired {
        Err(RSignal::RestartInvoke { id: invoked, .. }) if invoked == id => Ok(true),
        Err(other) => Err(other),
        Ok(()) => Ok(false),
    }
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

pub(super) fn warning_deparse1s(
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
    let setter = super::subassign::setter_diagnostic(heap, call);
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

pub fn fire_calling_handlers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    class: &str,
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    fire_calling_handlers_nl(heap, interner, class, text, caller_env, false)
}

/// The newline-flagged variant exactly as the two-level lattice arranges.
pub fn fire_calling_handlers_nl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    class: &str,
    text: &str,
    caller_env: ValueId,
    condition_newline: bool,
) -> Result<(), RSignal> {
    // Class inheritance exactly as GNU: a simpleWarning answers handlers
    // registered for simpleWarning, warning, or condition alike.
    let simple = format!(
        "simple{}",
        if class == "warning" {
            "Warning"
        } else {
            "Message"
        }
    );
    let inheritable = [simple.as_str(), class, "condition"];
    fire_calling_handlers_classes_nl(
        heap,
        interner,
        &inheritable,
        text,
        caller_env,
        condition_newline,
    )
}

/// The class-explicit variant exactly as GNU's condition inheritance —
/// deprecation warnings carrying deprecatedWarning before warning before
/// condition in the class vector, handlers matching any ancestor.
pub fn fire_calling_handlers_classes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    classes: &[&str],
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    fire_calling_handlers_classes_nl(heap, interner, classes, text, caller_env, false)
}

/// The newline-flagged classes arrangement exactly as the two-level lattice.
pub fn fire_calling_handlers_classes_nl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    classes: &[&str],
    text: &str,
    caller_env: ValueId,
    condition_newline: bool,
) -> Result<(), RSignal> {
    signal_classes_at(
        heap,
        interner,
        classes,
        text,
        caller_env,
        condition_newline,
        ValueId::NIL,
    )
}

fn signal_classes_at(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    classes: &[&str],
    text: &str,
    caller_env: ValueId,
    condition_newline: bool,
    call: ValueId,
) -> Result<(), RSignal> {
    if !r_core::apply::has_condition_handlers(heap) {
        return Ok(());
    }
    let call = if call == ValueId::NIL {
        r_core::apply::condition_call(heap, interner)
    } else {
        call
    };
    let message = if condition_newline {
        format!("{text}\n")
    } else {
        text.to_owned()
    };
    let condition = r_core::apply::make_condition(heap, interner, &message, call, classes, None)?;
    r_core::apply::signal_condition(heap, interner, condition, caller_env)
}

/// stopifnot(...) — every argument must be all-TRUE; a passing call returns
/// NULL invisibly exactly as GNU, failures raise the argument-position error.
fn unpack_brace_or_expr(
    heap: &Heap,
    interner: &SymbolInterner,
    node: ValueId,
    out: &mut Vec<(Option<String>, ValueId)>,
) {
    match heap.object(node) {
        Some(RObject::Language { car, cdr, .. }) if matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "{") =>
        {
            let mut cursor = *cdr;
            for _ in 0..100_000 {
                let Some((car, next, _)) = pairlist_parts(heap, cursor) else {
                    break;
                };
                out.push((None, car));
                if next == ValueId::NIL {
                    break;
                }
                cursor = next;
            }
        }
        Some(RObject::Expression(items)) => {
            for &item in items {
                out.push((None, item));
            }
        }
        _ => out.push((None, node)),
    }
}

/// GNU stop.R evaluates the unnamed stopifnot call assembled from
/// exprs/exprObject as eval(cl, envir = envir). Use the ordinary eval
/// path so nested conditions can distinguish that call from the caller.
fn eval_assertions(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    items: &[(Option<String>, ValueId)],
    eval_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut elements = Vec::with_capacity(items.len() + 1);
    elements.push(heap.install_symbol_object(
        interner.intern_symbol("stopifnot"),
        ValueId::NIL,
        ValueId::NIL,
    ));
    elements.extend(items.iter().map(|(_, expr)| *expr));
    let cl = roots.protect(evaluation::language_rebuild(heap, &elements));
    let base = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .ok_or_else(|| EvalError::UnboundFunction("eval".into()))?;
    let frame = roots.protect(r_core::env::new_environment(heap, base));
    let mut args = ValueId::NIL;
    for (name, value) in [("envir", eval_env), ("cl", cl)] {
        let sym = interner.intern_symbol(name);
        r_core::env::define(heap, frame, sym, value)
            .map_err(|_| EvalError::UnboundVariable(name.into()))?;
        let car = heap.install_symbol_object(sym, ValueId::NIL, ValueId::NIL);
        args = heap.alloc(RObject::Pairlist {
            car,
            cdr: args,
            tag: if name == "envir" { car } else { ValueId::NIL },
        });
    }
    let car =
        heap.install_symbol_object(interner.intern_symbol("eval"), ValueId::NIL, ValueId::NIL);
    let call = roots.protect(heap.alloc(RObject::Language {
        car,
        cdr: args,
        tag: ValueId::NIL,
    }));
    eval(heap, interner, call, frame)
}

pub fn stopifnot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let tagged = raw_args_tagged(heap, args);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut local_arg = None;
    let mut exprs_arg: Option<ValueId> = None;
    let mut expr_object_arg: Option<ValueId> = None;
    let mut items: Vec<(Option<String>, ValueId)> = Vec::new();
    for (expr, tag_id) in tagged {
        let tag_name = pairlist_tag_text(heap, interner, tag_id);
        match tag_name.as_str() {
            "exprs" => exprs_arg = Some(expr),
            "exprObject" => expr_object_arg = Some(expr),
            "local" => local_arg = Some(expr),
            "" => items.push((None, expr)),
            custom => items.push((Some(custom.to_string()), expr)),
        }
    }
    let mut eval_env = caller_env;
    // In the R closure, ordinary dots never force local. Validate the
    // mutually exclusive argument forms before forcing any promises.
    if exprs_arg.is_some() || expr_object_arg.is_some() {
        if !items.is_empty() || (exprs_arg.is_some() && expr_object_arg.is_some()) {
            return Err(EvalError::Condition(
                "Only one of 'exprs', 'exprObject' or expressions, not more".into(),
            )
            .into());
        }
        if let Some(expr) = local_arg {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = force_if_promise(heap, interner, value)?;
            eval_env = match heap.object(value) {
                Some(RObject::Logical(vals)) if vals.as_slice() == [1] => caller_env,
                Some(RObject::Logical(vals)) if vals.as_slice() == [0] => {
                    heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV)
                }
                Some(RObject::Environment { .. }) => value,
                _ if value == ValueId::EMPTY_ENV => value,
                _ => {
                    return Err(EvalError::Condition(
                        "'local' must be TRUE, FALSE or an environment".into(),
                    )
                    .into());
                }
            };
            roots.protect(eval_env);
        }
        if let Some(exprs_node) = exprs_arg {
            unpack_brace_or_expr(heap, interner, exprs_node, &mut items);
        } else if let Some(obj_expr) = expr_object_arg {
            let obj = eval(heap, interner, obj_expr, caller_env)?;
            let obj = force_if_promise(heap, interner, obj)?;
            roots.protect(obj);
            unpack_brace_or_expr(heap, interner, obj, &mut items);
        }
    }
    // GNU's stopifnot is an R closure whose item promises force inside its
    // own frame, so a warning raised mid-item attributes `In stopifnot(...)`
    // exactly as the oracle arranges. The native fast path synthesizes that
    // frame for the item evaluation extent — deeper closures still answer
    // first through the reverse context scan, matching GNU's lattice where
    // stopifnot is only the innermost *enclosing* frame.
    let call = heap.eval.primitive_call;
    let item_count = items.len();
    heap.eval.contexts.push(r_core::heap::ContextFrame {
        // A synthetic traceback entry does not own the evaluation
        // environment of the expression being checked.
        frame: ValueId::NIL,
        call,
        closure: ValueId::NIL,
        nargs: item_count,
        callenv: caller_env,
        supplied: ValueId::NIL,
        srcref: heap.eval.current_srcref,
    });
    if exprs_arg.is_some() || expr_object_arg.is_some() {
        let result = eval_assertions(heap, interner, &items, eval_env);
        heap.eval.contexts.pop();
        return result;
    }
    let mut evaluation = Ok(());
    let mut failed: Option<(Option<String>, ValueId, ValueId)> = None;
    for (custom_msg, expr) in items {
        let outcome =
            eval(heap, interner, expr, eval_env).and_then(|v| force_if_promise(heap, interner, v));
        match outcome {
            Err(signal) => {
                evaluation = Err(signal);
                break;
            }
            Ok(v) => {
                let all_true = match heap.object(v) {
                    Some(RObject::Logical(vals)) => vals.iter().all(|x| *x == 1),
                    _ => false,
                };
                if !all_true {
                    // base::stopifnot uses sys.call(sys.parent(1L)) or
                    // NULL at top level. A promise can be forced through
                    // several more recent calls, including tryCatch.
                    let parent = heap
                        .eval
                        .contexts
                        .iter()
                        .rev()
                        .find(|ctx| ctx.frame == eval_env && ctx.closure != ValueId::NIL)
                        .or_else(|| {
                            if Some(eval_env) == heap.packages.global_env_id {
                                return None;
                            }
                            heap.eval
                                .contexts
                                .iter()
                                .rev()
                                .find(|ctx| ctx.frame == eval_env)
                        })
                        .map(|ctx| ctx.call)
                        .filter(|&call| call != ValueId::NIL)
                        .unwrap_or(ValueId::NO_CALL);
                    r_core::eval::set_error_call(heap, interner, parent);
                    failed = Some((custom_msg, expr, v));
                    break;
                }
            }
        }
    }
    heap.eval.contexts.pop();
    evaluation?;
    if let Some((custom_msg, expr, v)) = failed {
        let msg = if let Some(custom) = custom_msg {
            custom
        } else {
            // GNU's all.equal arrangement exactly — a failing all.equal*
            // call with two positional arguments answers the structured
            // breakdown exactly as the R lattice's sprintf arranges: the
            // deparsed operands around the abbreviated difference report,
            // three components and the truncation marker exactly as
            // abbrev arranges.
            let all_equal_shape = (|| {
                let Some(RObject::Language { car, cdr, .. }) = heap.object(expr) else {
                    return None;
                };
                let head_matches = match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => {
                        let text = interner.symbol_name(*name);
                        text == "all.equal" || text.starts_with("all.equal")
                    }
                    _ => false,
                };
                if !head_matches {
                    return None;
                }
                // Positional arrangement exactly — named entries drop
                // before the length test exactly as the R lattice's
                // nzchar filtering arranges.
                let mut positional: Vec<ValueId> = Vec::new();
                let mut cursor = *cdr;
                let mut had_names = false;
                for _ in 0..100_000 {
                    let Some((car, next, tag)) = pairlist_parts(heap, cursor) else {
                        break;
                    };
                    let tag_text = pairlist_tag_text(heap, interner, tag);
                    if tag_text.is_empty() {
                        positional.push(car);
                    } else {
                        had_names = true;
                    }
                    if next == ValueId::NIL {
                        break;
                    }
                    cursor = next;
                }
                let total_len = positional.len() + usize::from(had_names);
                if positional.len() != 2 && total_len != 2 {
                    return None;
                }
                if positional.len() != 2 {
                    return None;
                }
                // The difference report abbreviates through head-three
                // exactly as the R lattice arranges.
                let diffs: Vec<String> = match heap.object(v) {
                    Some(RObject::String(entries)) => entries
                        .iter()
                        .map(|e| interner.string_text(*e).to_string())
                        .collect(),
                    _ => return None,
                };
                let mut parts: Vec<String> = diffs.iter().take(3).cloned().collect();
                if diffs.len() > 3 {
                    parts.push("....".to_string());
                }
                let dparse = |node: ValueId| {
                    let text = r_core::print::deparse(heap, interner, node);
                    if text.contains('\n') {
                        format!("{} ....", text.lines().next().unwrap_or(""))
                    } else {
                        text
                    }
                };
                Some(format!(
                    "{} and {} are not equal:\n  {}",
                    dparse(positional[0]),
                    dparse(positional[1]),
                    parts.join("\n  ")
                ))
            })();
            if let Some(msg) = all_equal_shape {
                msg
            } else {
                // GNU's exact message discipline: the deparsed expression
                // with the singular or plural form keyed on its length.
                let deparsed = r_core::print::deparse(heap, interner, expr);
                let len = match heap.object(v) {
                    Some(RObject::Logical(vals)) => vals.len(),
                    _ => 0,
                };
                if len <= 1 {
                    format!("{} is not TRUE", deparsed)
                } else {
                    format!("{} are not all TRUE", deparsed)
                }
            }
        };
        return Err(EvalError::Condition(msg).into());
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn suppress_warnings_builtin(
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

pub(super) fn warning_builtin(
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

/// The message text already includes the optional line ending. Handlers
/// and the default action must see exactly the same bytes.
fn signal_simple_message_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
    explicit_call: Option<ValueId>,
) -> Result<(), RSignal> {
    if r_core::apply::has_condition_handlers(heap) {
        let call = match explicit_call {
            Some(c) if c != ValueId::NIL => c,
            _ => r_core::apply::condition_call(heap, interner),
        };
        let condition = r_core::apply::make_condition(
            heap,
            interner,
            text,
            call,
            &["simpleMessage", "message", "condition"],
            None,
        )?;
        if signal_with_muffle(heap, interner, condition, caller_env, "muffleMessage")? {
            return Ok(());
        }
    }
    if heap.conditions.message_suppressed == 0 {
        heap.io.emit_message(text);
    }
    Ok(())
}

pub(super) fn message_builtin(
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

pub(super) fn condition_message_builtin(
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

fn is_condition(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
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
fn stop_condition(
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
fn stop_error_signal(bytes: Vec<u8>) -> EvalError {
    match String::from_utf8(bytes) {
        Ok(text) => EvalError::Condition(text),
        Err(error) => EvalError::ByteCondition(error.into_bytes()),
    }
}

pub(super) fn stop_builtin(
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

/// Register the calling handlers from base::withCallingHandlers in
/// its own closure activation. The expression promise is forced by R
/// after this returns, in the environment that supplied the expression.
pub(super) fn add_calling_handlers(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, names, args, caller_env, 5, &roots)?;
    let [classes, handlers, _parentenv, target, calling] = values[..] else {
        return Err(EvalError::TypeError("bad handler data").into());
    };
    if classes == ValueId::NIL || handlers == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    // Exiting handlers continue to use the evaluator's tryCatch form.
    // No activation may install handlers that outlive its context.
    let Some(context) = heap
        .eval
        .contexts
        .last()
        .filter(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
    else {
        return Err(EvalError::TypeError("bad handler data").into());
    };
    if target != ValueId::NIL || !logical_scalar(heap, calling) {
        return Err(EvalError::TypeError("bad handler data").into());
    }
    let (Some(RObject::String(classes)), Some(RObject::List(handlers))) =
        (heap.object(classes), heap.object(handlers))
    else {
        return Err(EvalError::TypeError("bad handler data").into());
    };
    if classes.len() != handlers.len() {
        return Err(EvalError::TypeError("bad handler data").into());
    }
    let context_depth = heap.eval.contexts.len();
    let call = context.call;
    let entries: Vec<_> = classes
        .iter()
        .zip(handlers)
        .rev()
        .map(
            |(&class_name, &handler)| r_core::heap::CallingHandlerEntry {
                exit: None,
                context_depth,
                call,
                handler,
                class_name,
            },
        )
        .collect();
    heap.conditions.calling_handlers.extend(entries);
    Ok(ValueId::NIL)
}

pub(super) fn global_handlers(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    list: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some(RObject::List(values)) = heap.object(list) else {
        return Err(EvalError::TypeError("expected a handler list").into());
    };
    // GNU do_addGlobHands only changes the top-level stack when no
    // local calling or exiting handlers would restore an older stack.
    let check_stack = |heap: &Heap| {
        if heap.conditions.calling_handlers.is_empty() {
            Ok(())
        } else {
            Err(EvalError::TypeError(
                "should not be called with handlers on the stack",
            ))
        }
    };
    let clear = values.as_slice() == [ValueId::NIL];
    if values.is_empty() || clear {
        let entries = &heap.conditions.global_handlers;
        let labels = entries
            .iter()
            .rev()
            .map(|entry| entry.class_name)
            .collect::<Vec<_>>();
        let handlers = entries.iter().rev().map(|entry| entry.handler).collect();
        let mut result = heap.alloc(RObject::List(handlers));
        if !labels.is_empty() {
            let labels = heap.alloc(RObject::String(labels));
            result = copy_with_attrib(heap, names, result, "names", labels)?;
        }
        if clear {
            check_stack(heap)?;
            heap.conditions.global_handlers.clear();
        }
        heap.eval.visible = !clear;
        return Ok(result);
    }
    if let [single] = values.as_slice()
        && matches!(heap.object(*single), Some(RObject::List(_)))
    {
        return global_handlers(heap, names, *single, caller_env);
    }
    let labels = get_attrib(heap, names, list, "names")
        .map(|v| string_vec(heap, names, v))
        .unwrap_or_default();
    if labels.len() != values.len() || labels.iter().any(String::is_empty) {
        return Err(EvalError::TypeError(
            "condition handlers must be specified with a condition class",
        )
        .into());
    }
    let values = values.clone();
    if values.iter().any(|v| {
        !matches!(
            heap.object(*v),
            Some(RObject::Closure { .. } | RObject::Primitive(_))
        )
    }) {
        return Err(EvalError::TypeError("condition handlers must be functions").into());
    }
    // Keep the installed stack intact during duplicate-handler messages.
    // A message handler may unwind before the replacement is committed.
    let mut pending = heap.conditions.global_handlers.clone();
    let mut duplicate_classes: Vec<String> = Vec::new();
    for (class, handler) in labels.iter().zip(values).rev() {
        let class_name = names.intern_string(class);
        let duplicate = pending.iter().any(|e| {
            e.class_name == class_name
                && crate::primitives::types::default_identical(heap, names, e.handler, handler)
        });
        if duplicate && !duplicate_classes.iter().any(|known| known == class) {
            duplicate_classes.push(class.clone());
        }
        pending.retain(|e| {
            e.class_name != class_name
                || !crate::primitives::types::default_identical(heap, names, e.handler, handler)
        });
        pending.push(r_core::heap::CallingHandlerEntry {
            exit: None,
            context_depth: 0,
            call: ValueId::NIL,
            handler,
            class_name,
        });
    }
    let roots = heap.eval.eval_roots.frame();
    for entry in &pending {
        roots.protect(entry.handler);
    }
    // GNU emits one simpleMessage for each class whose older duplicate was
    // discarded while rebuilding the global stack (conditions.R:401-426).
    let mut emitted_classes: Vec<String> = Vec::new();
    for class in &labels {
        if duplicate_classes.iter().any(|known| known == class)
            && !emitted_classes.iter().any(|known| known == class)
        {
            signal_simple_message_text(
                heap,
                names,
                &format!("pushing duplicate `{class}` handler on top of the stack\n"),
                caller_env,
                None,
            )?;
            emitted_classes.push(class.clone());
        }
    }
    check_stack(heap)?;
    heap.conditions.global_handlers = pending;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

#[cfg(test)]
mod attribution_tests {
    use super::*;
    use r_core::gc::{RootSet, collect};
    use r_core::roots::{RootStack, RootTable};

    #[test]
    fn stop_condition_copies_only_for_unhandled_errors_after_admission() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let bytes = vec![0xff; 4096];
        let condition = r_core::apply::make_condition_bytes(
            &mut heap,
            &mut names,
            &bytes,
            ValueId::NIL,
            &["error", "condition"],
            None,
        )
        .unwrap();
        heap.conditions
            .calling_handlers
            .push(r_core::heap::CallingHandlerEntry {
                exit: Some(7),
                context_depth: 0,
                call: ValueId::NIL,
                class_name: names.intern_string("error"),
                handler: ValueId::NIL,
            });
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base);
        assert!(matches!(
            stop_condition(&mut heap, &mut names, condition, ValueId::NIL),
            Err(RSignal::RestartInvoke { id: 7, args }) if args == [(condition, ValueId::NIL)]
        ));
        heap.conditions.calling_handlers.clear();
        heap.limits.memory_cap_bytes = Some(base + bytes.len() - 1);
        assert!(matches!(
            stop_condition(&mut heap, &mut names, condition, ValueId::NIL),
            Err(RSignal::Error(EvalError::TypeError(
                "memory limit exceeded"
            )))
        ));
        assert_eq!(heap.payload_bytes(), base);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = Some(base + bytes.len());
        let mut result = stop_condition(&mut heap, &mut names, condition, ValueId::NIL);
        let charge = heap.hold_pending_error(&mut result).unwrap();
        assert_eq!(heap.payload_bytes(), base + bytes.len());
        assert!(
            matches!(result, Err(RSignal::Error(EvalError::ByteCondition(raw))) if raw == bytes)
        );
        drop(charge);
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn math_warning_batch_checks_workspace_and_drains_even_on_denial() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        for text in ["first\n", "second\n"] {
            r_math::error::warn_message_to(text, &mut heap.math.warnings);
        }
        let before = heap.payload_bytes();
        let depth = heap.eval.eval_roots.frame_depth();
        heap.limits.memory_cap_bytes = Some(before + 12);
        let result = call_primitive(&mut heap, &mut names, GLOBALENV, ValueId::NIL, ValueId::NIL);
        assert!(matches!(
            result,
            Err(RSignal::Error(EvalError::TypeError(
                "memory limit exceeded"
            )))
        ));
        assert_eq!(heap.payload_bytes(), before);
        assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
        assert!(heap.conditions.pending_warnings.is_empty());
        heap.limits.memory_cap_bytes = None;
        r_math::error::warn_message_to("fresh\n", &mut heap.math.warnings);
        call_primitive(&mut heap, &mut names, GLOBALENV, ValueId::NIL, ValueId::NIL).unwrap();
        assert_eq!(
            heap.conditions.pending_warnings,
            [(b"fresh".to_vec(), None)]
        );
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn warning_render_denial_releases_workspace_and_skips_output() {
        for level in [0, 1, 2] {
            let mut heap = Heap::new();
            let mut interner = SymbolInterner::new();
            let warn = heap.alloc(RObject::Integer(vec![level]));
            heap.eval.options.push(("warn".to_string(), warn));
            let before = heap.payload_bytes();
            let depth = heap.eval.eval_roots.frame_depth();
            heap.limits.memory_cap_bytes = Some(before + 3);
            let result = signal_warning_with_call(
                &mut heap,
                &mut interner,
                "warning text",
                ValueId::NIL,
                ValueId::NIL,
            );
            assert!(matches!(
                result,
                Err(RSignal::Error(EvalError::TypeError(
                    "memory limit exceeded"
                )))
            ));
            assert_eq!(heap.payload_bytes(), before);
            assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
            assert!(heap.conditions.pending_warnings.is_empty());
            assert_eq!(heap.conditions.error_call, ValueId::NIL);
        }
    }

    #[test]
    fn warning_snapshot_is_owned_and_releases_call() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let call = r_core::parser::parse_native_expressions("sqrt(-1)", &mut heap, &mut interner)
            .unwrap()[0];
        let depth = heap.eval.eval_roots.frame_depth();
        signal_warning_with_call(&mut heap, &mut interner, "domain", ValueId::NIL, call).unwrap();
        assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
        collect(
            &mut heap,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        assert!(heap.object(call).is_none());
        assert_eq!(
            heap.conditions.pending_warnings,
            [(b"domain".to_vec(), Some("sqrt(-1)".to_owned()))]
        );
        let other = Heap::new();
        assert!(other.conditions.pending_warnings.is_empty());
    }
}
