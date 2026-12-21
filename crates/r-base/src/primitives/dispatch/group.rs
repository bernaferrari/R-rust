//! Group-generic dispatch (`Ops`, `Math`, `Summary`, `Complex`, `matrixOps`).

use super::super::*;
use super::s3_lookup::{class_vector, lookup_chain_or_base_s3_method};

/// Positional arguments passed to base::chooseOpsMethod: the two
/// operands, both candidate method closures, the original operator call, and
/// GNU's reverse flag exactly as eval.c arranges them.
struct OpsMethodProbe {
    x: ValueId,
    y: ValueId,
    mx: ValueId,
    my: ValueId,
    call: ValueId,
    reverse: bool,
}

/// GNU's base::chooseOpsMethod probe. The default answer is FALSE; a class
/// method receives the two operands, both candidate method closures, the
/// original operator call, and GNU's reverse flag exactly as eval.c arranges.
fn choose_ops_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    probe: OpsMethodProbe,
    caller: ValueId,
) -> Result<bool, RSignal> {
    let mut candidates = class_vector(heap, interner, probe.x);
    candidates.push("default".to_string());
    for class in candidates {
        let sym = interner.intern_symbol(&format!("chooseOpsMethod.{class}"));
        let Some(method) = lookup_chain_or_base_s3_method(heap, interner, caller, sym)? else {
            continue;
        };
        let reverse_value = heap.alloc(RObject::Logical(vec![probe.reverse as i32]));
        let answer = apply_closure_value(
            heap,
            interner,
            method,
            &[
                probe.x,
                probe.y,
                probe.mx,
                probe.my,
                probe.call,
                reverse_value,
            ],
            caller,
        )?;
        let answer = force_if_promise(heap, interner, answer)?;
        return Ok(logical_scalar(heap, answer));
    }
    Ok(false)
}

/// Group methods receive the original operand expressions as evaluated promises.
pub(in crate::primitives) fn group_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    group: &str,
    id: PrimitiveId,
    args: ValueId,
    caller: ValueId,
    operands: &[ValueId],
) -> Result<Option<ValueId>, RSignal> {
    group_method_keyed(heap, interner, group, id, args, caller, operands, args)
}

/// [`group_method`] with the NextMethod continuation key split from the
/// dispatch list. GNU do_Math2 rearranges round/signif's arguments
/// before dispatch — the zip tags and the visible call read the rearranged
/// spine, but the continuation identity must stay the argument list the primitive
/// was entered with, because group_next_method keys its re-entry on exactly
/// that object.
#[allow(clippy::too_many_arguments)]
pub(in crate::primitives) fn group_method_keyed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    group: &str,
    id: PrimitiveId,
    args: ValueId,
    caller: ValueId,
    operands: &[ValueId],
    continuation_key: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let classed = operands.iter().any(|&v| {
        get_attrib(heap, interner, v, "class").is_some()
            || heap.get(v).is_some_and(|slot| slot.flags.s4())
    });
    let roots = heap.eval.eval_roots.frame();
    let mut summary_values = Vec::new();
    let (args, operands) = if group == "Summary" {
        // GNU fixup_NaRm runs after evaluation, even without methods. The
        // method call and promise expressions both use the evaluated list,
        // with exactly one trailing na.rm. Keep the original continuation key.
        let mut cells = Vec::new();
        let mut flag = None;
        let mut tail = args;
        for &value in operands {
            let Some((_, cdr, tag)) = pairlist_parts(heap, tail) else {
                return Ok(None);
            };
            tail = cdr;
            if matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "na.rm")
            {
                if flag.replace((value, tag)).is_some() {
                    return Err(EvalError::Condition(
                        "formal argument \"na.rm\" matched by multiple actual arguments".into(),
                    )
                    .into());
                }
            } else if classed {
                cells.push((value, tag));
            }
        }
        if !classed {
            return Ok(None);
        }
        cells.push(flag.unwrap_or_else(|| {
            let tag = heap.alloc(RObject::Symbol {
                name: interner.intern_symbol("na.rm"),
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            (heap.alloc(RObject::Logical(vec![0])), tag)
        }));
        summary_values.extend(cells.iter().map(|&(value, _)| value));
        let mut list = ValueId::NIL;
        for (car, tag) in cells.into_iter().rev() {
            list = heap.alloc(RObject::Pairlist {
                car,
                cdr: list,
                tag,
            });
        }
        (roots.protect(list), summary_values.as_slice())
    } else if classed {
        (args, operands)
    } else {
        return Ok(None);
    };
    let Some(&generic) = primitive_names()
        .iter()
        .find(|n| primitive_id_for_name(n) == Some(id))
    else {
        return Ok(None);
    };
    for &v in operands {
        roots.protect(v);
    }
    if let Some(value) =
        s4::dispatch_group_primitive(heap, interner, group, id, args, caller, operands)?
    {
        return Ok(Some(value));
    }
    let table = heap
        .packages
        .base_env_id
        .and_then(|base| {
            r_core::env::lookup_in_frame(heap, base, interner.intern_symbol(".__S3MethodsTable__."))
        })
        .map(|b| b.value);
    // Ops and matrixOps dispatch on the leading binary operand pair;
    // matrixOps methods may carry extra trailing formals, but those extra
    // actuals never participate in method selection.
    let count = if group == "Ops" || group == "matrixOps" {
        operands.len().min(2)
    } else {
        1
    };
    #[derive(Clone)]
    struct GroupCandidate {
        method: ValueId,
        name: String,
        classes: Vec<String>,
    }

    let mut candidates: Vec<Option<GroupCandidate>> = Vec::new();
    for &v in operands.iter().take(count) {
        let mut found = None;
        if let Some(classes) = get_attrib(heap, interner, v, "class") {
            let names = string_vec(heap, interner, classes);
            let start = heap
                .eval
                .group_continuation
                .filter(|(call_args, _)| *call_args == continuation_key)
                .map_or(0, |(_, last)| {
                    names
                        .iter()
                        .position(|s| s == interner.symbol_name(last))
                        .map_or(names.len(), |i| i + 1)
                });
            'classes: for (at, class) in names.iter().enumerate().skip(start) {
                for prefix in [generic, group] {
                    let name = format!("{prefix}.{class}");
                    let sym = interner.intern_symbol(&name);
                    let binding = r_core::env::lookup(heap, caller, sym)
                        .map(|(_, b)| b)
                        .or_else(|| table.and_then(|t| r_core::env::lookup_in_frame(heap, t, sym)));
                    let Some(binding) = binding else { continue };
                    let method = force_if_promise(heap, interner, binding.value)?;
                    if !matches!(heap.object(method), Some(RObject::Closure { .. })) {
                        continue;
                    }
                    found = Some(GroupCandidate {
                        method,
                        name,
                        classes: names[at..].to_vec(),
                    });
                    break 'classes;
                }
            }
        }
        candidates.push(found);
    }

    let selected = if count == 1 {
        candidates.into_iter().next().flatten()
    } else {
        let mut iter = candidates.into_iter();
        let left = iter.next().flatten();
        let right = iter.next().flatten();
        match (left, right) {
            (Some(l), Some(r)) => {
                let identical_methods = l.method == r.method
                    || crate::primitives::types::default_identical(
                        heap, interner, l.method, r.method,
                    );
                let date_or_posix =
                    |name: &str| matches!(name, "+.POSIXt" | "-.POSIXt" | "+.Date" | "-.Date");
                if identical_methods || (date_or_posix(&l.name) && r.name == "Ops.difftime") {
                    Some(l)
                } else if l.name == "Ops.difftime" && date_or_posix(&r.name) {
                    Some(r)
                } else {
                    let call = heap.eval.primitive_call;
                    if choose_ops_method(
                        heap,
                        interner,
                        OpsMethodProbe {
                            x: operands[0],
                            y: operands[1],
                            mx: l.method,
                            my: r.method,
                            call,
                            reverse: false,
                        },
                        caller,
                    )? {
                        Some(l)
                    } else if choose_ops_method(
                        heap,
                        interner,
                        OpsMethodProbe {
                            x: operands[1],
                            y: operands[0],
                            mx: r.method,
                            my: l.method,
                            call,
                            reverse: true,
                        },
                        caller,
                    )? {
                        Some(r)
                    } else {
                        signal_warning(
                            heap,
                            interner,
                            &format!(
                                "Incompatible methods (\"{}\", \"{}\") for \"{}\"",
                                l.name, r.name, generic
                            ),
                            caller,
                        )?;
                        return Ok(None);
                    }
                }
            }
            (Some(method), None) | (None, Some(method)) => Some(method),
            (None, None) => None,
        }
    };
    let Some(GroupCandidate {
        method,
        name: winning_candidate_name,
        classes,
    }) = selected
    else {
        return Ok(None);
    };
    let mut method_names = vec![String::new(); count];
    if count == 1 {
        method_names[0] = winning_candidate_name.clone();
    } else {
        // The winning method name occupies the operand slots whose class
        // vector selected that same closure; the incompatible-conflict path
        // has already returned above, so retaining one visible name per
        // matching operand exactly mirrors the internal dispatch metadata.
        for (index, &operand) in operands.iter().take(count).enumerate() {
            if get_attrib(heap, interner, operand, "class").is_some() {
                method_names[index] = winning_candidate_name.clone();
            }
        }
    }
    let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() else {
        unreachable!()
    };
    let mut cells = Vec::new();
    let mut tail = args;
    for &value in operands {
        let Some((expr, cdr, tag)) = pairlist_parts(heap, tail) else {
            return Ok(None);
        };
        tail = cdr;
        // Compiled Ops operands already pair a source expression with
        // its forced result. A second promise would hide that expression
        // from substitute() inside the method.
        let promise = match heap.object(expr) {
            // A method supplies its own default for an explicitly blank
            // argument, even if the primitive already computed a fallback.
            _ if expr == ValueId::MISSING => ValueId::MISSING,
            Some(RObject::Promise { value: cached, .. }) if group == "Ops" && *cached == value => {
                expr
            }
            _ => heap.alloc(RObject::Promise {
                expr,
                env: caller,
                value,
            }),
        };
        cells.push((
            promise,
            if group == "Ops" || group == "matrixOps" {
                ValueId::NIL
            } else {
                tag
            },
        ));
    }
    for (car, tag) in cells.into_iter().rev() {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag,
        });
    }
    let winning_name = method_names.iter().find(|n| !n.is_empty()).cloned();
    let mut bindings = Vec::new();
    for (name, values) in [
        (".Generic", vec![generic.to_string()]),
        (".Group", vec![group.into()]),
        (".Class", classes),
        (".Method", method_names),
    ] {
        let strings = values.iter().map(|s| interner.intern_string(s)).collect();
        bindings.push((
            interner.intern_symbol(name),
            heap.alloc(RObject::String(strings)),
        ));
    }
    // GNU's applyMethod arrangement exactly: the visible call carries the
    // dispatched method's own name over the original argument expressions —
    // error attribution deparsing `Math.factor(factor("a"))` exactly as
    // the oracle arranges — while the closure answers the application.
    let visible = if let Some(winning) = winning_name {
        let winning_sym = interner.intern_symbol(&winning);
        let head = heap.alloc(RObject::Symbol {
            name: winning_sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        heap.alloc(RObject::Language {
            car: head,
            cdr: args,
            tag: ValueId::NIL,
        })
    } else {
        heap.eval.primitive_call
    };
    r_core::eval::apply_closure_with_bindings(
        heap,
        interner,
        formals,
        body,
        env,
        tail,
        caller,
        visible,
        method,
        Some(caller),
        &bindings,
    )
    .map(Some)
}

pub(super) fn group_next_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    frame: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let local = |heap: &Heap, interner: &mut SymbolInterner, name: &str| {
        r_core::env::lookup_in_frame(heap, frame, interner.intern_symbol(name)).map(|b| b.value)
    };
    let Some(group) = local(heap, interner, ".Group") else {
        return Ok(None);
    };
    if string_operand(heap, interner, group).is_none() {
        return Ok(None);
    }
    let Some(generic) =
        local(heap, interner, ".Generic").and_then(|v| string_operand(heap, interner, v))
    else {
        return Ok(None);
    };
    let id = primitive_id_for_name(&generic).ok_or(EvalError::TypeError(
        "no primitive default for group generic",
    ))?;
    let Some(context) = heap.eval.contexts.iter().rev().find(|c| c.frame == frame) else {
        return Ok(None);
    };
    let Some(RObject::Closure { formals, .. }) = heap.object(context.closure) else {
        return Ok(None);
    };
    let mut cursor = *formals;
    let mut cells = Vec::new();
    while let Some((_, rest, tag)) = pairlist_parts(heap, cursor) {
        cursor = rest;
        let Some(RObject::Symbol { name, .. }) = heap.object(tag) else {
            continue;
        };
        let name = *name;
        if interner.symbol_name(name) == "..." {
            if let Some(dots) = r_core::eval::dots_cells(heap, interner, frame) {
                cells.extend(dots);
            }
        } else if !r_core::env::lookup_in_frame(heap, frame, name).is_some_and(|b| b.omitted) {
            cells.push((
                tag,
                if interner.symbol_name(name) == "na.rm" {
                    tag
                } else {
                    ValueId::NIL
                },
            ));
        }
    }
    let mut args = ValueId::NIL;
    for (car, tag) in cells.into_iter().rev() {
        args = heap.alloc(RObject::Pairlist {
            car,
            cdr: args,
            tag,
        });
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let last = local(heap, interner, ".Class")
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_default();
    let old = heap
        .eval
        .group_continuation
        .replace((args, interner.intern_symbol(&last)));
    let value = call_primitive_inner(heap, interner, id, args, frame);
    heap.eval.group_continuation = old;
    value.map(Some)
}

/// Is this object a classed factor — the class chain carrying "factor"
/// exactly as GNU's inherits check.
/// Evaluate one group-method call with `.Generic` installed in a fresh
/// dispatch environment between the method activation frame and the method
/// closure's lexical environment. This is the observable part of GNU's
/// group-dispatch context without mutating the sealed base namespace: the
/// copied closure keeps the same formals/body but lexical lookup crosses the
/// dispatch environment first, exactly as the method activation requires.
pub(in crate::primitives) fn eval_ops_method_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: &str,
    op: PrimitiveId,
    raw: &[ValueId],
    arity: usize,
    caller_env: ValueId,
) -> Option<EvalResult> {
    let method_sym = interner.intern_symbol(method);
    let (_, binding) = r_core::env::lookup(heap, caller_env, method_sym)?;
    let method_value = force_if_promise(heap, interner, binding.value).ok()?;
    let (formals, body, closure_env) = match heap.object(method_value) {
        Some(RObject::Closure { formals, body, env }) => (*formals, *body, *env),
        _ => return None,
    };
    let dispatch_env = r_core::env::new_environment(heap, closure_env);
    let generic_sym = interner.intern_symbol(".Generic");
    let text = interner.intern_string(ops_generic_name(op));
    let generic_value = heap.alloc(RObject::String(vec![text]));
    r_core::env::define(heap, dispatch_env, generic_sym, generic_value).ok()?;
    let dispatched_closure = heap.alloc(RObject::Closure {
        formals,
        body,
        env: dispatch_env,
    });
    let mut arg_head = ValueId::NIL;
    let mut tail = ValueId::NIL;
    for expr in raw.iter().take(arity) {
        let node = heap.alloc(RObject::Pairlist {
            car: *expr,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if arg_head == ValueId::NIL {
            arg_head = node;
        } else if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(tail) {
            *cdr = node;
        }
        tail = node;
    }
    // Keep the user-visible call head symbolic for attribution, then apply
    // the closure directly in the original calling environment. No mutable
    // namespace binding is needed: GNU's dispatcher machinery owns the
    // temporary `.Generic` frame.
    let method_symbol = heap.alloc(RObject::Symbol {
        name: method_sym,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car: method_symbol,
        cdr: arg_head,
        tag: ValueId::NIL,
    });
    Some(r_core::eval::apply_closure_method_dispatch(
        heap,
        interner,
        formals,
        body,
        dispatch_env,
        arg_head,
        caller_env,
        dispatched_closure,
        call,
        caller_env,
    ))
}

/// Operator name mapping used to bind `.Generic` in a group method's
/// environment.
pub fn ops_generic_name(op: PrimitiveId) -> &'static str {
    match op {
        ADD => "+",
        SUB => "-",
        MUL => "*",
        DIV => "/",
        POW => "^",
        MOD => "%%",
        IDIV => "%/%",
        EQ => "==",
        NE => "!=",
        LT => "<",
        LE => "<=",
        GT => ">",
        GE => ">=",
        _ => "+",
    }
}

/// Bind `.Generic` in the base environment so group methods can read
/// the active operator name.
pub fn bind_ops_generic(heap: &mut Heap, interner: &mut SymbolInterner, op: PrimitiveId) {
    if let Some(base) = heap.packages.base_env_id {
        let sym = interner.intern_symbol(".Generic");
        let text = interner.intern_string(ops_generic_name(op));
        let val = heap.alloc(RObject::String(vec![text]));
        let _ = r_core::env::define(heap, base, sym, val);
    }
}
