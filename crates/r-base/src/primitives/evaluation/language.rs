use super::super::*;

/// `substitute(expr, env)` — GNU's matchArgs matrix in miniature for the
/// two formals, then symbol substitution through the expression tree
/// exactly as substitute does for list environments.
pub fn substitute_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Collect tagged/untagged actuals in order.
    struct Actual {
        car: ValueId,
        tag: Option<String>,
        index: usize,
    }
    let mut actuals = Vec::new();
    let mut cursor = args;
    let mut visited = std::collections::HashSet::new();
    let mut i = 0usize;
    while cursor != ValueId::NIL && visited.insert(cursor) {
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
            index: i,
        });
        cursor = next;
        i += 1;
    }
    let formals = ["expr", "env"];
    let mut bound: [Option<ValueId>; 2] = [None, None];
    let mut exact_taken = [false; 2];
    let mut partial_taken = [false; 2];
    let mut used = vec![false; actuals.len()];
    // Pass 1: exact names.
    for (ai, actual) in actuals.iter().enumerate() {
        if let Some(tag) = &actual.tag
            && let Some(fi) = formals.iter().position(|f| f == tag)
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
        let rendered = r_core::print::deparse(heap, interner, actual.car);
        let detail = match &actual.tag {
            Some(tag) => format!("{tag} = {rendered}"),
            None => rendered,
        };
        return Err(EvalError::Condition(format!("unused argument ({detail})")).into());
    }
    let expr = bound[0].unwrap_or(ValueId::NIL);
    // The environment argument evaluates exactly as any argument does.
    let env_value = match bound[1] {
        Some(env_expr) => {
            let evaluated = eval(heap, interner, env_expr, caller_env)?;
            force_if_promise(heap, interner, evaluated)?
        }
        None => caller_env,
    };
    Ok(substitute_in_tree(heap, interner, expr, env_value))
}

/// Recursive symbol substitution through a language tree — symbols named
/// in the environment list replace with their values exactly as GNU's
/// substitute; everything else rebuilds structurally.
pub fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> ValueId {
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr) {
        let text = interner.symbol_name(*name).to_string();
        if let Some(RObject::List(items)) = heap.object(env) {
            let names = get_attrib(heap, interner, env, "names")
                .map(|id| string_vec(heap, interner, id))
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
            if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) {
                if let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(binding.value)
                {
                    let unwrapped = match heap.object(*promise_expr) {
                        Some(RObject::Bytecode(chunk)) => {
                            chunk.constants.first().copied().unwrap_or(*promise_expr)
                        }
                        _ => *promise_expr,
                    };
                    return unwrapped;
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
            && r_core::eval::dots_cells(heap, interner, env).is_some()
        {
            // substitute(...()) captures the tagged promises as a pairlist.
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
        // contribute their unevaluated expressions — this is what makes
        // substitute(list(...)) inside a variadic closure reconstruct the
        // actual call form rather than the literal symbol "...". The
        // table() generic's list.names depends on that exact shape.
        let is_dots = matches!(heap.object(car), Some(RObject::Symbol { name, .. })
            if interner.symbol_name(*name) == "...");
        if is_dots
            && matches!(heap.object(env), Some(RObject::Environment { .. }))
            && let Some(cells) = r_core::eval::dots_cells(heap, interner, env)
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
                    value = match heap.object(*promise_expr) {
                        Some(RObject::Bytecode(chunk)) => {
                            chunk.constants.first().copied().unwrap_or(*promise_expr)
                        }
                        _ => *promise_expr,
                    };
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

/// Decompose a language object into its element list exactly as GNU's
/// pairlist reading arranges — the head at position one, the argument
/// cars following in order.
pub fn language_elements(heap: &Heap, value: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value) {
        out.push(*car);
        let mut cursor = *cdr;
        let mut visited = std::collections::HashSet::new();
        while cursor != ValueId::NIL && visited.insert(cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, .. }) => {
                    out.push(*car);
                    cursor = *cdr;
                }
                _ => break,
            }
        }
    }
    out
}

/// Rebuild a language object from its element list exactly as the
/// decomposition inverts — the first element the head, the rest the
/// argument chain.
pub fn language_rebuild(heap: &mut Heap, elements: &[ValueId]) -> ValueId {
    if elements.is_empty() {
        return ValueId::NIL;
    }
    let mut chain = ValueId::NIL;
    for item in elements[1..].iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag: ValueId::NIL,
        });
    }
    heap.alloc(RObject::Language {
        car: elements[0],
        cdr: chain,
        tag: ValueId::NIL,
    })
}

/// The defaults refer to the function whose call is being inspected and to
/// its calling environment, where forwarded dots were originally supplied.
pub fn matchcall_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut slots = r_core::eval::match_fixed_arguments(
        heap,
        interner,
        args,
        r_core::eval::MATCH_CALL_FORMALS,
    )?;
    let roots = heap.eval.eval_roots.frame();
    for value in slots.iter_mut().flatten() {
        let evaluated = eval(heap, interner, *value, caller_env)?;
        *value = roots.protect(force_if_promise(heap, interner, evaluated)?);
    }
    let context = heap
        .eval
        .contexts
        .iter()
        .rev()
        // eval and stopifnot reuse the caller's frame for diagnostics.
        // Only a closure activation supplies the defaults for match.call.
        .find(|ctx| ctx.frame == caller_env && ctx.closure != ValueId::NIL)
        .copied();
    let definition = slots[0]
        .filter(|v| *v != ValueId::NIL)
        .or_else(|| context.map(|c| c.closure))
        .unwrap_or_else(|| {
            // At top level GNU sys.parent() is zero, so match.call
            // describes its own invocation, preserving the user's alias.
            if heap.packages.global_env_id == Some(caller_env) {
                heap.alloc(RObject::Primitive(MATCHCALL))
            } else {
                ValueId::NIL
            }
        });
    let call = slots[1]
        .or_else(|| context.map(|c| c.call))
        .unwrap_or(heap.eval.primitive_call);
    let expand = match slots[2] {
        Some(value) => super::forms::coerce_logical_scalar(heap, value)?
            .ok_or(EvalError::TypeError("invalid 'expand.dots' argument"))?,
        None => true,
    };
    let env = slots[3]
        .or_else(|| context.map(|c| c.callenv))
        .unwrap_or(caller_env);
    r_core::eval::reconstruct_call(heap, interner, definition, call, expand, env)
}

pub(in crate::primitives) fn as_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "as.call", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let value = eval_args(heap, interner, probe.promised_args, caller_env, 1)?[0];
    let (head, tail) = match heap.object(value) {
        Some(RObject::Language { .. }) => return Ok(value),
        Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
        Some(RObject::List(items) | RObject::Expression(items)) => {
            if items.is_empty() {
                return Err(EvalError::TypeError("invalid length 0 argument").into());
            }
            let chain =
                super::functions::named_vector_to_pairlist(heap, interner, value, items.clone());
            r_core::prim::pairlist_car_cdr(heap, chain)
                .ok_or(EvalError::TypeError("invalid argument list"))?
        }
        Some(RObject::String(_)) => {
            return Err(EvalError::TypeError(
                "as.call(<character>) not feasible; consider str2lang(<char.>)",
            )
            .into());
        }
        _ => return Err(EvalError::TypeError("invalid argument list").into()),
    };
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: tail,
        tag: ValueId::NIL,
    }))
}

pub(in crate::primitives) fn call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Call construction exactly as GNU — the name heads the call,
    // remaining arguments carrying their tags unevaluated.
    let parts = raw_args(heap, args);
    if parts.is_empty() {
        return Err(EvalError::TypeError("call requires a name").into());
    }
    let head_value = eval(heap, interner, parts[0], caller_env)?;
    let head_value = force_if_promise(heap, interner, head_value)?;
    let head_text = string_operand(heap, interner, head_value).unwrap_or_default();
    let head_sym = interner.intern_symbol(&head_text);
    let head = heap.alloc(RObject::Symbol {
        name: head_sym,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    });
    // GNU's evaluation order exactly — every trailing argument
    // evaluating before insertion, the constructed call carrying
    // the values exactly as call() arranges.
    let mut chain = ValueId::NIL;
    let mut tail_nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    let mut visited = std::collections::HashSet::new();
    while cursor != ValueId::NIL && visited.insert(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        tail_nodes.push((forced, tag));
        cursor = next;
    }
    for (car, tag) in tail_nodes.iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: chain,
            tag: *tag,
        });
    }
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: chain,
        tag: ValueId::NIL,
    }))
}

pub(in crate::primitives) fn forceandcall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_forceAndCall: the call `FUN(...)` evaluates exactly as an
    // ordinary call in the caller frame — the trailing arguments keep
    // their tags, `...` expands through the standard matching rules,
    // and the callee receives promises (strict forcing of the first `n`
    // follows from the callee's own evaluation).
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::TypeError("forceAndCall requires arguments").into());
    }
    let mut call_args = args;
    for _ in 0..2 {
        call_args = match heap.object(call_args) {
            Some(RObject::Pairlist { cdr, .. }) => *cdr,
            _ => ValueId::NIL,
        };
    }
    let fun = eval(heap, interner, raw[1], caller_env)?;
    let fun = force_if_promise(heap, interner, fun)?;
    if !matches!(
        heap.object(fun),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(EvalError::TypeError(r_core::diagnostic::NOT_CALLABLE).into());
    }
    // The call head keeps the caller's FUN expression when it is a symbol
    // naming this very function (so sys.call() answers `FUN(...)` as GNU
    // does); any other head carries the evaluated function itself.
    let head = match heap.object(raw[1]) {
        Some(RObject::Symbol { .. }) => raw[1],
        _ => fun,
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(fun);
    let call = heap.alloc(RObject::Language {
        car: head,
        cdr: call_args,
        tag: ValueId::NIL,
    });
    roots.protect(call);
    eval(heap, interner, call, caller_env)
}

pub(in crate::primitives) fn do_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_docall exactly — do.call(what, args, envir)
    // positional: what a function object or a length-one string,
    // args a list or NULL, envir an environment. The internal
    // constructs the call object verbatim — the string installing
    // to a symbol, the elements embedding as the arguments with
    // the names riding as tags — and evaluates the construction
    // in envir exactly as GNU's eval(call, envir) arranges, so
    // symbol and language elements resolve there exactly as they
    // do for GNU.
    // Function, list and environment evaluation can hold unrooted
    // intermediate objects. Only the fully assembled call is transparent.
    let construction = heap.enter_opaque_primitive();
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::Condition(
            "'what' must be a function or character string".to_string(),
        )
        .into());
    }
    let fun_evaled = eval(heap, interner, raw[0], caller_env)?;
    let fun = force_if_promise(heap, interner, fun_evaled)?;
    let is_fun = matches!(
        heap.object(fun),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    );
    let fun_name: Option<String> = match heap.object(fun) {
        Some(RObject::String(vals)) if vals.len() == 1 => {
            Some(interner.string_text(vals[0]).to_string())
        }
        _ => None,
    };
    if !is_fun && fun_name.is_none() {
        return Err(EvalError::Condition(
            "'what' must be a function or character string".to_string(),
        )
        .into());
    }
    let list_evaled = eval(heap, interner, raw[1], caller_env)?;
    let list_val = force_if_promise(heap, interner, list_evaled)?;
    let items: Vec<ValueId> = match heap.object(list_val) {
        Some(RObject::List(items)) => items.clone(),
        _ if list_val == ValueId::NIL => Vec::new(),
        _ => {
            return Err(EvalError::Condition("'args' must be a list".to_string()).into());
        }
    };
    let envir_v = match raw.get(2) {
        Some(expr) => {
            let v = eval(heap, interner, *expr, caller_env)?;
            force_if_promise(heap, interner, v)?
        }
        // Legacy two-position direct calls answer the calling
        // frame exactly as the pre-conversion arrangement did.
        None => caller_env,
    };
    if !matches!(heap.object(envir_v), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("'envir' must be an environment".to_string()).into());
    }
    let head = match (&fun_name, is_fun) {
        (Some(name), false) => {
            if name == ".Internal" {
                return Err(EvalError::Condition("illegal usage".to_string()).into());
            }
            let sym = interner.intern_symbol(name);
            heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            })
        }
        _ => fun,
    };
    let tags: Vec<String> = match get_attrib(heap, interner, list_val, "names") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };
    let mut arg_node = ValueId::NIL;
    for (i, item) in items.iter().enumerate().rev() {
        let tag = match tags.get(i) {
            Some(s) if !s.is_empty() => {
                // GNU do_docall calls install(CHAR(STRING_ELT(names, i))),
                // turning NA_STRING into the symbol `NA`.
                let sym_name = if s == "\0NA" { "NA" } else { s.as_str() };
                let sym = interner.intern_symbol(sym_name);
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            }
            _ => ValueId::NIL,
        };
        // A missing argument stored in a list is represented by the empty
        // symbol. Convert it back before matching formals and building promises.
        let car = if super::super::subset::is_missing_arg(heap, interner, *item) {
            ValueId::MISSING
        } else {
            *item
        };
        arg_node = heap.alloc(RObject::Pairlist {
            car,
            cdr: arg_node,
            tag,
        });
    }
    let call_obj = heap.alloc(RObject::Language {
        car: head,
        cdr: arg_node,
        tag: ValueId::NIL,
    });
    // eval roots both handles before entering user code. Any opaque
    // activation outside do.call retains its own guard.
    drop(construction);
    eval(heap, interner, call_obj, envir_v)
}

pub(in crate::primitives) fn quote_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
) -> EvalResult {
    // The argument returns unevaluated exactly as GNU — quote is
    // the fundamental capture primitive, and its arity discipline
    // counts empty arguments exactly as the oracle pins.
    let count = raw_args(heap, args).len();
    if count != 1 {
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to 'quote' which requires 1"
        ))
        .into());
    }
    match heap.object(args) {
        Some(RObject::Pairlist { car, tag, .. }) => {
            // A supplied name must match the sole formal exactly as
            // GNU's hand-rolled matching in quote.
            if *tag != ValueId::NIL
                && let Some(RObject::Symbol { name, .. }) = heap.object(*tag)
            {
                let tag_name = interner.symbol_name(*name).to_string();
                if tag_name != "expr" {
                    return Err(EvalError::Condition(format!(
                        "supplied argument name '{tag_name}' does not match 'expr'"
                    ))
                    .into());
                }
            }
            Ok(*car)
        }
        _ => Ok(ValueId::NIL),
    }
}

pub(in crate::primitives) fn tilde_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_tilde first asks whether the call being evaluated is
    // already an object.  Terms objects are formula-shaped calls carrying
    // class, predvars, and dataClasses attributes; re-evaluating one while
    // model.frame.lm reconstructs a call must duplicate that object as-is,
    // not manufacture a fresh bare formula and drop the prediction attributes.
    let primitive_call = heap.eval.primitive_call;
    let is_tilde_call = match heap.object(primitive_call) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "~",
            _ => false,
        },
        _ => false,
    };
    if is_tilde_call && get_attrib(heap, interner, primitive_call, "class").is_some() {
        let (body, attrib, flags) = match heap.get(primitive_call) {
            Some(slot) => (slot.body.clone(), slot.attrib, slot.flags),
            None => return Err(EvalError::UnsupportedForm("dangling formula call").into()),
        };
        let duplicate = heap.alloc(body);
        if let Some(slot) = heap.get_mut(duplicate) {
            slot.attrib = attrib;
            slot.flags = flags;
        }
        return Ok(duplicate);
    }

    // The formula constructor captures both sides unevaluated as a
    // language object, stamped with the formula class and the
    // calling environment exactly as GNU's ~ evaluation.
    let tilde_sym = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("~"),
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    let call = heap.alloc(RObject::Language {
        car: tilde_sym,
        cdr: args,
        tag: ValueId::NIL,
    });
    let class = heap.alloc(RObject::String(vec![interner.intern_string("formula")]));
    let env_val = caller_env;
    let with_class =
        copy_with_attrib(heap, interner, call, "class", class).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_class, ".Environment", env_val).map_err(RSignal::from)
}

pub(in crate::primitives) fn expression_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
) -> EvalResult {
    // The argument expressions capture unevaluated exactly as GNU's
    // expression vector constructor; argument tags attach as the
    // names attribute.
    let raw = raw_args(heap, args);
    let mut tags: Vec<String> = Vec::new();
    let mut any_tag = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let _ = car;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let text = interner.symbol_name(*name).to_string();
                if !text.is_empty() {
                    any_tag = true;
                }
                tags.push(text);
            }
            _ => tags.push(String::new()),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let result = heap.alloc(RObject::Expression(raw));
    if any_tag {
        let interned: Vec<_> = tags.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, result, "names", names_obj).map_err(Into::into);
    }
    Ok(result)
}

pub(in crate::primitives) fn eval_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // eval of an expression vector evaluates every element in
    // order and yields the last value exactly as GNU; a bare
    // language object evaluates directly. The envir argument is
    // load-bearing exactly as GNU — eval(quote(x), e) evaluates
    // inside e, which is the entire machinery of the report and
    // capture idioms; without it the explicit environment was
    // silently ignored and evaluation happened in the caller's
    // frame instead.
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("eval requires an expression").into());
    }
    let eval_env = r_core::apply::eval_environment(heap, interner, &operands, caller_env)?;
    match heap.object(operands[0]) {
        Some(RObject::Bytecode(_)) => {
            r_core::eval::jit::eval_bytecode(heap, interner, operands[0], eval_env)
        }
        Some(RObject::Expression(items)) => {
            let items = items.clone();
            let mut last = ValueId::NIL;
            for item in items {
                last = r_core::eval::eval(heap, interner, item, eval_env)?;
            }
            Ok(last)
        }
        _ => r_core::eval::eval(heap, interner, operands[0], eval_env),
    }
}
