use crate::eval::{
    EvalError, EvalResult, RSignal, eval, force_if_promise, match_fixed_arguments,
    promise_expression, read_active_binding,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// Match the arguments of `substitute(expr, env)` without forcing `expr`.
/// Keep the original call and actuals live while evaluating `env`.
pub fn substitute_form(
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
    let result = substitute_extent(heap, interner, args, caller_env, &frame);
    heap.eval.primitive_call = saved_call;
    if result.is_ok() {
        // The registry's central visibility discipline marks substitute
        // visible after a successful call; interception must not inherit
        // whatever the env operand's evaluation left in the flag.
        heap.eval.visible = true;
    }
    result
}

fn substitute_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let [expr, env] = match_fixed_arguments(heap, interner, args, ["expr", "env"])?;
    let expr = expr.unwrap_or(ValueId::MISSING);
    let env_value = match env {
        Some(ValueId::MISSING) | None => caller_env,
        Some(env_expr) => {
            let evaluated = eval(heap, interner, env_expr, caller_env)?;
            force_if_promise(heap, interner, evaluated)?
        }
    };
    if !matches!(
        env_value,
        ValueId::NIL | ValueId::EMPTY_ENV | ValueId::BASE_ENV | ValueId::GLOBAL_ENV
    ) && !matches!(
        heap.object(env_value),
        Some(
            RObject::Nil
                | RObject::List(_)
                | RObject::Pairlist { .. }
                | RObject::Environment { .. }
        )
    ) {
        return Err(EvalError::TypeError("invalid environment specified").into());
    }
    frame.protect(env_value);
    // do_substitute wraps its input in a single cell, so a bare ...
    // contributes only the first promise expression, or NULL for no dots.
    if is_dots(heap, interner, expr) {
        return Ok(match dots(heap, interner, env_value)? {
            None => expr,
            Some(cells) => cells
                .first()
                .map_or(ValueId::NIL, |&(value, _)| promise_expression(heap, value)),
        });
    }
    substitute_in_tree(heap, interner, expr, env_value)
}

/// The first matching name wins for both list representations. Read the
/// source in place so looking up a symbol never clones the entire list.
fn replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    symbol: crate::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(object) = heap.object(env) else {
        return Ok(None);
    };
    Ok(match object {
        RObject::List(items) => {
            let names = crate::attrib::get_attrib(heap, interner, env, "names");
            let Some(RObject::String(names)) = names.and_then(|id| heap.object(id)) else {
                return Ok(None);
            };
            let target = interner.symbol_name(symbol);
            names
                .iter()
                .zip(items)
                .find_map(|(&name, &value)| (interner.string_text(name) == target).then_some(value))
        }
        RObject::Pairlist { .. } => {
            let mut cursor = env;
            let mut cycle = crate::prim::CycleGuard::new(cursor);
            while let Some((value, next, tag)) = crate::prim::pairlist_parts(heap, cursor) {
                if matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if *name == symbol)
                {
                    return Ok(Some(value));
                }
                if cycle.step_is_cycle(next) {
                    break;
                }
                cursor = next;
            }
            None
        }
        // GNU leaves global variables untouched and substitutes a local
        // promise's unevaluated expression, even if it has been forced.
        RObject::Environment { .. } if Some(env) != heap.packages.global_env_id => {
            let Some(binding) = crate::env::lookup_in_frame(heap, env, symbol) else {
                return Ok(None);
            };
            if binding.active {
                Some(read_active_binding(heap, interner, binding.value)?)
            } else if binding.value == ValueId::UNBOUND {
                None
            } else {
                Some(promise_expression(heap, binding.value))
            }
        }
        _ => None,
    })
}

fn is_dots(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    matches!(heap.object(value), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
}

type Cells = Vec<(ValueId, ValueId)>;

/// Substitution only searches the supplied frame. A missing dots binding
/// preserves the symbol, while an empty one removes its cell entirely.
fn dots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
) -> Result<Option<Cells>, RSignal> {
    if Some(env) == heap.packages.global_env_id {
        return Ok(None);
    }
    if let Some(cells) = crate::eval::dots_cells_in(heap, interner, env, false) {
        return Ok(Some(cells));
    }
    let sym = interner.intern_symbol("...");
    match replacement(heap, interner, env, sym)? {
        None => Ok(None),
        Some(ValueId::NIL | ValueId::MISSING) => Ok(Some(Vec::new())),
        Some(_) => Err(EvalError::TypeError("'...' used in an incorrect context").into()),
    }
}

/// Shared by substitute and methods::substituteDirect. An active binding
/// may run arbitrary R code, including a collection, or signal an error.
pub fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(expr);
    roots.protect(env);
    substitute_value(heap, interner, expr, env)
}

fn substitute_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> EvalResult {
    let expr = promise_expression(heap, expr);
    let Some(&RObject::Language { .. }) = heap.object(expr) else {
        if let Some(&RObject::Symbol { name, .. }) = heap.object(expr) {
            return Ok(replacement(heap, interner, env, name)?.unwrap_or(expr));
        }
        return Ok(expr);
    };
    if crate::eval::traversal_stack_remaining(heap) == 0 {
        return Err(EvalError::NodeStackOverflow.into());
    }
    // Visit siblings iteratively and in source order. Each completed
    // argument must survive any active bindings read by its successors.
    let roots = heap.eval.eval_roots.frame();
    let mut output = Cells::new();
    let mut language = true;
    let mut cursor = expr;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(&(RObject::Language { car, cdr, tag } | RObject::Pairlist { car, cdr, tag })) =
        heap.object(cursor)
    {
        if is_dots(heap, interner, car) {
            if let Some(cells) = dots(heap, interner, env)? {
                // Dots promises belong to the caller. Never substitute
                // inside their expressions again in this frame.
                if cursor == expr {
                    language = false;
                }
                for (value, tag) in cells {
                    output.push((
                        roots.protect(promise_expression(heap, value)),
                        roots.protect(tag),
                    ));
                }
            } else {
                output.push((car, ValueId::NIL));
            }
        } else {
            let value = substitute_value(heap, interner, car, env)?;
            output.push((roots.protect(value), tag));
        }
        cursor = cdr;
        if cursor == ValueId::NIL {
            break;
        }
        if cycle.step_is_cycle(cursor) {
            return Err(EvalError::TypeError("cyclic call in substitution").into());
        }
    }
    let mut tail = ValueId::NIL;
    for (i, (car, tag)) in output.into_iter().enumerate().rev() {
        tail = heap.alloc(if language && i == 0 {
            RObject::Language {
                car,
                cdr: tail,
                tag,
            }
        } else {
            RObject::Pairlist {
                car,
                cdr: tail,
                tag,
            }
        });
    }
    Ok(tail)
}
