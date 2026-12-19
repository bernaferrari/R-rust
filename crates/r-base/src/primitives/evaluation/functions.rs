use super::super::*;

pub(in crate::primitives) fn pairlist_ctor_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // pairlist(...) links its evaluated arguments into the chain,
    // argument tags riding exactly as GNU's dotted-pair shape.
    let mut nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    let mut visited = std::collections::HashSet::new();
    while cursor != ValueId::NIL && visited.insert(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        nodes.push((v, tag));
        cursor = next;
    }
    let mut chain = ValueId::NIL;
    for (v, tag) in nodes.into_iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: v,
            cdr: chain,
            tag,
        });
    }
    Ok(chain)
}

pub(in crate::primitives) fn as_pairlist_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // List/vector-to-pairlist conversion — the names attribute becomes the
    // node tags exactly as GNU.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let obj = operands[0];
    as_pairlist_value(heap, interner, obj)
}

pub(in crate::primitives) fn as_pairlist_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
) -> EvalResult {
    if heap.is_dots(obj) {
        return Err(
            EvalError::TypeError("cannot coerce type '...' to vector of type 'pairlist'").into(),
        );
    }
    if obj == ValueId::NIL || matches!(heap.object(obj), Some(RObject::Nil)) {
        return Ok(ValueId::NIL);
    }
    if matches!(heap.object(obj), Some(RObject::Pairlist { .. })) {
        return Ok(obj);
    }
    if let Some(&RObject::Language { car, cdr, tag }) = heap.object(obj) {
        return Ok(heap.alloc(RObject::Pairlist { car, cdr, tag }));
    }
    let list = matches!(
        heap.object(obj),
        Some(RObject::List(_) | RObject::Expression(_))
    );
    let len = vector_length(heap, obj).unwrap_or(0);
    if heap.limits.node_cap.is_some_and(|cap| {
        len.saturating_mul(if list { 1 } else { 2 }) > cap.saturating_sub(heap.live_count())
    }) {
        return Err(EvalError::Condition("arena node limit exceeded".into()).into());
    }
    let items = match heap.object(obj) {
        Some(RObject::List(vals) | RObject::Expression(vals)) => {
            heap.check_allocation(len, size_of::<ValueId>())?;
            vals.clone()
        }
        Some(body) if r_core::altrep::vector_len(body).is_some() => {
            coercion::scalar_items(heap, obj, false)?
        }
        _ => return Err(EvalError::TypeError("as.pairlist requires a list").into()),
    };
    let chain = named_vector_to_pairlist(heap, interner, obj, items);
    if list && chain != ValueId::NIL {
        copy_shallow_attributes(heap, obj, chain);
        return copy_with_attrib(heap, interner, chain, "names", ValueId::NIL).map_err(Into::into);
    }
    Ok(chain)
}

pub(super) fn named_vector_to_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    items: Vec<ValueId>,
) -> ValueId {
    let names = get_attrib(heap, interner, value, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    let mut chain = ValueId::NIL;
    for (index, item) in items.iter().enumerate().rev() {
        let tag = names
            .get(index)
            .filter(|name| !name.is_empty())
            .map_or(ValueId::NIL, |name| {
                super::forms::pairlist_tag_symbol(heap, interner, name)
            });
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag,
        });
    }
    chain
}

/// GNU's `.Internal(args(name))`: closures answer an argument display
/// shell with the same formals, a NULL body, and R_GlobalEnv as the
/// environment. Primitive functions first consult base's `.ArgsEnv` and
/// then `.GenericArgsEnv` prototype tables exactly as do_args does.
pub(in crate::primitives) fn args_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut operands = eval_args(heap, interner, args, caller_env, 1)?;
    if let Some(RObject::String(values)) = heap.object(operands[0])
        && values.len() == 1
    {
        let name = interner.string_text(values[0]).to_string();
        let sym = interner.intern_symbol(&name);
        let mut cursor = caller_env;
        let mut found = None;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
                break;
            }
            if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym) {
                let value = force_if_promise(heap, interner, binding.value)?;
                if matches!(
                    heap.object(value),
                    Some(RObject::Closure { .. } | RObject::Primitive(_))
                ) {
                    found = Some(value);
                    break;
                }
            }
            let Some(parent) = r_core::env::enclosure_of(heap, cursor) else {
                break;
            };
            cursor = parent;
        }
        let Some(value) = found else {
            return Err(EvalError::Condition(format!("could not find function \"{name}\"")).into());
        };
        operands[0] = value;
    }

    let global_env = heap.packages.global_env_id.unwrap_or(caller_env);
    match heap.object(operands[0]) {
        Some(RObject::Closure { formals, .. }) => Ok(heap.alloc(RObject::Closure {
            formals: *formals,
            body: ValueId::NIL,
            env: global_env,
        })),
        Some(RObject::Primitive(id)) => {
            let primitive_name = crate::primitives::primitive_names()
                .iter()
                .copied()
                .find(|name| primitive_id_for_name(name) == Some(*id));
            let Some(primitive_name) = primitive_name else {
                return Ok(ValueId::NIL);
            };
            let Some(base) = heap.packages.base_env_id else {
                return Ok(ValueId::NIL);
            };
            let primitive_sym = interner.intern_symbol(primitive_name);
            for table_name in [".ArgsEnv", ".GenericArgsEnv"] {
                let table_sym = interner.intern_symbol(table_name);
                let Some(table_binding) = r_core::env::lookup_in_frame(heap, base, table_sym)
                else {
                    continue;
                };
                let table = force_if_promise(heap, interner, table_binding.value)?;
                let Some(prototype) = r_core::env::lookup_in_frame(heap, table, primitive_sym)
                else {
                    continue;
                };
                if let Some(RObject::Closure { formals, .. }) = heap.object(prototype.value) {
                    let formals = *formals;
                    return Ok(heap.alloc(RObject::Closure {
                        formals,
                        body: ValueId::NIL,
                        env: global_env,
                    }));
                }
            }
            Ok(ValueId::NIL)
        }
        _ => Ok(ValueId::NIL),
    }
}

fn resolve_fun_by_name(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    start_env: ValueId,
) -> EvalResult {
    let sym = interner.intern_symbol(name);
    let mut env = start_env;
    let mut visited = std::collections::HashSet::new();
    while env != ValueId::NIL && env != ValueId::EMPTY_ENV && visited.insert(env) {
        if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) {
            let value = read_binding(heap, interner, binding, env)?;
            if matches!(
                heap.object(value),
                Some(RObject::Closure { .. } | RObject::Primitive(_))
            ) {
                return Ok(value);
            }
        }
        match heap.object(env) {
            Some(RObject::Environment { enclos, .. }) => env = *enclos,
            _ => break,
        }
    }
    Err(EvalError::Condition(format!("object '{name}' of mode 'function' was not found")).into())
}

fn caller_enclosing_closure(heap: &Heap, caller_env: ValueId) -> ValueId {
    heap.eval
        .contexts
        .iter()
        .rev()
        // Transparent primitive contexts (notably eval forcing its first
        // argument) reuse the caller frame but have no enclosing closure.
        .find(|ctx| {
            ctx.frame == caller_env
                && matches!(heap.object(ctx.closure), Some(RObject::Closure { .. }))
        })
        .map(|ctx| ctx.closure)
        .unwrap_or(ValueId::NIL)
}

pub(in crate::primitives) fn body_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let matched = eval_matched_args(heap, interner, args, caller_env, &["fun"])?;
    let mut fun = matched[0].unwrap_or_else(|| caller_enclosing_closure(heap, caller_env));
    if let Some(name) = string_operand(heap, interner, fun) {
        fun = resolve_fun_by_name(heap, interner, &name, caller_env)?;
    }
    match heap.object(fun) {
        Some(RObject::Closure { body, .. }) => Ok(*body),
        Some(RObject::Primitive(_)) => Ok(ValueId::NIL),
        _ => {
            signal_warning(heap, interner, "argument is not a function", caller_env)?;
            Ok(ValueId::NIL)
        }
    }
}

pub(in crate::primitives) fn formals_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's formals(fun = sys.function(sys.parent()), envir = parent.frame()):
    // string `fun` resolves via `get(fun, mode = "function", envir = envir)`;
    // closures return their formals pairlist; primitives silently return NULL;
    // any other non-function warns "argument is not a function" and returns NULL.
    let matched = eval_matched_args(heap, interner, args, caller_env, &["fun", "envir"])?;
    let envir = matched[1].unwrap_or(caller_env);
    let mut fun = matched[0].unwrap_or_else(|| caller_enclosing_closure(heap, caller_env));
    if let Some(name) = string_operand(heap, interner, fun) {
        fun = resolve_fun_by_name(heap, interner, &name, envir)?;
    }
    match heap.object(fun) {
        Some(RObject::Closure { formals, .. }) => {
            let formals = *formals;
            if formals == ValueId::NIL {
                return Ok(ValueId::NIL);
            }
            // GNU surfaces a missing default as the empty symbol in the
            // formals pairlist. rport's closure spine carries the internal
            // MISSING sentinel for lazy missingness accounting, so copy the
            // spine and materialize those cells exactly as GNU's public
            // formals object does.
            let mut cells = Vec::new();
            let mut cursor = formals;
            let mut visited = std::collections::HashSet::new();
            while visited.insert(cursor) {
                let Some((raw_car, raw_cdr, raw_tag)) =
                    heap.object(cursor).and_then(|object| match object {
                        RObject::Pairlist { car, cdr, tag } => Some((*car, *cdr, *tag)),
                        _ => None,
                    })
                else {
                    break;
                };
                let car = if raw_car == ValueId::MISSING {
                    let empty = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol {
                        name: empty,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    })
                } else {
                    raw_car
                };
                cells.push((car, raw_tag));
                if raw_cdr == ValueId::NIL {
                    break;
                }
                cursor = raw_cdr;
            }
            let mut out = ValueId::NIL;
            for (car, tag) in cells.iter().rev() {
                out = heap.alloc(RObject::Pairlist {
                    car: *car,
                    cdr: out,
                    tag: *tag,
                });
            }
            Ok(out)
        }
        Some(RObject::Primitive(_)) => Ok(ValueId::NIL),
        _ => {
            signal_warning(heap, interner, "argument is not a function", caller_env)?;
            Ok(ValueId::NIL)
        }
    }
}

pub(in crate::primitives) fn as_function_default(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let [list, env] = operands[..] else {
        unreachable!()
    };
    let Some(RObject::List(items)) = heap.object(list) else {
        return Err(EvalError::TypeError("list argument expected").into());
    };
    let items = items.clone();
    let Some((&body, defaults)) = items.split_last() else {
        return Err(EvalError::TypeError("argument must have length at least 1").into());
    };
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("invalid environment").into());
    }
    if matches!(
        heap.object(body),
        Some(
            RObject::Closure { .. }
                | RObject::Primitive(_)
                | RObject::Environment { .. }
                | RObject::External(_)
                | RObject::WeakRef { .. }
        )
    ) {
        return Err(EvalError::TypeError("invalid body for function").into());
    }
    let names = attrib_names(heap, interner, list);
    let mut formals = ValueId::NIL;
    for (i, &default) in defaults.iter().enumerate().rev() {
        let name = names
            .get(i)
            .filter(|s| !s.is_empty())
            .ok_or(EvalError::TypeError(
                "invalid formal argument list for \"as.function\"",
            ))?;
        let tag = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        let default = if matches!(heap.object(default), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
        {
            ValueId::MISSING
        } else {
            default
        };
        formals = heap.alloc(RObject::Pairlist {
            car: default,
            cdr: formals,
            tag,
        });
    }
    Ok(heap.alloc(RObject::Closure { formals, body, env }))
}
