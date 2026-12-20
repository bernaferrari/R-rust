use crate::eval::{EvalError, EvalResult, eval, force_if_promise};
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
    let actuals = crate::prim::collect_arg_items(heap, args);
    let formals = ["expr", "env"];
    let mut bound: [Option<ValueId>; 2] = [None, None];
    let mut exact_taken = [false; 2];
    let mut partial_taken = [false; 2];
    let mut used = vec![false; actuals.len()];
    // Pass 1: exact names.
    for (ai, &(tag, car)) in actuals.iter().enumerate() {
        if let Some(tag) = tag.map(|sym| interner.symbol_name(sym))
            && let Some(fi) = formals.iter().position(|f| *f == tag)
        {
            if exact_taken[fi] {
                return Err(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    formals[fi]
                ))
                .into());
            }
            bound[fi] = Some(car);
            exact_taken[fi] = true;
            used[ai] = true;
        }
    }
    // Pass 2: partial matching among non-exact-bound formals.
    for (ai, &(tag, car)) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        if let Some(tag) = tag.map(|sym| interner.symbol_name(sym)) {
            if tag.is_empty() {
                continue;
            }
            let matches: Vec<usize> = (0..2)
                .filter(|&fi| !exact_taken[fi] && formals[fi].starts_with(tag))
                .collect();
            if matches.len() > 1 {
                return Err(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    ai + 1
                ))
                .into());
            }
            if matches.len() == 1 {
                let fi = matches[0];
                if partial_taken[fi] {
                    return Err(EvalError::Condition(format!(
                        "formal argument \"{}\" matched by multiple actual arguments",
                        formals[fi]
                    ))
                    .into());
                }
                bound[fi] = Some(car);
                partial_taken[fi] = true;
                used[ai] = true;
            }
        }
    }
    // Pass 3: untagged actuals fill unbound formals in order.
    for (ai, &(tag, car)) in actuals.iter().enumerate() {
        if used[ai] || tag.is_some() {
            continue;
        }
        if let Some(fi) = (0..2).find(|&fi| bound[fi].is_none()) {
            bound[fi] = Some(car);
            used[ai] = true;
        }
    }
    // Leftovers error with their deparsed actuals exactly as GNU.
    for (ai, &(tag, car)) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        let rendered = crate::print::deparse(heap, interner, car);
        let detail = match tag.map(|sym| interner.symbol_name(sym)) {
            Some(tag) => format!("{tag} = {rendered}"),
            None => rendered,
        };
        return Err(EvalError::Condition(format!("unused argument ({detail})")).into());
    }
    let expr = bound[0].unwrap_or(ValueId::NIL);
    if let Some(expr) = bound[0] {
        frame.protect(expr);
    }
    // The environment argument evaluates exactly as any argument does.
    let env_value = match bound[1] {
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
    // GNU substitutes the expression as a one-cell list and returns
    // its CAR. Bare dots contribute the first unevaluated expression.
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr)
        && interner.symbol_name(*name) == "..."
        && matches!(heap.object(env_value), Some(RObject::Environment { .. }))
        && let Some(binding) = crate::env::lookup_in_frame(heap, env_value, *name)
    {
        let mut value = match heap.object(binding.value) {
            Some(RObject::Pairlist { car, .. }) => *car,
            _ => return Ok(ValueId::NIL),
        };
        while let Some(RObject::Promise { expr, .. }) = heap.object(value) {
            value = crate::eval::unwrap_bytecode_expr(heap, *expr);
        }
        return Ok(value);
    }
    Ok(substitute_in_tree(heap, interner, expr, env_value))
}

/// The first matching name wins for both list representations. Read the
/// source in place so looking up a symbol never clones the entire list.
fn replacement(
    heap: &Heap,
    interner: &SymbolInterner,
    env: ValueId,
    symbol: crate::intern::SymId,
) -> Option<ValueId> {
    match heap.object(env)? {
        RObject::List(items) => {
            let names = crate::attrib::get_attrib(heap, interner, env, "names")?;
            let RObject::String(names) = heap.object(names)? else {
                return None;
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
                    return Some(value);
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
            let value = crate::env::lookup_in_frame(heap, env, symbol)?.value;
            match heap.object(value) {
                Some(RObject::Promise { expr, .. }) => {
                    Some(crate::eval::unwrap_bytecode_expr(heap, *expr))
                }
                _ => (value != ValueId::UNBOUND).then_some(value),
            }
        }
        _ => None,
    }
}

/// Shared tree walk for `substitute` and methods' `substituteDirect`.
pub fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> ValueId {
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr) {
        return replacement(heap, interner, env, *name).unwrap_or(expr);
    }
    if let Some(RObject::Language { car, cdr, tag }) = heap.object(expr).cloned() {
        if cdr == ValueId::NIL
            && matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
            && crate::eval::dots_cells(heap, interner, env).is_some()
        {
            let dots = heap.alloc(RObject::Pairlist { car, cdr, tag });
            return substitute_in_tree(heap, interner, dots, env);
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Language {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    if let Some(RObject::Pairlist { car, cdr, tag, .. }) = heap.object(expr).cloned() {
        // substitute() splices a bare ... cell into the surrounding
        // pairlist exactly as GNU's dots capture arranges. Promise cells
        // contribute their unevaluated expressions.
        let is_dots = matches!(heap.object(car), Some(RObject::Symbol { name, .. })
            if interner.symbol_name(*name) == "...");
        if is_dots
            && matches!(heap.object(env), Some(RObject::Environment { .. }))
            && let Some(cells) = crate::eval::dots_cells(heap, interner, env)
        {
            let new_cdr = substitute_in_tree(heap, interner, cdr, env);
            let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
            for (dot_car, dot_tag) in cells {
                // GNU's substituteList(h, R_NilValue) (`coerce.c:2866`):
                // splice each dot promise's unevaluated expression directly
                // without re-substituting in `env` (which would recurse
                // infinitely when a dot expression itself contains `...`).
                let mut value = dot_car;
                while let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(value)
                {
                    if *promise_expr == ValueId::MISSING {
                        break;
                    }
                    value = crate::eval::unwrap_bytecode_expr(heap, *promise_expr);
                }
                expanded.push((value, dot_tag));
            }
            let mut tail = new_cdr;
            for (expanded_car, expanded_tag) in expanded.iter().rev() {
                tail = heap.alloc(RObject::Pairlist {
                    car: *expanded_car,
                    cdr: tail,
                    tag: *expanded_tag,
                });
            }
            return tail;
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Pairlist {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    expr
}
