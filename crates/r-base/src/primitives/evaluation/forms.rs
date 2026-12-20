use super::super::*;

/// `<-` / `=` and `<<-` — assignment special forms. The left operand is an
/// unevaluated symbol; the right evaluates in the caller's environment and
/// is itself the value of the assignment expression, exactly GNU.
pub fn assign_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    super_assign: bool,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("assignment arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::Language { .. }) => {
            // Replacement desugar: `x[i] <- v` is the replacement call
            // `x <- `[<-`(x, i, v)` — the evaluator recognizes the target's
            // call shape exactly as GNU's eval does.
            return assign_replacement(
                heap,
                interner,
                parts[0],
                parts[1],
                caller_env,
                super_assign,
            );
        }
        // GNU's quoted-target form exactly: `">.bar" <- f` assigns the
        // symbol named by the one-element character literal — the idiom
        // non-syntactic method names register through.
        Some(RObject::String(values)) if values.len() == 1 => {
            let text = interner.string_text(values[0]).to_string();
            interner.intern_symbol(&text)
        }
        _ => {
            return Err(EvalError::TypeError("assignment target must be a symbol").into());
        }
    };
    let value = eval(heap, interner, parts[1], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    // Active-binding write interception — GNU fires the binding's closure
    // with the assigned value instead of replacing the binding, in both
    // the frame-local and chain-walking forms. Binding locks fire first.
    {
        let found = if super_assign {
            let search_start = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
            r_core::env::lookup(heap, search_start, sym)
        } else {
            r_core::env::lookup_in_frame(heap, caller_env, sym).map(|b| (caller_env, b))
        };
        if let Some((_, binding)) = found {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            if binding.active {
                invoke_active_write(heap, interner, binding.value, value, caller_env)?;
                heap.eval.visible = false;
                return Ok(value);
            }
        }
    }
    if super_assign {
        // GNU's <<- discipline exactly as eval.c's applydefine: the search
        // walks the ENCLOSING environments — the current activation frame
        // never eligible, so a shadowing parameter or local binding is
        // never the rewrite target — and a fruitless search falls back to
        // defining in the global environment rather than the frame.
        let search_start = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        match r_core::env::assign(heap, search_start, sym, value) {
            Ok(r_core::env::AssignOutcome::Assigned)
            | Ok(r_core::env::AssignOutcome::ReplacedActiveBinding) => {}
            Ok(r_core::env::AssignOutcome::NoExistingBinding) => {
                // GNU's fallback exactly — the binding defining in the
                // global environment exactly as the arrangement arranges,
                // the .GlobalEnv indirection resolving exactly as the
                // session bootstrap arranges.
                let global = {
                    let marker = interner.intern_symbol(".GlobalEnv");
                    match r_core::env::lookup(heap, caller_env, marker) {
                        Some((_, binding)) => binding.value,
                        None => {
                            // The chain terminal exactly — the deepest
                            // environment before the empty sentinel.
                            let mut cursor = caller_env;
                            let mut visited = std::collections::HashSet::new();
                            visited.insert(cursor);
                            while let Some(next) = r_core::env::enclosure_of(heap, cursor) {
                                if next.is_sentinel() || !visited.insert(next) {
                                    break;
                                }
                                cursor = next;
                            }
                            cursor
                        }
                    }
                };
                r_core::env::define(heap, global, sym, value).map_err(|_| {
                    RSignal::Error(EvalError::UnsupportedForm("superassign define"))
                })?;
            }
            Err(_) => {
                return Err(EvalError::TypeError("cannot change value of locked binding").into());
            }
        }
    } else {
        r_core::env::define(heap, caller_env, sym, value)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("assign define")))?;
    }
    Ok(value)
}

/// `return(value)` — evaluate the operand and signal the unwinding.
pub fn return_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    let value = match parts.len() {
        0 => ValueId::NIL,
        1 => {
            let value = eval(heap, interner, parts[0], caller_env)?;
            force_if_promise(heap, interner, value)?
        }
        _ => {
            let call = heap.eval.primitive_call;
            r_core::eval::set_error_call(heap, interner, call);
            return Err(EvalError::TypeError("multi-argument returns are not permitted").into());
        }
    };
    if !heap
        .eval
        .contexts
        .iter()
        .any(|context| context.frame == caller_env)
        && !heap.eval.exiting_frames.contains(&caller_env)
    {
        return Err(
            EvalError::TypeError("no function to return from, jumping to top level").into(),
        );
    }
    Err(RSignal::Return(value, Some(caller_env)))
}

/// A loop jump belongs to the environment evaluating the expression.
/// A promise may cross helper closures on its way back to that loop.
/// A break written in the helper's own body has no such target.
pub fn loop_jump_or_site_error(heap: &Heap, caller_env: ValueId, is_break: bool) -> EvalResult {
    if heap.eval.loop_frames.contains(&caller_env) {
        return Err(if is_break {
            RSignal::Break(caller_env)
        } else {
            RSignal::Next(caller_env)
        });
    }
    Err(RSignal::from(EvalError::Condition(
        "no loop for break/next, jumping to top level".to_string(),
    )))
}

/// Ordered-factor class membership — the class vector carries "ordered".
pub fn is_ordered_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match get_attrib(heap, interner, value, "class") {
        Some(class_id) => string_vec(heap, interner, class_id)
            .iter()
            .any(|c| c == "ordered"),
        None => false,
    }
}

/// `function (formals) body` — closure construction. Neither operand
/// evaluates: the formals pairlist and body expression capture verbatim
/// alongside the defining environment, exactly GNU's `mkClosure`.
pub fn function_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    // The parser emits an optional third environment operand (NIL when
    // absent); explicit environments are outside the migration slice.
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("function arity").into());
    }
    let fun = heap.alloc(RObject::Closure {
        formals: parts[0],
        body: parts[1],
        env: caller_env,
    });
    if let Some(&srcref) = parts.get(2)
        && srcref != ValueId::NIL
    {
        return Ok(copy_with_attrib(heap, interner, fun, "srcref", srcref)?);
    }
    Ok(fun)
}

/// Evaluate every argument in an internal positional call. GNU's internal
/// entries do not match names; their pairlist is positional exactly as the
/// do_* contracts consume it.
pub(in crate::primitives) fn eval_internal_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    let raw = raw_args(heap, args);
    let mut out = Vec::with_capacity(raw.len());
    for expr in raw {
        let value = eval(heap, interner, expr, caller_env)?;
        out.push(force_if_promise(heap, interner, value)?);
    }
    Ok(out)
}

/// Pairlist cells in order exactly as the chain arranges — (car, tag,
/// keep) triples, the keep flag letting the language replacement path
/// mark removals without index surgery.
pub(in crate::primitives) fn collect_pairlist_cells(
    heap: &Heap,
    mut cursor: ValueId,
) -> Vec<(ValueId, ValueId, bool)> {
    let mut cells = Vec::new();
    let mut visited = std::collections::HashSet::new();
    while visited.insert(cursor) {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                cells.push((*car, *tag, true));
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    cells
}

/// Invoke an R generic in the caller's environment with already
/// evaluated data. Pre-forced promises preserve class dispatch without
/// executing a language object as a new expression.
pub(in crate::primitives) fn eval_call_with_values(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    name: &str,
    values: &[ValueId],
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let head = roots.protect(heap.alloc(RObject::Symbol {
        name: interner.intern_symbol(name),
        value: ValueId::NIL,
        internal: ValueId::NIL,
    }));
    let args = roots.protect(promise_args(heap, values, env));
    let call = roots.protect(heap.alloc(RObject::Language {
        car: head,
        cdr: args,
        tag: ValueId::NIL,
    }));
    eval(heap, interner, call, env)
}

/// A bare unbound symbol object exactly as pairlist tags arrange.
pub(in crate::primitives) fn name_sym_obj(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    sym: r_core::intern::SymId,
) -> ValueId {
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    })
}

/// `tryCatch(expr, error=handler)` — GNU's condition handling shape: the
/// expression evaluates inside the protection; an error condition invokes
/// the handler with a condition object and the handler's value becomes the
/// result. Non-error control flow (break/next/return) propagates exactly —
/// it is not a condition.
pub fn trycatch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_core::apply::trycatch_form(heap, interner, args, caller_env, heap.eval.primitive_call)
}

/// pkg::name / pkg:::name — namespace access exactly as GNU: both
/// operands arrive as literal symbols, never evaluated. The package must
/// be registered in the loaded-namespaces registry; the name resolves in
/// the package's namespace frame alone — no chain walk, since a namespace
/// encloses only its imports exactly as GNU's namespace discipline pins.
/// (The exports-versus-everything distinction between :: and ::: lands
/// with real package metadata; the machinery slice resolves both through
/// the one namespace frame.)
/// alist(...) — the arguments as an unevaluated pairlist exactly as GNU:
/// primitives already receive the raw pairlist, so the implementation is
/// the identity on it — empty slots keep the missing sentinel, tags ride
/// along, and as.list() reads the same shape formals() reports.
pub fn alist_primitive(
    _heap: &mut Heap,
    _interner: &mut SymbolInterner,
    args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    Ok(args)
}

/// switch — GNU's selection form. Numeric input selects positionally;
/// character input matches alternative names with empty-alternative
/// fall-through to the next non-empty named alternative, and the final
/// unnamed alternative as default. Arguments evaluate lazily — only the
/// selected branch is forced.
pub fn switch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let selection = heap.enter_opaque_primitive();
    // Read the raw pairlist — the selector is the first argument, the
    // alternatives follow with their tags.
    let mut cursor = args;
    let mut entries: Vec<(Option<String>, ValueId)> = Vec::new();
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        entries.push((tag_name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if entries.is_empty() {
        return Err(EvalError::TypeError("'EXPR' is missing").into());
    }
    let selector_evaluated = eval(heap, interner, entries[0].1, caller_env)?;
    let selector = force_if_promise(heap, interner, selector_evaluated)?;
    if heap.object(selector).and_then(r_core::altrep::vector_len) != Some(1) {
        return Err(EvalError::TypeError("EXPR must be a length 1 vector").into());
    }
    let selector = materialize_operand(heap, selector)?;
    if is_factor(heap, interner, selector) {
        super::super::conditions::signal_warning_with_call(
            heap,
            interner,
            concat!(
                "EXPR is a \"factor\", treated as integer.\n",
                " Consider using 'switch(as.character( * ), ...)' instead."
            ),
            caller_env,
            heap.eval.primitive_call,
        )?;
    }
    let alternatives = &entries[1..];
    if alternatives.is_empty() {
        // GNU's warningcall behavior exactly — the bare-selector switch
        // warns with the primitive's own attribution exactly as do_switch
        // arranges, answering NULL invisibly.
        super::super::conditions::signal_warning_with_call(
            heap,
            interner,
            "'switch' with no alternatives",
            caller_env,
            heap.eval.primitive_call,
        )?;
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    let selected: Option<usize> = match heap.object(selector) {
        Some(RObject::Real(vals)) if !vals.is_empty() => {
            let n = vals[0].max(0.0) as usize;
            if n >= 1 && n <= alternatives.len() {
                // Empty numeric alternatives error exactly as GNU.
                if alternatives[n - 1].1 == ValueId::MISSING {
                    return Err(EvalError::Condition(
                        "empty alternative in numeric switch".to_string(),
                    )
                    .into());
                }
                Some(n - 1)
            } else {
                None
            }
        }
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) if !vals.is_empty() => {
            let n = vals[0].max(0) as usize;
            if n >= 1 && n <= alternatives.len() {
                if alternatives[n - 1].1 == ValueId::MISSING {
                    return Err(EvalError::Condition(
                        "empty alternative in numeric switch".to_string(),
                    )
                    .into());
                }
                Some(n - 1)
            } else {
                None
            }
        }
        Some(RObject::String(vals)) if !vals.is_empty() => {
            let key = interner.string_text(vals[0]).to_string();
            // Named match with empty-alternative fall-through.
            let mut hit: Option<usize> = None;
            for (i, (tag, car)) in alternatives.iter().enumerate() {
                if tag.as_deref() == Some(key.as_str()) {
                    if *car != ValueId::MISSING {
                        hit = Some(i);
                        break;
                    }
                    // Empty alternative — scan forward for the next non-empty
                    // named alternative exactly as GNU's fall-through.
                    for (j, (tag2, car2)) in alternatives.iter().enumerate().skip(i + 1) {
                        if tag2.is_some() && *car2 != ValueId::MISSING {
                            hit = Some(j);
                            break;
                        }
                        if tag2.is_some() {
                            continue;
                        }
                        break;
                    }
                    if hit.is_none() {
                        // Fall to the unnamed default if one rides along.
                        hit = alternatives
                            .iter()
                            .position(|(tag2, car2)| tag2.is_none() && *car2 != ValueId::MISSING);
                    }
                    break;
                }
            }
            if hit.is_none() {
                hit = alternatives
                    .iter()
                    .position(|(tag2, car2)| tag2.is_none() && *car2 != ValueId::MISSING);
            }
            hit
        }
        _ => None,
    };
    match selected {
        Some(i) => {
            // Only the selected expression remains live, rooted by eval.
            drop(selection);
            let value = eval(heap, interner, alternatives[i].1, caller_env)?;
            force_if_promise(heap, interner, value)
        }
        None => {
            heap.eval.visible = false;
            Ok(ValueId::NIL)
        }
    }
}

/// Allocate the symbol object pairlist tags require.
pub(super) fn pairlist_tag_symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
) -> ValueId {
    let sym = interner.intern_symbol(text);
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    })
}

/// Build an evaluated-argument pairlist, preserving empty argument names
/// as NIL tags exactly as a do.call-constructed argument list does.
pub(in crate::primitives) fn evaluated_pairlist(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(ValueId, String)],
) -> ValueId {
    let mut node = ValueId::NIL;
    for (value, name) in entries.iter().rev() {
        let tag = if name.is_empty() {
            ValueId::NIL
        } else {
            pairlist_tag_symbol(heap, interner, name)
        };
        node = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: node,
            tag,
        });
    }
    node
}

/// Force one unevaluated argument exactly once through the caller
/// environment — the tiny helper the RBG entrypoints order their
/// validation forcing with.
pub(in crate::primitives) fn force_arg(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> Result<ValueId, RSignal> {
    let evaluated = eval(heap, interner, expr, caller_env)?;
    force_if_promise(heap, interner, evaluated)
}

/// Coerce one option value to a logical scalar exactly as GNU's
/// asLogical-arranged coercion: zero length and oversized vectors are
/// coercion errors, NA answers None. Real values test nonzero directly —
/// 0.5 is TRUE exactly as as.logical arranges.
pub(in crate::primitives) fn coerce_logical_scalar(
    heap: &Heap,
    value: ValueId,
) -> Result<Option<bool>, EvalError> {
    if value == ValueId::NIL {
        return Err(EvalError::TypeError("argument is of length zero"));
    }
    let probe = match heap.object(value) {
        Some(RObject::Logical(v)) => v
            .first()
            .map(|x| if *x == i32::MIN { None } else { Some(*x != 0) }),
        Some(RObject::Integer(v)) => v
            .first()
            .map(|x| if *x == i32::MIN { None } else { Some(*x != 0) }),
        Some(RObject::Real(v)) => v
            .first()
            .map(|x| if x.is_nan() { None } else { Some(*x != 0.0) }),
        _ => None,
    };
    let len = match heap.object(value) {
        Some(RObject::Logical(v)) => v.len(),
        Some(RObject::Integer(v)) => v.len(),
        Some(RObject::Real(v)) => v.len(),
        _ => {
            return Err(EvalError::TypeError(
                "argument is not interpretable as logical",
            ));
        }
    };
    if len == 0 {
        return Err(EvalError::TypeError("argument is of length zero"));
    }
    if len > 1 {
        return Err(EvalError::Condition(format!(
            "'length = {len}' in coercion to 'logical(1)'"
        )));
    }
    Ok(probe.flatten())
}
