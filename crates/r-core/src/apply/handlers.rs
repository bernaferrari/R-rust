use super::conditions::{invoke_handler, register_handlers};
use crate::eval::{EvalError, EvalResult, RSignal, apply_closure_public, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

type TaggedEntries = Vec<(Option<String>, ValueId)>;

/// Split GNU's condition-form arguments into the expression operand
/// and the handler entries. These primitives expose the same user-visible
/// matching shape as GNU's closures: exact or unique partial `expr` names
/// bind before positional matching, while unmatched named operands ride
/// `...` as handlers even when they precede the expression positionally.
fn split_condition_entries(
    entries: TaggedEntries,
    form: &str,
) -> Result<(ValueId, TaggedEntries), RSignal> {
    let is_expr_tag = |tag: &Option<String>| {
        tag.as_deref().is_some_and(|name| {
            !name.is_empty() && "expr".starts_with(name) && name.len() <= "expr".len()
        })
    };
    let expr_index = entries
        .iter()
        .position(|(tag, _)| is_expr_tag(tag))
        .or_else(|| entries.iter().position(|(tag, _)| tag.is_none()))
        .ok_or_else(|| EvalError::Condition(format!("{form} requires an expression")))?;
    let expr = entries[expr_index].1;
    let mut handlers = entries;
    handlers.remove(expr_index);
    // GNU's list(...) names rules exactly: when every handler is
    // positional the names object is NULL and the public error fires. A
    // mixture instead receives empty-string names; empty classes register
    // no handler and are silently inert.
    if !handlers.is_empty()
        && handlers
            .iter()
            .all(|(tag, _)| tag.as_deref().unwrap_or("").is_empty())
    {
        return Err(EvalError::Condition(
            "condition handlers must be specified with a condition class".to_string(),
        )
        .into());
    }
    Ok((expr, handlers))
}

/// Collect a call's operands as (optional tag, unevaluated expression)
/// entries — the exact raw form the condition forms consume. Every
/// ValueId in the result remains reachable through the operand pairlist;
/// callers root that pairlist for the whole transparent extent.
fn tagged_entries(heap: &Heap, interner: &SymbolInterner, args: ValueId) -> TaggedEntries {
    let mut entries = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = crate::prim::pairlist_parts(heap, cursor) {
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
    entries
}

/// Wrap values as pre-forced promise arguments exactly as the registry's
/// application helper arranges — the receiver's formals bind directly.
pub(super) fn promise_args(
    heap: &mut Heap,
    values: &[(ValueId, ValueId)],
    env: ValueId,
) -> ValueId {
    let mut head = ValueId::NIL;
    for &(value, tag) in values.iter().rev() {
        let forced = heap.alloc(RObject::Promise {
            expr: value,
            env,
            value,
        });
        head = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: head,
            tag,
        });
    }
    head
}

/// Apply a closure value to already-computed argument values exactly as
/// the registry helper arranges. Restart handlers are closures in the
/// current user-visible model; non-closures keep the same NotCallable
/// answer rather than gaining a new dispatch path here.
fn apply_closure_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    values: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> EvalResult {
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let arg_node = promise_args(heap, values, caller_env);
            apply_closure_public(heap, interner, formals, body, env, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// Build GNU's restart record exactly as the registry implementation:
/// the six-field list carrying name, exit, handler, description, test,
/// interactive in exactly that order, classed as a restart.
pub fn build_restart_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    handler: ValueId,
) -> ValueId {
    let name_obj = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
    let desc_obj = heap.alloc(RObject::String(vec![interner.intern_string("")]));
    let false_obj = heap.alloc(RObject::Logical(vec![0]));
    // GNU identifies a restart by its exit environment, which remains
    // identical through shallow copies. NULL is reserved for top level.
    let exit = crate::env::new_environment(heap, ValueId::EMPTY_ENV);
    let fields = vec![name_obj, exit, handler, desc_obj, false_obj, false_obj];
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
    let with_names =
        crate::prim::copy_with_attrib(heap, interner, object, "names", names_obj).unwrap_or(object);
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("restart")]));
    crate::prim::copy_with_attrib(heap, interner, with_names, "class", class_obj)
        .unwrap_or(with_names)
}

/// Reconstruct the GNU implementation frame for a condition raised
/// inside an evaluator-transparent tryCatch or withRestarts.
pub(super) fn condition_frame_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    trailing: &[&str],
) -> ValueId {
    let sym = |heap: &mut Heap, interner: &mut SymbolInterner, text: &str| {
        let id = interner.intern_symbol(text);
        heap.alloc(RObject::Symbol {
            name: id,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let do_sym = sym(heap, interner, head);
    let return_sym = sym(heap, interner, "return");
    let expr_sym = sym(heap, interner, "expr");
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
    let mut tail = ValueId::NIL;
    for name in trailing.iter().rev() {
        let car = sym(heap, interner, name);
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag: ValueId::NIL,
        });
    }
    let a1 = heap.alloc(RObject::Pairlist {
        car: return_call,
        cdr: tail,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: do_sym,
        cdr: a1,
        tag: ValueId::NIL,
    })
}

/// `tryCatch(expr, error = handler)` — the evaluator-transparent port of
/// the registry implementation. The guarded expression evaluates through
/// the evaluator without an opaque primitive guard, while the scoped frame
/// covers the operand pairlist and every condition/handler object that must
/// survive collections reachable from the body or handler evaluations.
pub fn trycatch_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    let result = trycatch_extent(heap, interner, args, caller_env, call_expr, &frame);
    heap.eval.primitive_call = saved_call;
    result
}

/// The tryCatch extent proper — byte-exact registry semantics with the
/// rooting obligations spelled out at every nested-evaluation boundary.
fn trycatch_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    let (expr, handler_entries) = split_condition_entries(entries, "tryCatch")?;
    let handlers = register_handlers(
        heap,
        interner,
        &handler_entries,
        caller_env,
        frame,
        true,
        call_expr,
    )?;
    let depth = heap.conditions.calling_handlers.len();
    heap.conditions
        .calling_handlers
        .extend_from_slice(&handlers);
    let result = eval(heap, interner, expr, caller_env);
    heap.conditions.calling_handlers.truncate(depth);
    let mut outcome = match result {
        Err(RSignal::RestartInvoke { id, args })
            if handlers.iter().any(|entry| entry.exit == Some(id)) =>
        {
            heap.conditions.error_call = ValueId::NIL;
            heap.conditions.error_traceback = Default::default();
            heap.conditions.error_before_entry = false;
            let handler = handlers
                .iter()
                .find(|entry| entry.exit == Some(id))
                .unwrap()
                .handler;
            invoke_handler(heap, interner, handler, args[0].0, caller_env)
        }
        other => other,
    };
    if let Some((_, cleanup)) = handler_entries
        .iter()
        .find(|(name, _)| name.as_deref() == Some("finally"))
    {
        crate::eval::protect_eval_result_payload(frame, &outcome);
        let _pending = heap.hold_pending_error(&mut outcome);
        let visible = heap.eval.visible;
        eval(heap, interner, *cleanup, caller_env)?;
        heap.eval.visible = visible;
    }
    outcome
}

/// `withCallingHandlers(expr, ...)` — register condition-class handlers
/// for the transparent dynamic extent. Registration order and error
/// propagation are byte-exact with the registry implementation; the body
/// itself evaluates without the opaque veto while the heap-owned handler
/// chain remains an intrinsic root authority.
pub fn with_calling_handlers_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    // Keep one traceback entry per dynamic invocation, independent of
    // the number of registered classes. As in eval_form, the expression
    // still evaluates in the caller and the form owns no closure frame.
    let nargs = crate::prim::raw_args(heap, args).len();
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: ValueId::NIL,
        call: call_expr,
        closure: ValueId::NIL,
        nargs,
        callenv: caller_env,
        supplied: ValueId::NIL,
        srcref: heap.eval.current_srcref,
    });
    let result = with_calling_handlers_extent(heap, interner, args, caller_env, call_expr, &frame);
    heap.eval.contexts.pop();
    heap.eval.primitive_call = saved_call;
    result
}

fn with_calling_handlers_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    let (expr, handler_entries) = split_condition_entries(entries, "withCallingHandlers")?;
    let handlers = register_handlers(
        heap,
        interner,
        &handler_entries,
        caller_env,
        frame,
        false,
        call_expr,
    )?;
    let depth = heap.conditions.calling_handlers.len();
    heap.conditions.calling_handlers.extend(handlers);
    let result = eval(heap, interner, expr, caller_env);
    heap.conditions.calling_handlers.truncate(depth);
    result
}

/// `withRestarts(expr, ...)` — register tagged restart handlers for the
/// transparent dynamic extent. The restart objects and handlers already
/// ride the heap's intrinsic roots while registered; the scoped frame
/// additionally covers the popped frame entries and invocation payload
/// across the handler application itself.
pub fn with_restarts_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    let result = with_restarts_extent(heap, interner, args, caller_env, &frame);
    heap.eval.primitive_call = saved_call;
    result
}

fn with_restarts_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    if entries.is_empty() {
        return Err(EvalError::TypeError("withRestarts requires an expression").into());
    }
    let expr_index = entries
        .iter()
        .position(|(tag, _)| {
            tag.as_deref().is_some_and(|name| {
                !name.is_empty() && "expr".starts_with(name) && name.len() <= "expr".len()
            })
        })
        .or_else(|| entries.iter().position(|(tag, _)| tag.is_none()))
        .unwrap_or(0);
    let expr = entries[expr_index].1;
    let depth_before = heap.conditions.restart_stack.len();
    // Evaluate specifications in source order before installing any
    // restart. A later failing specification must not leak earlier ones.
    let mut pending = Vec::new();
    for (tag, car) in entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| (index != expr_index).then_some(entry))
    {
        let Some(name) = tag else { continue };
        let handler_evaluated = eval(heap, interner, *car, caller_env)?;
        let handler = force_if_promise(heap, interner, handler_evaluated)?;
        frame.protect(handler);
        let object = build_restart_object(heap, interner, name, handler);
        frame.protect(object);
        let id = heap.conditions.next_restart_id.max(1);
        heap.conditions.next_restart_id = id + 1;
        pending.push(crate::heap::RestartEntry {
            id,
            handler,
            object,
        });
    }
    let call = if pending.is_empty() {
        heap.eval.primitive_call
    } else {
        frame.protect(condition_frame_call(
            heap,
            interner,
            "doWithOneRestart",
            &["restart"],
        ))
    };
    let context = crate::heap::RestartContext {
        context_depth: heap.eval.contexts.len(),
        handler_depth: heap.conditions.calling_handlers.len(),
        call,
    };
    let previous = heap.conditions.restart_context.replace(context);
    // withRestartList wraps the last specification around the first.
    heap.conditions
        .restart_stack
        .extend(pending.into_iter().rev());
    let mut result = eval(heap, interner, expr, caller_env);
    // Remove each extent before running its handler. Later siblings
    // are still in scope if an earlier handler invokes another restart.
    // Do not propagate errors until all entries and metadata are removed.
    while heap.conditions.restart_stack.len() > depth_before {
        let entry = heap
            .conditions
            .restart_stack
            .pop()
            .expect("non-empty restart stack");
        if let Err(RSignal::RestartInvoke { id, args }) = &result
            && *id == entry.id
        {
            crate::eval::protect_eval_result_payload(frame, &result);
            result = apply_closure_value(heap, interner, entry.handler, args, caller_env);
        }
    }
    heap.conditions.restart_context = previous;
    let value = frame.protect(result?);
    force_if_promise(heap, interner, value)
}
