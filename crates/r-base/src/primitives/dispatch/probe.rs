//! DispatchOrEval pre-pass and internal-generic S3 probing.

use super::super::*;
use super::s3_lookup::{
    apply_primitive_method, resolve_s3_method, s3_apply_args_named, s3_apply_args_named_with_call,
    s3_method_call_head,
};

/// The result of GNU's DispatchOrEval pre-pass: either the S3 method's
/// answer, or the original arguments wrapped in promises with the dispatch
/// object's first forcing already cached. Primitive fallback paths must
/// evaluate `promised_args`, never the raw call again — that is what makes
/// a side-effecting first argument evaluate exactly once whether or not a
/// method is found.
pub struct DispatchOrEvalProbe {
    pub dispatched: Option<ValueId>,
    pub promised_args: ValueId,
    pub object: ValueId,
    pub(in crate::primitives) argc: usize,
}

/// GNU eval.c's DispatchOrEval pre-pass in the form primitive implementations
/// can actually consume. `promiseArgs` runs before method lookup, the first
/// promise is forced once for the class probe, and the very same promise
/// cells are either rematched into the S3 method or left for the primitive's
/// strict fallback evaluation. Remaining arguments therefore stay lazy when
/// dispatch succeeds and evaluate at most once when it does not.
pub fn dispatch_or_eval_probe(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<DispatchOrEvalProbe, RSignal> {
    probe_primitive_methods(heap, interner, generic, args, caller_env, None)
}

/// A primitive with formal methods must try S4 before a registered S3
/// default can consume the object. Both probes share one forced promise.
pub(in crate::primitives) fn probe_primitive_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
    primitive: Option<PrimitiveId>,
) -> Result<DispatchOrEvalProbe, RSignal> {
    probe_methods(heap, interner, generic, args, caller_env, primitive, None)
}

/// An internal generic sees the inner call syntax (e.g. rep.int(x,
/// times)) while its strict operands travel in pre-forced promises.
/// Its caller is the wrapper frame, not the wrapper's own caller.
pub(in crate::primitives) fn probe_internal_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
    op: PrimitiveId,
) -> Result<DispatchOrEvalProbe, RSignal> {
    let outer = heap.eval.primitive_call;
    let call = match heap.object(outer) {
        Some(RObject::Language { car, cdr, .. }) if matches!(heap.object(*car),Some(RObject::Symbol { name,.. }) if interner.symbol_name(*name)==".Internal") => {
            pairlist_parts(heap, *cdr)
                .map(|(inner, _, _)| inner)
                .filter(|&inner| matches!(heap.object(inner), Some(RObject::Language { .. })))
                .unwrap_or(outer)
        }
        _ => outer,
    };
    probe_methods(
        heap,
        interner,
        generic,
        args,
        caller_env,
        None,
        Some((call, op)),
    )
}

fn probe_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
    primitive: Option<PrimitiveId>,
    internal_call: Option<(ValueId, PrimitiveId)>,
) -> Result<DispatchOrEvalProbe, RSignal> {
    let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if cells.is_empty() {
        return Ok(DispatchOrEvalProbe {
            dispatched: None,
            promised_args: ValueId::NIL,
            object: ValueId::NIL,
            argc: 0,
        });
    }

    // promiseArgs: one promise per supplied expression, tags preserved.
    // Already-promised cells (synthetic primitive calls and dots forwarding)
    // ride through intact so every downstream consumer shares their cache.
    let mut promised_cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(cells.len());
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    for (index, (car, tag)) in cells.into_iter().enumerate() {
        let cell = if car == ValueId::MISSING
            || matches!(heap.object(car), Some(RObject::Promise { .. }))
        {
            car
        } else {
            r_core::eval::new_promise(heap, car, caller_env)
        };
        // c, as.raw and internal as.vector dispatch on evaluated arguments.
        // Only c compacts NULLs after the first argument.
        // Methods see values in substitute(...), but the original call
        // remains available to sys.call() and diagnostics.
        let cell = if matches!(generic, "c" | "as.raw" | "as.vector") {
            if cell == ValueId::MISSING {
                return Err(
                    EvalError::Condition(format!("argument {} is empty", index + 1)).into(),
                );
            }
            let value = force_if_promise(heap, interner, roots.protect(cell))?;
            if generic == "c" && index > 0 && value == ValueId::NIL {
                continue;
            }
            roots.protect(heap.alloc(RObject::Promise {
                expr: value,
                env: caller_env,
                value,
            }))
        } else {
            cell
        };
        promised_cells.push((cell, tag));
    }
    if generic == "as.raw" {
        check_primitive_arg_names(heap, interner, AS_RAW, args)?;
    }
    let mut promised_args = ValueId::NIL;
    for (car, tag) in promised_cells.iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: promised_args,
            tag: *tag,
        });
    }

    roots.protect(promised_args);
    let first_cell = promised_cells[0].0;
    let object = if first_cell == ValueId::MISSING {
        first_cell
    } else {
        force_if_promise(heap, interner, first_cell)?
    };
    let finish = |dispatched| DispatchOrEvalProbe {
        dispatched,
        promised_args,
        object,
        argc: promised_cells.len(),
    };

    if let Some(id) = primitive
        && let Some(result) =
            s4::dispatch_primitive(heap, interner, id, object, promised_args, caller_env)?
    {
        return Ok(finish(Some(result)));
    }

    let Some(class_attr) = get_attrib(heap, interner, object, "class") else {
        return Ok(finish(None));
    };
    let classes = string_vec(heap, interner, class_attr);
    if classes.is_empty() {
        return Ok(finish(None));
    }

    let apply = |heap: &mut Heap,
                 interner: &mut SymbolInterner,
                 method: ValueId,
                 method_sym: r_core::intern::SymId,
                 classes: &[String],
                 index: usize|
     -> Result<ValueId, RSignal> {
        let remaining: Vec<String> = if index < classes.len() {
            classes[index + 1..].to_vec()
        } else {
            Vec::new()
        };
        heap.eval
            .s3_dispatch
            .push((generic.to_string(), object, remaining));
        let result = if let Some((call, op)) = internal_call {
            // DispatchOrEval exposes the primitive context via sys.calls
            // and sys.function, but method parenting skips this frame.
            let frame = r_core::env::new_environment(heap, caller_env);
            let closure = heap.alloc(RObject::Primitive(op));
            heap.eval.contexts.push(r_core::heap::ContextFrame {
                frame,
                call,
                closure,
                nargs: promised_cells.len(),
                callenv: caller_env,
                supplied: promised_args,
                srcref: heap.eval.current_srcref,
            });
            let outcome = s3_apply_args_named_with_call(
                heap,
                interner,
                method,
                promised_args,
                caller_env,
                Some(method_sym),
                Some(call),
                Some(caller_env),
            );
            heap.eval.contexts.pop();
            outcome
        } else if primitive.is_some() || generic == "c" {
            apply_primitive_method(
                heap,
                interner,
                method,
                promised_args,
                caller_env,
                method_sym,
            )
        } else {
            s3_apply_args_named(
                heap,
                interner,
                method,
                promised_args,
                caller_env,
                Some(method_sym),
            )
        };
        heap.eval.s3_dispatch.pop();
        result
    };

    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let base_table = heap
        .packages
        .base_env_id
        .and_then(|env| r_core::env::lookup_in_frame(heap, env, table_sym))
        .map(|b| b.value);
    let lookup_s3 = |heap: &mut Heap,
                     interner: &mut SymbolInterner,
                     sym: r_core::intern::SymId|
     -> Result<Option<ValueId>, RSignal> {
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                return Ok(Some(method));
            }
        }
        if let Some(table) = base_table
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym)
        {
            let method = force_if_promise(heap, interner, binding.value)?;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                return Ok(Some(method));
            }
        }
        Ok(None)
    };

    for (index, class) in classes.iter().enumerate() {
        let sym = interner.intern_symbol(&format!("{generic}.{class}"));
        if let Some(method) = lookup_s3(heap, interner, sym)? {
            let result = apply(heap, interner, method, sym, &classes, index)?;
            return Ok(finish(Some(result)));
        }
    }
    let default_sym = interner.intern_symbol(&format!("{generic}.default"));
    if let Some(method) = lookup_s3(heap, interner, default_sym)? {
        let result = apply(heap, interner, method, default_sym, &classes, classes.len())?;
        return Ok(finish(Some(result)));
    }
    Ok(finish(None))
}

pub fn try_method_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let raw = raw_args(heap, args);
    if raw.is_empty() {
        return Ok(None);
    }
    let first = eval(heap, interner, raw[0], caller_env)?;
    let source = force_if_promise(heap, interner, first)?;
    if let Some(class_attr) = get_attrib(heap, interner, source, "class") {
        let classes = string_vec(heap, interner, class_attr);
        for cls in classes {
            let name = format!("{generic}.{cls}");
            let sym = interner.intern_symbol(&name);
            if let Some((method, lexical)) = resolve_s3_method(heap, interner, caller_env, sym)? {
                {
                    // Preserve the call's argument tags from the original pairlist.
                    let mut tagged: Vec<(ValueId, ValueId)> = Vec::new();
                    let mut cursor = args;
                    let mut first = true;
                    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                        if first {
                            tagged.push((source, tag));
                            first = false;
                        } else {
                            let v = eval(heap, interner, car, caller_env)?;
                            tagged.push((force_if_promise(heap, interner, v)?, tag));
                        }
                        if cdr == ValueId::NIL {
                            break;
                        }
                        cursor = cdr;
                    }
                    let mut node = ValueId::NIL;
                    for (operand, tag) in tagged.iter().rev() {
                        node = heap.alloc(RObject::Pairlist {
                            car: *operand,
                            cdr: node,
                            tag: *tag,
                        });
                    }
                    // GNU's applyMethod arrangement exactly: the visible
                    // call head stays the method-name symbol — error
                    // attribution and match.call reading `print.zz(x)`
                    // exactly as the oracle deparses — while the closure
                    // itself answers the application.
                    let head = s3_method_call_head(heap, sym, method, lexical);
                    let call = heap.alloc(RObject::Language {
                        car: head,
                        cdr: node,
                        tag: ValueId::NIL,
                    });
                    let result = eval(heap, interner, call, caller_env)?;
                    return force_if_promise(heap, interner, result).map(Some);
                }
            }
        }
        // GNU's DispatchOrEval default-method fallback exactly: the class
        // vector exhausted, <generic>.default answers when the calling
        // environment chain carries it — never an error exactly as the
        // primitive-default fallthrough arranges.
        let default_name = format!("{generic}.default");
        let default_sym = interner.intern_symbol(&default_name);
        if let Some((method, lexical)) = resolve_s3_method(heap, interner, caller_env, default_sym)?
        {
            {
                let mut tagged: Vec<(ValueId, ValueId)> = Vec::new();
                let mut cursor = args;
                let mut first = true;
                while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                    if first {
                        tagged.push((source, ValueId::NIL));
                        first = false;
                    } else {
                        let v = eval(heap, interner, car, caller_env)?;
                        tagged.push((force_if_promise(heap, interner, v)?, tag));
                    }
                    if cdr == ValueId::NIL {
                        break;
                    }
                    cursor = cdr;
                }
                let mut node = ValueId::NIL;
                for (operand, tag) in tagged.iter().rev() {
                    node = heap.alloc(RObject::Pairlist {
                        car: *operand,
                        cdr: node,
                        tag: *tag,
                    });
                }
                let head = s3_method_call_head(heap, default_sym, method, lexical);
                let call = heap.alloc(RObject::Language {
                    car: head,
                    cdr: node,
                    tag: ValueId::NIL,
                });
                let result = eval(heap, interner, call, caller_env)?;
                return force_if_promise(heap, interner, result).map(Some);
            }
        }
    }
    Ok(None)
}

/// GNU's DispatchOrEval probe over pre-evaluated operands, matching
/// do_length's behavior — the strict primitive has already
/// forced its arguments when genericity probes, so the probe must never
/// re-evaluate: side effects fire exactly once exactly as GNU's single
/// evaluation arranges. The first operand's class attribute drives the
/// `<generic>.<class>` scan with the `<generic>.default` fallback exactly
/// as DispatchOrEval arranges; the method receives the evaluated operands
/// carrying the call's original tags exactly as applyMethod arranges.
/// Returns Some(result) when dispatch occurred, None for the primitive path.
pub fn try_method_dispatch_evaluated(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    operands: &[ValueId],
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    if operands.is_empty() {
        return Ok(None);
    }
    let source = operands[0];
    let Some(class_attr) = get_attrib(heap, interner, source, "class") else {
        return Ok(None);
    };
    let classes = string_vec(heap, interner, class_attr);
    if classes.is_empty() {
        return Ok(None);
    }
    // The original call's argument tags pair with the evaluated operands
    // positionally exactly as the primitive's strict evaluation arranges.
    let mut tags: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    while let Some((_, cdr, tag)) = pairlist_parts(heap, cursor) {
        tags.push(tag);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let apply = |heap: &mut Heap,
                 interner: &mut SymbolInterner,
                 method_sym: r_core::intern::SymId,
                 method: ValueId,
                 lexical: bool|
     -> Result<ValueId, RSignal> {
        let mut node = ValueId::NIL;
        for (index, operand) in operands.iter().enumerate().rev() {
            let tag = if index == 0 {
                ValueId::NIL
            } else {
                tags.get(index).copied().unwrap_or(ValueId::NIL)
            };
            node = heap.alloc(RObject::Pairlist {
                car: *operand,
                cdr: node,
                tag,
            });
        }
        // GNU's applyMethod arrangement exactly as try_method_dispatch
        // arranges: the visible call head stays the method-name symbol so
        // error attribution and match.call read the method invocation
        // exactly as the oracle deparses.
        let head = s3_method_call_head(heap, method_sym, method, lexical);
        let call = heap.alloc(RObject::Language {
            car: head,
            cdr: node,
            tag: ValueId::NIL,
        });
        let result = eval(heap, interner, call, caller_env)?;
        force_if_promise(heap, interner, result)
    };
    for cls in &classes {
        let name = format!("{generic}.{cls}");
        let sym = interner.intern_symbol(&name);
        if let Some((method, lexical)) = resolve_s3_method(heap, interner, caller_env, sym)? {
            return apply(heap, interner, sym, method, lexical).map(Some);
        }
    }
    // GNU's DispatchOrEval default-method fallback exactly: the class
    // vector exhausted, <generic>.default answers when the calling
    // environment chain carries it.
    let default_name = format!("{generic}.default");
    let default_sym = interner.intern_symbol(&default_name);
    if let Some((method, lexical)) = resolve_s3_method(heap, interner, caller_env, default_sym)? {
        return apply(heap, interner, default_sym, method, lexical).map(Some);
    }
    Ok(None)
}
