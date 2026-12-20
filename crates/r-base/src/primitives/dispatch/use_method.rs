//! `UseMethod()` dispatch primitive and formal-argument object selection.

use super::super::*;
use super::s3_lookup::{
    dispatch_classes, first_frame_value, lookup_method_function_in_chain, s3_apply,
    s3_apply_args_named,
};

fn is_package_non_s3_method(
    heap: &Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    method_name: &str,
) -> bool {
    let Some(RObject::Closure { env, .. }) = heap.object(method) else {
        return false;
    };
    let env = *env;
    if Some(env) == heap.packages.base_namespace_id || Some(env) == heap.packages.base_env_id {
        return matches_non_s3_table("base", method_name);
    }
    if let Some(pkg) = heap
        .packages
        .package_registry
        .iter()
        .find_map(|(k, &v)| (v == env).then_some(k.as_str()))
    {
        return matches_non_s3_table(pkg, method_name);
    }
    let info_sym = interner.intern_symbol(".__NAMESPACE__.");
    let Some(info) = r_core::env::lookup_in_frame(heap, env, info_sym) else {
        return false;
    };
    let spec_sym = interner.intern_symbol("spec");
    let Some(spec) = r_core::env::lookup_in_frame(heap, info.value, spec_sym) else {
        return false;
    };
    let Some(RObject::String(vals)) = heap.object(spec.value) else {
        return false;
    };
    let Some(&name_id) = vals.first() else {
        return false;
    };
    let pkg = interner.string_text(name_id).to_owned();
    matches_non_s3_table(&pkg, method_name)
}

fn matches_non_s3_table(pkg: &str, method_name: &str) -> bool {
    match pkg {
        "base" => matches!(
            method_name,
            "all.equal"
                | "all.names"
                | "all.vars"
                | "as.data.frame.vector"
                | "format.info"
                | "format.pval"
                | "max.col"
                | "qr.Q"
                | "qr.R"
                | "qr.X"
                | "qr.coef"
                | "qr.fitted"
                | "qr.qty"
                | "qr.qy"
                | "qr.resid"
                | "qr.solve"
                | "rep.int"
                | "seq.int"
                | "sort.int"
                | "sort.list"
        ),
        "stats" => matches!(
            method_name,
            "anova.lmlist"
                | "expand.model.frame"
                | "fitted.values"
                | "influence.measures"
                | "lag.plot"
                | "qr.influence"
                | "t.test"
                | "plot.spec.phase"
                | "plot.spec.coherency"
        ),
        "utils" => matches!(
            method_name,
            "close.socket" | "flush.console" | "update.packages"
        ),
        "graphics" => matches!(
            method_name,
            "close.screen"
                | "plot.design"
                | "plot.new"
                | "plot.window"
                | "plot.xy"
                | "split.screen"
        ),
        "grDevices" => method_name == "boxplot.stats",
        _ => false,
    }
}

/// GNU objects.c's GetObject exactly: the dispatch object comes from the
/// generic activation's original `promargs`, never from the generic frame's
/// current bindings. The first formal is exact-matched, then partial-matched,
/// then filled by the first untagged actual; when none of those applies GNU
/// falls back to the first supplied actual. Re-reading the frame here is not
/// merely a lookup shortcut — assignment inside the generic replaces the frame
/// binding, while UseMethod must still dispatch on and forward the caller's
/// original promise.
fn usemethod_dispatch_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    supplied: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let mut supplied_cells = Vec::new();
    let mut cursor = supplied;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        supplied_cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if supplied_cells.is_empty() {
        return Ok(None);
    }

    let first_formal = pairlist_parts(heap, formals).map(|(_, _, tag)| tag);
    let formal_sym = first_formal.and_then(|tag| match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(*name),
        _ => None,
    });
    let dots_sym = interner.intern_symbol("...");
    let mut selected = if formal_sym.is_none_or(|sym| sym == dots_sym) {
        Some(supplied_cells[0].0)
    } else {
        None
    };

    if let Some(formal) = formal_sym.filter(|sym| *sym != dots_sym) {
        let formal_name = interner.symbol_name(formal).to_string();
        let tag_name = |heap: &Heap, tag: ValueId| -> Option<String> {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        let multiple = || {
            RSignal::error(EvalError::Condition(format!(
                "formal argument \"{}\" matched by multiple actual arguments",
                formal_name
            )))
        };

        // Exact matches first. GNU scans the original promargs in caller
        // order and treats a second exact actual as a matching error.
        let mut found: Option<ValueId> = None;
        let mut multiple_exact = false;
        for (car, tag) in &supplied_cells {
            if tag_name(heap, *tag).as_deref() == Some(formal_name.as_str()) {
                if found.is_some() {
                    multiple_exact = true;
                    break;
                }
                found = Some(*car);
            }
        }
        if multiple_exact {
            return Err(multiple());
        }

        // Partial matching uses the actual tag as a prefix of the first
        // formal's name exactly as pmatch(tag, actual, exact = FALSE).
        if found.is_none() {
            let mut multiple_partial = false;
            for (car, tag) in &supplied_cells {
                let Some(actual) = tag_name(heap, *tag) else {
                    continue;
                };
                if actual.is_empty() || !formal_name.starts_with(&actual) {
                    continue;
                }
                if found.is_some() {
                    multiple_partial = true;
                    break;
                }
                found = Some(*car);
            }
            if multiple_partial {
                return Err(multiple());
            }
        }

        // Positional fallback: the first untagged actual, irrespective of
        // where it appears in the supplied argument list.
        if found.is_none() {
            found = supplied_cells
                .iter()
                .find(|(_, tag)| *tag == ValueId::NIL)
                .map(|(car, _)| *car);
        }
        // GNU's final fallback is simply CAR(promargs): even a tagged first
        // actual dispatches when no positional candidate exists.
        if found.is_none() {
            found = Some(supplied_cells[0].0);
        }
        selected = found;
    }

    let Some(cell) = selected else {
        return Ok(None);
    };
    if cell == ValueId::MISSING {
        return Ok(Some(cell));
    }
    force_if_promise(heap, interner, cell).map(Some)
}

/// UseMethod(generic, object) — walk the object's class vector for
/// `<generic>.<class>` in the method-lookup chain, fall back to `.default`,
/// and apply with dispatch state pushed for NextMethod exactly as GNU.
pub fn usemethod_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = {
        let _matching = heap.enter_opaque_primitive();
        eval_matched_args(heap, interner, args, caller_env, &["generic", "object"])?
    };
    let generic = match matched[0] {
        Some(v) => string_operand(heap, interner, v).unwrap_or_default(),
        None => return Err(EvalError::TypeError("UseMethod requires a generic name").into()),
    };
    // The generic activation's context is the sole authority for both
    // dispatch-object selection and method forwarding. `supplied` is GNU's
    // cptr->promargs: original caller-order promises with their
    // original tags. In particular, assignments the generic made before
    // UseMethod must not leak into either channel.
    let generic_context = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
        .map(|ctx| (ctx.closure, ctx.callenv, ctx.supplied));
    let generic_formals = generic_context
        .and_then(|(closure, _, _)| heap.object(closure))
        .and_then(|object| match object {
            RObject::Closure { formals, .. } => Some(*formals),
            _ => None,
        });
    let supplied = generic_context.map(|(_, _, supplied)| supplied);
    // The generic name is now owned. Its activation owns the formal
    // list and supplied promises, so forcing the implicit receiver can
    // collect, even when the generic is print() around a long expression.
    let roots = heap.eval.eval_roots.frame();
    if let Some((closure, callenv, supplied)) = generic_context {
        roots.protect(closure);
        roots.protect(callenv);
        roots.protect(supplied);
    }
    let object = match matched[1] {
        Some(v) => v,
        None => {
            let object = match (generic_formals, supplied) {
                (Some(formals), Some(promargs)) => {
                    usemethod_dispatch_object(heap, interner, formals, promargs)?
                }
                _ => first_frame_value(heap, caller_env)
                    .map(|binding| force_if_promise(heap, interner, binding))
                    .transpose()?,
            };
            object
                .or_else(|| {
                    // GNU's zero-argument generic still enters the method walk
                    // with NULL as its dispatch object; the absent-context case
                    // is the lone no-object error.
                    (generic_formals.is_some() && supplied.is_some()).then_some(ValueId::NIL)
                })
                .ok_or(EvalError::TypeError(
                    "UseMethod has no object to dispatch on",
                ))?
        }
    };
    roots.protect(object);
    let selection = heap.enter_opaque_primitive();
    let classes = dispatch_classes(heap, interner, object)?;
    let mut candidates: Vec<String> = classes.clone();
    candidates.push("default".to_string());
    // UseMethod executes inside the generic's freshly created frame. Method
    // lookup nevertheless starts in the environment that invoked the
    // generic — the ContextFrame callenv — which is what makes a method
    // defined inside local({ ... }) visible exactly as GNU arranges. The
    // generic frame itself is only the fallback lexical chain.
    let invocation_env = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
        .map(|ctx| ctx.callenv)
        .unwrap_or(caller_env);
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let method_table = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|c| c.frame == caller_env)
        .and_then(|ctx| heap.object(ctx.closure))
        .and_then(|obj| match obj {
            RObject::Closure { env, .. } => r_core::env::lookup(heap, *env, table_sym),
            _ => None,
        })
        .map(|(_, binding)| binding.value);
    for (index, class) in candidates.iter().enumerate() {
        let sym = interner.intern_symbol(&format!("{generic}.{class}"));
        let mut found = lookup_method_function_in_chain(heap, interner, invocation_env, sym)?;
        if found.is_none()
            && let Some(genv) = heap.packages.global_env_id
            && genv != invocation_env
        {
            found = lookup_method_function_in_chain(heap, interner, genv, sym)?;
        }
        if found.is_none() {
            found = method_table.and_then(|table| {
                r_core::env::lookup_in_frame(heap, table, sym).map(|binding| binding.value)
            });
        }
        if found.is_none() {
            found = lookup_method_function_in_chain(heap, interner, caller_env, sym)?;
        }
        if let Some(method) = found {
            let method = force_if_promise(heap, interner, method)?;
            // GNU objects.c / tools::nonS3methods(): standalone package
            // functions whose names happen to contain a dot (e.g.
            // base::sort.list, stats::t.test) are never S3 methods (PR#18627).
            let method_name = format!("{generic}.{class}");
            if is_package_non_s3_method(heap, interner, method, &method_name) {
                continue;
            }
            let remaining: Vec<String> = if index < classes.len() {
                classes[index + 1..].to_vec()
            } else {
                Vec::new()
            };
            heap.eval
                .s3_dispatch
                .push((generic.clone(), object, remaining));
            // GNU's rematching exactly — the method re-matches the
            // caller's original arguments with their tags and order
            // preserved, the generic's frame locals and re-matched
            // positions never leaking into the method exactly as the
            // supplied promise list.
            let result = match supplied {
                Some(arg_node) => {
                    // s3_dispatch roots the object. Closure application roots
                    // its arguments, method and bindings before running user
                    // code. Primitive methods retain the veto.
                    if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                        drop(selection);
                    }
                    s3_apply_args_named(heap, interner, method, arg_node, caller_env, Some(sym))
                }
                None => s3_apply(heap, interner, method, object, caller_env),
            };
            heap.eval.s3_dispatch.pop();
            // do_usemethod is NORET in GNU: once the method invocation
            // completes, findcontext(CTXT_RETURN, env, ans) unwinds the
            // generic activation itself rather than yielding a value to the
            // next statement in the generic body. The evaluator's ordinary
            // return signal is exactly that closure-boundary unwind for a
            // valid UseMethod call: control forms inside the body are
            // transparent, while an intervening closure is the inappropriate-
            // use case rather than a valid dispatch frame.
            return match result {
                Ok(value) => Err(RSignal::Return(value, ValueId::NO_TARGET)),
                Err(signal) => Err(signal),
            };
        }
    }
    // Match GNU's error formatting: the class vector formats as a single
    // quoted string, or the c() arrangement with single-quoted elements
    // for multiple inheritance exactly as the implicit class arranges.
    let effective: Vec<String> = if classes.is_empty() {
        match heap.object(object) {
            _ if object == ValueId::NIL || object == ValueId::MISSING => vec!["NULL".to_string()],
            Some(RObject::Real(_)) => vec!["double".to_string(), "numeric".to_string()],
            Some(RObject::Integer(_)) => vec!["integer".to_string(), "numeric".to_string()],
            Some(RObject::Logical(_)) => vec!["logical".to_string()],
            Some(RObject::String(_)) => vec!["character".to_string()],
            Some(RObject::List(_)) => vec!["list".to_string()],
            _ => vec!["unknown".to_string()],
        }
    } else {
        classes.clone()
    };
    let class_text = if effective.len() == 1 {
        effective[0].clone()
    } else {
        format!(
            "c({})",
            effective
                .iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    Err(EvalError::Condition(format!(
        "no applicable method for '{generic}' applied to an object of class \"{class_text}\"",
    ))
    .into())
}
