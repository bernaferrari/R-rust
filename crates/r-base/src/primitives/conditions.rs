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

/// Build GNU's restart record: the six-field list carrying name, exit,
/// handler, description, test, interactive in exactly that order, classed
/// as a restart.
pub fn build_restart_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    handler: ValueId,
) -> ValueId {
    let name_obj = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
    let desc_obj = heap.alloc(RObject::String(vec![interner.intern_string("")]));
    let false_obj = heap.alloc(RObject::Logical(vec![0]));
    let fields = vec![
        name_obj,
        ValueId::NIL,
        handler,
        desc_obj,
        false_obj,
        false_obj,
    ];
    let object = heap.alloc(RObject::List(fields));
    let names: Vec<_> = [
        "name",
        "exit",
        "handler",
        "description",
        "test",
        "interactive",
    ]
    .iter()
    .map(|n| interner.intern_string(n))
    .collect();
    let names_obj = heap.alloc(RObject::String(names));
    let with_names = copy_with_attrib(heap, interner, object, "names", names_obj).unwrap_or(object);
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("restart")]));
    copy_with_attrib(heap, interner, with_names, "class", class_obj).unwrap_or(with_names)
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
    // Read the raw pairlist: first entry is the expression, tagged entries
    // after it are restart handlers.
    let mut entries: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        entries.push((tag_name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.is_empty() {
        return Err(EvalError::TypeError("withRestarts requires an expression").into());
    }
    let expr = entries[0].1;
    // Register the restart frames.
    let depth_before = heap.conditions.restart_stack.len();
    let mut registered_ids: Vec<u64> = Vec::new();
    for (tag, car) in entries.iter().skip(1) {
        let Some(name) = tag else { continue };
        let handler_evaluated = eval(heap, interner, *car, caller_env)?;
        let handler = force_if_promise(heap, interner, handler_evaluated)?;
        let object = build_restart_object(heap, interner, name, handler);
        let id = heap.conditions.next_restart_id.max(1);
        heap.conditions.next_restart_id = id + 1;
        heap.conditions
            .restart_stack
            .push(r_core::heap::RestartEntry {
                id,
                handler,
                object,
            });
        registered_ids.push(id);
    }
    let result = eval(heap, interner, expr, caller_env);
    // The frame pops however the evaluation completes.
    let entries_owned: Vec<r_core::heap::RestartEntry> =
        heap.conditions.restart_stack.split_off(depth_before);
    match result {
        Ok(value) => force_if_promise(heap, interner, value),
        Err(RSignal::RestartInvoke { id, args }) if registered_ids.contains(&id) => {
            let handler = entries_owned
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.handler)
                .ok_or(EvalError::TypeError("restart frame lost"))?;
            let applied = apply_closure_value(heap, interner, handler, &args, caller_env)?;
            force_if_promise(heap, interner, applied)
        }
        Err(signal) => Err(signal),
    }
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
    let operands = eval_args_up_to(heap, interner, args, caller_env, 8)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("invokeRestart requires a restart").into());
    }
    // The first argument names the restart — a string or a restart object.
    let wanted: Option<String> = match heap.object(operands[0]) {
        Some(RObject::String(_)) => string_operand(heap, interner, operands[0]),
        _ => restart_field_string(heap, interner, operands[0], "name"),
    };
    let found = wanted.and_then(|name| {
        heap.conditions
            .restart_stack
            .iter()
            .rev()
            .find(|entry| {
                restart_field_string(heap, interner, entry.object, "name").as_deref()
                    == Some(name.as_str())
            })
            .map(|entry| entry.id)
    });
    match found {
        Some(id) => Err(RSignal::RestartInvoke {
            id,
            args: operands[1..].to_vec(),
        }),
        None if try_form => Ok(ValueId::NIL),
        None => Err(EvalError::Condition("no restart found".to_string()).into()),
    }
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
    let mut entries: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        entries.push((tag_name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.is_empty() {
        return Err(EvalError::TypeError("withCallingHandlers requires an expression").into());
    }
    let expr = entries[0].1;
    let depth_before = heap.conditions.calling_handlers.len();
    // GNU pushes reversed so the innermost-first signal walk fires the
    // frame's handlers in forward argument order exactly as do_addCondHands.
    for (tag, car) in entries.iter().skip(1).rev() {
        let Some(class) = tag else { continue };
        let handler_evaluated = eval(heap, interner, *car, caller_env)?;
        let handler = force_if_promise(heap, interner, handler_evaluated)?;
        heap.conditions
            .calling_handlers
            .push(r_core::heap::CallingHandlerEntry {
                class_name: interner.intern_string(class),
                handler,
            });
    }
    let result = eval(heap, interner, expr, caller_env);
    heap.conditions.calling_handlers.truncate(depth_before);
    match result {
        Ok(value) => force_if_promise(heap, interner, value),
        Err(signal) => Err(signal),
    }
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

/// The mathlib drain's explicit-attribution variant exactly as GNU's
/// findCall arranges for primitive warnings — the condition's call and
/// the deferred print attribution read the primitive's own invocation
/// rather than the innermost context frame. The override scopes to the
/// signal's duration and never distorts the context stack, so
/// sys.parent and frame accounting observe nothing.
pub fn signal_warning_with_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    caller_env: ValueId,
    call: ValueId,
) -> Result<(), RSignal> {
    let saved = heap.conditions.warning_call_override;
    heap.conditions.warning_call_override = call;
    let result = signal_warning_conditional_newline(heap, interner, text, caller_env, false);
    heap.conditions.warning_call_override = saved;
    result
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
    let fired = fire_calling_handlers_nl(
        heap,
        interner,
        "warning",
        text,
        caller_env,
        condition_newline,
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
    let warn_level = lookup_option(heap, interner, "warn")
        .and_then(|v| first_real(heap, v).ok())
        .unwrap_or(0.0);
    if warn_level >= 2.0 {
        return Err(EvalError::Condition(text.to_string()).into());
    }
    // Exiting warning handlers exactly as GNU's exiting entries: the
    // handler invokes with the condition and the outcome unwinds to the
    // owning tryCatch frame through the restart channel, abandoning the
    // expression exactly as the exiting jump arranges. The warning never
    // defers or prints.
    if let Some((exit_id, handler, reg_depth)) =
        heap.conditions.exiting_warning_handlers.last().copied()
    {
        // Attribution exactly as findCall arranges: a closure activation
        // inside the guarded expression answers its own call; primitive
        // code directly inside answers the doTryCatch synthesis.
        let call = if heap.conditions.warning_call_override != ValueId::NIL {
            heap.conditions.warning_call_override
        } else if heap.eval.contexts.len() > reg_depth {
            heap.eval
                .contexts
                .last()
                .map(|ctx| ctx.call)
                .unwrap_or(ValueId::NIL)
        } else {
            synthesize_dotrycatch_call(heap, interner)
        };
        let condition = build_simple_condition(
            heap,
            interner,
            text,
            call,
            &["simpleWarning", "warning", "condition"],
        )?;
        let result = invoke_condition_handler(heap, interner, handler, condition, caller_env)?;
        heap.conditions.exiting_warning_handlers.pop();
        return Err(RSignal::RestartInvoke {
            id: exit_id,
            args: vec![result],
        });
    }
    if warn_level >= 0.0 {
        // Deferred attribution exactly as PrintWarnings arranges — the
        // innermost closure frame's call deparsed once, rendering as the
        // `In f() :` prefix at end-of-task.
        let attribution = if heap.conditions.warning_call_override != ValueId::NIL {
            Some(r_core::print::deparse(
                heap,
                interner,
                heap.conditions.warning_call_override,
            ))
        } else {
            heap.eval.contexts.last().and_then(|ctx| {
                if ctx.call == ValueId::NIL {
                    None
                } else {
                    Some(r_core::print::deparse(heap, interner, ctx.call))
                }
            })
        };
        heap.conditions
            .pending_warnings
            .push((text.to_string(), attribution));
    }
    Ok(())
}

/// The doTryCatch invocation synthesis exactly as GNU's tryCatchOne frame
/// arranges — primitive-raised conditions inside the guarded expression
/// attribute to the innermost closure frame GNU would have had.
fn synthesize_dotrycatch_call(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    let sym = |heap: &mut Heap, interner: &mut SymbolInterner, text: &str| {
        let id = interner.intern_symbol(text);
        heap.alloc(RObject::Symbol {
            name: id,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let do_sym = sym(heap, interner, "doTryCatch");
    let return_sym = sym(heap, interner, "return");
    let expr_sym = sym(heap, interner, "expr");
    let name_sym = sym(heap, interner, "name");
    let parentenv_sym = sym(heap, interner, "parentenv");
    let handler_sym = sym(heap, interner, "handler");
    let return_tail = heap.alloc(RObject::Pairlist {
        car: expr_sym,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let return_call = heap.alloc(RObject::Language {
        car: return_sym,
        cdr: return_tail,
        tag: ValueId::NIL,
    });
    let a4 = heap.alloc(RObject::Pairlist {
        car: handler_sym,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let a3 = heap.alloc(RObject::Pairlist {
        car: parentenv_sym,
        cdr: a4,
        tag: ValueId::NIL,
    });
    let a2 = heap.alloc(RObject::Pairlist {
        car: name_sym,
        cdr: a3,
        tag: ValueId::NIL,
    });
    let a1 = heap.alloc(RObject::Pairlist {
        car: return_call,
        cdr: a2,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: do_sym,
        cdr: a1,
        tag: ValueId::NIL,
    })
}

/// Build a simple condition object exactly as simpleError/simpleWarning
/// arrange — message and call slots in a named list, classed along the
/// inheritance chain.
fn build_simple_condition(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    call: ValueId,
    classes: &[&str],
) -> Result<ValueId, RSignal> {
    let message_obj = heap.alloc(RObject::String(vec![interner.intern_string(text)]));
    let condition = heap.alloc(RObject::List(vec![message_obj, call]));
    let names: Vec<_> = ["message", "call"]
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    let condition = copy_with_attrib(heap, interner, condition, "names", names_obj)?;
    let class_ids: Vec<_> = classes.iter().map(|c| interner.intern_string(c)).collect();
    let class_obj = heap.alloc(RObject::String(class_ids));
    Ok(copy_with_attrib(
        heap, interner, condition, "class", class_obj,
    )?)
}

/// Invoke a condition handler closure with the condition exactly as
/// tryCatchOne's value[[3L]](cond) application arranges.
fn invoke_condition_handler(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    handler: ValueId,
    condition: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Transparent-extent rooting exactly as the calling-handler firing
    // arranges: forcing and application are user-code windows, so the
    // condition rides a scoped frame across them.
    let invocation_roots = heap.eval.eval_roots.frame();
    invocation_roots.protect(condition);
    invocation_roots.protect(handler);
    invocation_roots.protect(caller_env);
    let handler = force_if_promise(heap, interner, handler)?;
    let (formals, body, closure_env) = match heap.object(handler) {
        Some(RObject::Closure { formals, body, env }) => (*formals, *body, *env),
        _ => return Err(EvalError::TypeError("condition handler must be a closure").into()),
    };
    let arg_node = heap.alloc(RObject::Pairlist {
        car: condition,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    r_core::eval::apply_closure_public(
        heap,
        interner,
        formals,
        body,
        closure_env,
        arg_node,
        caller_env,
    )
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
    let fired = fire_calling_handlers_classes(
        heap,
        interner,
        &["deprecatedWarning", "warning", "condition"],
        text,
        caller_env,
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
    let attribution = heap.eval.contexts.last().and_then(|ctx| {
        if ctx.call == ValueId::NIL {
            None
        } else {
            Some(r_core::print::deparse(heap, interner, ctx.call))
        }
    });
    heap.conditions
        .pending_warnings
        .push((text.to_string(), attribution));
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
    let inheritable: Vec<&str> = classes.to_vec();
    let matching: Vec<ValueId> = heap
        .conditions
        .calling_handlers
        .iter()
        .rev()
        .filter(|entry| {
            inheritable
                .iter()
                .any(|c| *c == interner.string_text(entry.class_name))
        })
        .map(|entry| entry.handler)
        .collect();
    if matching.is_empty() {
        return Ok(());
    }
    // Build the condition object once — every handler receives the same record.
    // Attribution exactly as GNU's findCall arranges: the innermost closure
    // activation's call answers conditionCall — primitive code inside the
    // activation reading the closure frame's call verbatim.
    let call_attr = if heap.conditions.warning_call_override != ValueId::NIL {
        heap.conditions.warning_call_override
    } else {
        heap.eval
            .contexts
            .last()
            .map(|ctx| ctx.call)
            .unwrap_or(ValueId::NIL)
    };
    let message_text = if condition_newline {
        format!("{text}\n")
    } else {
        text.to_string()
    };
    let message_obj = heap.alloc(RObject::String(vec![interner.intern_string(&message_text)]));
    let condition = heap.alloc(RObject::List(vec![message_obj, call_attr]));
    let names: Vec<_> = ["message", "call"]
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    let condition = copy_with_attrib(heap, interner, condition, "names", names_obj)?;
    let classes_vec: Vec<_> = inheritable
        .iter()
        .map(|c| interner.intern_string(c))
        .collect();
    let class_obj = heap.alloc(RObject::String(classes_vec));
    let condition = copy_with_attrib(heap, interner, condition, "class", class_obj)?;
    // The evaluator-transparent rooting discipline exactly as the core's
    // condition forms arrange: the condition object is this extent's only
    // heap temporary held across the handler applications — user code whose
    // loop safepoints can collect once the opaque veto lifts. The handlers
    // themselves ride the heap's intrinsic calling-handler root table for
    // the whole firing window, so the scoped frame covers exactly the
    // record every application must still answer afterwards.
    let firing_roots = heap.eval.eval_roots.frame();
    firing_roots.protect(condition);
    for handler in matching {
        apply_closure_value(heap, interner, handler, &[condition], caller_env)?;
    }
    Ok(())
}

/// stopifnot(...) — every argument must be all-TRUE; a passing call returns
/// NULL invisibly exactly as GNU, failures raise the argument-position error.
pub fn stopifnot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    for expr in raw.iter() {
        let v = eval(heap, interner, *expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        let all_true = match heap.object(v) {
            Some(RObject::Logical(vals)) => vals.iter().all(|x| *x == 1),
            _ => false,
        };
        if !all_true {
            // GNU's exact message discipline: the deparsed expression
            // with the singular or plural form keyed on its length.
            let deparsed = r_core::print::deparse(heap, interner, *expr);
            let len = match heap.object(v) {
                Some(RObject::Logical(vals)) => vals.len(),
                _ => 0,
            };
            let msg = if len <= 1 {
                format!("{} is not TRUE", deparsed)
            } else {
                format!("{} are not all TRUE", deparsed)
            };
            return Err(EvalError::Condition(msg).into());
        }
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

pub(super) fn warning_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU defers warnings to end-of-task: collapse every argument
    // paste0-style — vectors contribute every element, empties
    // nothing — buffer the text, and return NULL invisibly. The
    // harness drains the buffer into `Warning message:` blocks.
    // Transparent-extent rooting exactly as the core forms arrange:
    // dots splicing can rebuild the operand pairlist into nodes no
    // rooted expression reaches, and argument evaluation plus the
    // signaling extent are user-code windows.
    let warning_roots = heap.eval.eval_roots.frame();
    warning_roots.protect(args);
    warning_roots.protect(caller_env);
    let raw = raw_args(heap, args);
    let mut message = String::new();
    for expr in &raw {
        let evaluated = eval(heap, interner, *expr, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        for piece in string_vec(heap, interner, v) {
            if piece != "\0NA" {
                message.push_str(&piece);
            }
        }
        if let Some(text) = string_operand(heap, interner, v)
            && string_vec(heap, interner, v).is_empty()
        {
            message.push_str(&text);
        }
    }
    signal_warning(heap, interner, &message, caller_env)?;
    heap.eval.visible = false;
    // GNU's do_warning returns the message string itself — the
    // invisibility keeping it silent at top level exactly as
    // `v <- warning("w")` binding "w" arranges.
    let interned = interner.intern_string(&message);
    Ok(heap.alloc(RObject::String(vec![interned])))
}

pub(super) fn message_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // message(...) concatenates paste0-style and writes one line to
    // the message stream immediately — the harness merges streams
    // in order, so direct output exactly matches GNU's interleave.
    // Transparent-extent rooting exactly as warning's arm arranges.
    let message_roots = heap.eval.eval_roots.frame();
    message_roots.protect(args);
    message_roots.protect(caller_env);
    let raw = raw_args(heap, args);
    let mut text = String::new();
    for expr in &raw {
        let evaluated = eval(heap, interner, *expr, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        for piece in string_vec(heap, interner, v) {
            if piece != "\0NA" {
                text.push_str(&piece);
            }
        }
    }
    // GNU's simpleMessage carries the newline that message()
    // appends — conditionMessage answers text + "\n" exactly.
    let condition_text = format!("{}\n", text);
    fire_calling_handlers(heap, interner, "message", &condition_text, caller_env)?;
    if heap.conditions.message_suppressed == 0 {
        heap.emit(&text);
        heap.emit("\n");
    }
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
