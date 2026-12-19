use super::super::*;
use r_core::apply::build_restart_object;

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

pub(super) fn signal_with_muffle(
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

pub fn fire_calling_handlers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    class: &str,
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    fire_calling_handlers_nl(heap, interner, class, text, caller_env, false)
}

/// The newline-flagged variant exactly as the two-level scheme arranges.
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

/// The newline-flagged classes arrangement exactly as the two-level scheme.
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

pub(super) fn signal_classes_at(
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

/// The message text already includes the optional line ending. Handlers
/// and the default action must see exactly the same bytes.
pub(super) fn signal_simple_message_text(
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

/// Register the calling handlers from base::withCallingHandlers in
/// its own closure activation. The expression promise is forced by R
/// after this returns, in the environment that supplied the expression.
pub(in crate::primitives) fn add_calling_handlers(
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

pub(in crate::primitives) fn global_handlers(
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
