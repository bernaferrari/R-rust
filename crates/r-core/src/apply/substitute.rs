use crate::eval::{EvalError, EvalResult, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// `substitute(expr, env)` — the evaluator-transparent port of the
/// registry's matchArgs logic and tree substitution. Only the env
/// operand evaluates; the expression itself remains unevaluated exactly
/// as GNU. Rooted coverage protects the unevaluated actuals and the
/// evaluated environment across that one evaluation window.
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
    struct Actual {
        car: ValueId,
        tag: Option<String>,
        index: usize,
    }
    let mut actuals = Vec::new();
    let mut cursor = args;
    let mut index = 0usize;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while cursor != ValueId::NIL {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        actuals.push(Actual {
            car,
            tag: tag_name,
            index,
        });
        index += 1;
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
        if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            actuals.truncate(unique_len);
            break;
        }
    }
    let formals = ["expr", "env"];
    let mut bound: [Option<ValueId>; 2] = [None, None];
    let mut exact_taken = [false; 2];
    let mut partial_taken = [false; 2];
    let mut used = vec![false; actuals.len()];
    // Pass 1: exact names.
    for (ai, actual) in actuals.iter().enumerate() {
        if let Some(tag) = &actual.tag
            && let Some(fi) = formals.iter().position(|f| *f == tag)
        {
            if exact_taken[fi] || partial_taken[fi] || bound[fi].is_some() {
                return Err(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    formals[fi]
                ))
                .into());
            }
            bound[fi] = Some(actual.car);
            exact_taken[fi] = true;
            used[ai] = true;
        }
    }
    // Pass 2: partial matching among non-exact-bound formals.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        if let Some(tag) = &actual.tag {
            if tag.is_empty() {
                continue;
            }
            let matches: Vec<usize> = (0..2)
                .filter(|&fi| !exact_taken[fi] && formals[fi].starts_with(tag.as_str()))
                .collect();
            if matches.len() > 1 {
                return Err(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    actual.index + 1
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
                bound[fi] = Some(actual.car);
                partial_taken[fi] = true;
                used[ai] = true;
            }
        }
    }
    // Pass 3: untagged actuals fill unbound formals in order.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] || actual.tag.is_some() {
            continue;
        }
        if let Some(fi) = (0..2).find(|&fi| bound[fi].is_none()) {
            bound[fi] = Some(actual.car);
            used[ai] = true;
        }
    }
    // Leftovers error with their deparsed actuals exactly as GNU.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        let rendered = crate::print::deparse(heap, interner, actual.car);
        let detail = match &actual.tag {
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
        Some(env_expr) => {
            let evaluated = eval(heap, interner, env_expr, caller_env)?;
            let forced = force_if_promise(heap, interner, evaluated)?;
            frame.protect(forced);
            forced
        }
        None => caller_env,
    };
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

/// Recursive symbol substitution through a language tree — symbols named
/// in the environment list replace with their values exactly as GNU's
/// substitute; everything else rebuilds structurally. This is byte-exact
/// with the registry implementation, including dots promise splicing.
fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> ValueId {
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr) {
        let text = interner.symbol_name(*name).to_string();
        if let Some(RObject::List(items)) = heap.object(env) {
            let names = crate::attrib::get_attrib(heap, interner, env, "names")
                .map(|id| crate::attrib::string_vec(heap, interner, id))
                .unwrap_or_default();
            for (i, item) in items.clone().iter().enumerate() {
                if names.get(i).map(|n| n == &text).unwrap_or(false) {
                    return *item;
                }
            }
        }
        // GNU's frame semantics (coerce.c): in R_GlobalEnv symbols are left
        // untouched; in any other environment a promise substitutes its
        // unevaluated expression, and any other bound value substitutes
        // directly.
        if matches!(heap.object(env), Some(RObject::Environment { .. }))
            && Some(env) != heap.packages.global_env_id
        {
            let sym = interner.intern_symbol(&text);
            if let Some(binding) = crate::env::lookup_in_frame(heap, env, sym) {
                if let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(binding.value)
                {
                    return crate::eval::unwrap_bytecode_expr(heap, *promise_expr);
                } else if binding.value != ValueId::UNBOUND {
                    // A missing formal binds R_MissingArg, which GNU's
                    // substitute returns as-is: the empty symbol.
                    return binding.value;
                }
            }
        }
        return expr;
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
