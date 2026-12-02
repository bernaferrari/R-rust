use super::{promise_args, synthesize_dotrycatch_call};
use crate::attrib::{get_attrib, string_vec};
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
) -> Result<Vec<CallingHandlerEntry>, RSignal> {
    let mut handlers = Vec::new();
    for (name, expr) in entries {
        let class = name
            .as_deref()
            .ok_or(EvalError::TypeError("condition handlers must be named"))?;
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
    if heap
        .conditions
        .calling_handlers
        .iter()
        .rev()
        .find(|entry| entry.exit.is_some())
        .is_some_and(|entry| heap.eval.contexts.len() <= entry.context_depth)
    {
        return synthesize_dotrycatch_call(heap, names);
    }
    heap.eval
        .contexts
        .last()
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
    let mut fields = vec!["message", "call"];
    let message = heap.alloc(RObject::String(vec![names.intern_string(text)]));
    let mut values = vec![message, call];
    if let Some((name, mode)) = lookup {
        fields.extend(["name", "mode"]);
        values.push(heap.alloc(RObject::Symbol {
            name: names.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        }));
        values.push(heap.alloc(RObject::String(vec![names.intern_string(mode)])));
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
    let classes = get_attrib(heap, names, condition, "class")
        .map(|v| string_vec(heap, names, v))
        .unwrap_or_default();
    let mut local = std::mem::take(&mut heap.conditions.calling_handlers);
    let mut global = std::mem::take(&mut heap.conditions.global_handlers);
    for entry in local.iter().chain(&global) {
        root.protect(entry.handler);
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
        if !classes
            .iter()
            .any(|c| c == names.string_text(entry.class_name))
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

pub(crate) fn signal_eval_error(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    error: EvalError,
    expr: ValueId,
    env: ValueId,
) -> EvalResult {
    let call = if heap.conditions.error_call != ValueId::NIL {
        heap.conditions.error_call
    } else {
        condition_call(heap, names)
    };
    let condition = match &error {
        EvalError::UnboundVariable(name) => {
            let function = matches!(heap.object(expr), Some(RObject::Language {car,..}) if matches!(heap.object(*car),Some(RObject::Symbol{name: head,..}) if names.symbol_name(*head)==name));
            if function {
                make_condition(
                    heap,
                    names,
                    &format!("could not find function \"{name}\""),
                    call,
                    &[
                        "functionNotFoundError",
                        "objectNotFoundError",
                        "error",
                        "condition",
                    ],
                    Some((name, "function")),
                )?
            } else {
                make_condition(
                    heap,
                    names,
                    &format!("object '{name}' not found"),
                    call,
                    &["objectNotFoundError", "error", "condition"],
                    Some((name, "any")),
                )?
            }
        }
        other => {
            let message = match other {
                EvalError::Condition(text) => text.clone(),
                EvalError::TypeError(text) => text.to_string(),
                EvalError::MissingArgument(name) => {
                    format!("argument \"{name}\" is missing, with no default")
                }
                other => format!("{other:?}"),
            };
            make_condition(
                heap,
                names,
                &message,
                call,
                &["simpleError", "error", "condition"],
                None,
            )?
        }
    };
    signal_condition(heap, names, condition, env)?;
    heap.conditions.error_signaled = true;
    Err(error.into())
}
