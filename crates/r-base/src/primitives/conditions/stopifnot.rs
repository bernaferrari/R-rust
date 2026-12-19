use super::super::*;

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
            let mut seen = std::collections::HashSet::new();
            while cursor != ValueId::NIL && seen.insert(cursor) {
                let Some((car, next, _)) = pairlist_parts(heap, cursor) else {
                    break;
                };
                out.push((None, car));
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
    // first through the reverse context scan, matching GNU's behavior where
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
            // breakdown exactly as the R code's sprintf arranges: the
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
                // before the length test exactly as the R code's
                // nzchar filtering arranges.
                let mut positional: Vec<ValueId> = Vec::new();
                let mut cursor = *cdr;
                let mut had_names = false;
                let mut seen = std::collections::HashSet::new();
                while cursor != ValueId::NIL && seen.insert(cursor) {
                    let Some((car, next, tag)) = pairlist_parts(heap, cursor) else {
                        break;
                    };
                    let tag_text = pairlist_tag_text(heap, interner, tag);
                    if tag_text.is_empty() {
                        positional.push(car);
                    } else {
                        had_names = true;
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
                // exactly as the R code arranges.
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
