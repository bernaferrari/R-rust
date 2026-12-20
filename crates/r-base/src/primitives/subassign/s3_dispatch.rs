use super::super::*;
use super::array::missing_subscript_arg;
use super::helpers::{pairlist_cells, symbol_object};

/// `[<-` as a primitive: positional arguments object, index, value.
/// GNU's replacement-time internal genericity exactly — a classed object
/// whose `[<-.class`/`[[<-.class` method resolves through the caller scope
/// answers the method's arrangement, the default replacement applying only
/// while no method resolves exactly as do_subassign's dispatch arranges.
pub fn replace_s3_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    raw: &[ValueId],
    caller_env: ValueId,
    prefix: &str,
) -> Result<Option<ValueId>, RSignal> {
    match dispatch_replacement(heap, interner, args, raw, caller_env, prefix)? {
        Replacement::Dispatched(value) => Ok(Some(value)),
        Replacement::Default(_) => Ok(None),
    }
}

pub(super) enum Replacement {
    Dispatched(ValueId),
    Default(ValueId),
}

/// The default setter must reuse the object forced during method lookup.
/// Keep the original expressions available to methods and diagnostics.
pub(super) fn dispatch_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    raw: &[ValueId],
    caller_env: ValueId,
    prefix: &str,
) -> Result<Replacement, RSignal> {
    let &expr = raw
        .first()
        .ok_or(EvalError::TypeError("missing object to subset"))?;
    let first = eval(heap, interner, expr, caller_env)?;
    let source = force_if_promise(heap, interner, first)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(source);
    let class_attr = match get_attrib(heap, interner, source, "class") {
        Some(v) => v,
        None => return Ok(Replacement::Default(source)),
    };
    let classes = string_vec(heap, interner, class_attr);
    for (index, cls) in classes.iter().enumerate() {
        let name = format!("{prefix}{cls}");
        let sym = interner.intern_symbol(&name);
        if let Some((method, _)) = dispatch::resolve_s3_method(heap, interner, caller_env, sym)? {
            {
                // GNU's replacement-time internal genericity exactly — the
                // method runs with the same dispatch state UseMethod would
                // have pushed, NextMethod walking the remaining class
                // suffixes exactly as the subset path arranges.
                let generic = prefix.strip_suffix('.').unwrap_or(prefix).to_string();
                let remaining = classes[index + 1..].to_vec();
                roots.protect(method);
                // STARTSUBASSIGN2_N supplies the object and RHS as cached
                // promises. A selected method sees the index expression
                // from its dispatch call, before the default index load.
                let operands = if prefix == "[[<-."
                    && raw.len() == 3
                    && matches!(heap.object(raw[0]), Some(RObject::Promise { .. }))
                    && matches!(heap.object(raw[2]), Some(RObject::Promise { .. }))
                    && let Some(RObject::Language { cdr, .. }) =
                        heap.object(heap.eval.primitive_call)
                    && let Some((_, rest, _)) = pairlist_parts(heap, *cdr)
                    && let Some((index, _, _)) = pairlist_parts(heap, rest)
                {
                    vec![raw[0], index, raw[2]]
                } else {
                    // Dispatch forced the object once. Cache that value but
                    // preserve its expression (usually *tmp*) for sys.call,
                    // substitute and condition calls. Indices stay lazy and
                    // assignment already supplied a cached RHS promise.
                    let object = heap.alloc(RObject::Promise {
                        expr: raw[0],
                        env: caller_env,
                        value: source,
                    });
                    let mut operands = Vec::with_capacity(raw.len());
                    operands.push(object);
                    for &expr in &raw[1..] {
                        operands.push(if missing_subscript_arg(heap, interner, expr) {
                            ValueId::MISSING
                        } else {
                            expr
                        });
                    }
                    operands
                };
                // Keep the evaluated argument list separate from the call
                // seen by sys.call and conditions. A registered method need
                // not have a binding under its name in the caller's scope.
                let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned()
                else {
                    return Err(EvalError::NotCallable.into());
                };
                let mut node = ValueId::NIL;
                let mut displayed = ValueId::NIL;
                let cells = pairlist_cells(heap, args);
                for (position, (&operand, &(original, tag))) in
                    operands.iter().zip(&cells).enumerate().rev()
                {
                    node = heap.alloc(RObject::Pairlist {
                        car: operand,
                        cdr: node,
                        tag,
                    });
                    // GNU deparses the already forced replacement promise
                    // by value, while substitute(value) reads its original
                    // expression. An explicit call keeps its unevaluated RHS.
                    let car = if position + 1 == operands.len()
                        && let Some(RObject::Promise { value, .. }) = heap.object(original)
                        && *value != ValueId::UNBOUND
                    {
                        let value = *value;
                        heap.alloc(RObject::Promise {
                            expr: value,
                            env: ValueId::NIL,
                            value,
                        })
                    } else if position == 0 {
                        original
                    } else {
                        operand
                    };
                    displayed = heap.alloc(RObject::Pairlist {
                        car,
                        cdr: displayed,
                        tag,
                    });
                }
                roots.protect(node);
                let head = symbol_object(heap, sym);
                let call = roots.protect(heap.alloc(RObject::Language {
                    car: head,
                    cdr: displayed,
                    tag: ValueId::NIL,
                }));
                heap.eval.s3_dispatch.push((generic, source, remaining));
                let original = heap.eval.replacement_call;
                if let Some((setter, assignment)) = original
                    && setter == heap.eval.primitive_call
                {
                    heap.eval.replacement_call = Some((call, assignment));
                }
                let result = r_core::eval::apply_closure_dispatched(
                    heap, interner, formals, body, env, node, caller_env, method, call,
                );
                heap.eval.replacement_call = original;
                heap.eval.s3_dispatch.pop();
                return Ok(Replacement::Dispatched(force_if_promise(
                    heap, interner, result?,
                )?));
            }
        }
    }
    Ok(Replacement::Default(source))
}
