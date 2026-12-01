use super::*;

/// `if (test) yes else no` — the test is forced to a single logical;
/// a missing else branch yields NIL, exactly GNU's invisible NULL.
pub fn if_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("if arity").into());
    }
    let test = eval(heap, interner, parts[0], caller_env)?;
    let test = force_if_promise(heap, interner, test)?;
    // GNU's asLogical discipline exactly: logicals pass through;
    // integers and numerics answer nonzero; character strings parse
    // the logical spellings; NA in every family — including the
    // unparseable string coercion — is the missing-value error, and
    // over-length conditions error rather than truncating exactly as
    // R >= 4.x arranges.
    let truth = match heap.object(test) {
        Some(RObject::Logical(values)) if !values.is_empty() => {
            if values.len() > 1 {
                return Err(EvalError::TypeError("the condition has length > 1").into());
            }
            if values[0] == r_core::object::NA_INTEGER {
                return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
            }
            values[0] != 0
        }
        Some(RObject::Integer(values)) if !values.is_empty() => {
            if values.len() > 1 {
                return Err(EvalError::TypeError("the condition has length > 1").into());
            }
            if values[0] == r_core::object::NA_INTEGER {
                return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
            }
            values[0] != 0
        }
        Some(RObject::Real(values)) if !values.is_empty() => {
            if values.len() > 1 {
                return Err(EvalError::TypeError("the condition has length > 1").into());
            }
            if values[0].is_nan() {
                return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
            }
            values[0] != 0.0
        }
        Some(RObject::String(values)) if !values.is_empty() => {
            if values.len() > 1 {
                return Err(EvalError::TypeError("the condition has length > 1").into());
            }
            let text = interner.string_text(values[0]);
            match text {
                "TRUE" | "True" | "true" | "T" => true,
                "FALSE" | "False" | "false" | "F" => false,
                _ => {
                    return Err(
                        EvalError::TypeError("missing value where TRUE/FALSE needed").into(),
                    );
                }
            }
        }
        Some(RObject::Logical(_))
        | Some(RObject::Integer(_))
        | Some(RObject::Real(_))
        | Some(RObject::String(_)) => {
            return Err(EvalError::TypeError("argument is of length zero").into());
        }
        _ => {
            return Err(EvalError::TypeError("if condition must be logical").into());
        }
    };
    if truth {
        eval(heap, interner, parts[1], caller_env)
    } else if parts.len() == 3 {
        eval(heap, interner, parts[2], caller_env)
    } else {
        // GNU's else-less FALSE exactly: the NULL answer is invisible —
        // withVisible reads the cleared flag precisely as the REPL does.
        heap.eval.visible = false;
        Ok(ValueId::NIL)
    }
}

/// `{ ... }` — sequence evaluation in the same environment, value of the
/// last expression; empty blocks yield NIL.
pub fn brace_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut result = ValueId::NIL;
    for expr in raw_args(heap, args) {
        result = eval(heap, interner, expr, caller_env)?;
    }
    Ok(result)
}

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
            return assign_replacement(heap, interner, parts[0], parts[1], caller_env);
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
            r_core::env::lookup(heap, caller_env, sym)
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
                            for _ in 0..1000 {
                                match r_core::env::enclosure_of(heap, cursor) {
                                    Some(next) if next != cursor && !next.is_sentinel() => {
                                        cursor = next
                                    }
                                    _ => break,
                                }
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
        _ => return Err(EvalError::UnsupportedForm("return arity").into()),
    };
    Err(RSignal::Return(value))
}

/// `while (test) body` — loops until the test forces false. `break`
/// unwinds out of the loop entirely; `next` skips to the next iteration.
/// The loop value is always NIL in GNU.
pub fn while_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("while arity").into());
    }
    loop {
        let test = eval(heap, interner, parts[0], caller_env)?;
        let test = force_if_promise(heap, interner, test)?;
        if !truthy(heap, test)? {
            return Ok(ValueId::NIL);
        }
        match eval(heap, interner, parts[1], caller_env) {
            Err(RSignal::Break) => return Ok(ValueId::NIL),
            Err(RSignal::Next) => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// `repeat body` — an unconditional loop; only `break` exits.
pub fn repeat_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 1 {
        return Err(EvalError::UnsupportedForm("repeat arity").into());
    }
    loop {
        match eval(heap, interner, parts[0], caller_env) {
            Err(RSignal::Break) => return Ok(ValueId::NIL),
            Err(RSignal::Next) => continue,
            other => {
                let _ = other?;
            }
        }
    }
}

/// `for (var in seq) body` — binds each sequence element in turn. Loop
/// variables in R persist after the loop and take the last element's
/// value; elements are boxed as length-one vectors, matching GNU.
pub fn for_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let parts = raw_args(heap, args);
    if parts.len() != 3 {
        return Err(EvalError::UnsupportedForm("for arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        _ => return Err(EvalError::TypeError("for variable must be a symbol").into()),
    };
    let seq = eval(heap, interner, parts[1], caller_env)?;
    let seq = force_if_promise(heap, interner, seq)?;
    let elements = sequence_elements(heap, seq)?;
    if elements.is_empty() {
        r_core::env::define(heap, caller_env, sym, ValueId::NIL)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("for define")))?;
    }
    for element in elements {
        r_core::env::define(heap, caller_env, sym, element)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("for define")))?;
        match eval(heap, interner, parts[2], caller_env) {
            Err(RSignal::Break) => break,
            Err(RSignal::Next) => continue,
            other => {
                let _ = other?;
            }
        }
    }
    Ok(ValueId::NIL)
}

/// Force a value to a single truth value, GNU's condition coercion.
pub fn truthy(heap: &Heap, value: ValueId) -> Result<bool, RSignal> {
    match heap.object(value) {
        Some(RObject::Logical(values)) if !values.is_empty() => Ok(values[0] != 0),
        Some(RObject::Integer(values)) if !values.is_empty() => Ok(values[0] != 0),
        Some(RObject::Real(values)) if !values.is_empty() => Ok(values[0] != 0.0),
        _ => Err(EvalError::TypeError("condition must be logical").into()),
    }
}

/// Explode a vector into per-element length-one vectors — what for-loop
/// iteration binds. List elements pass through unboxed, exactly GNU.
pub fn sequence_elements(heap: &mut Heap, seq: ValueId) -> Result<Vec<ValueId>, RSignal> {
    let elements: Vec<RObject> = match heap.object(seq) {
        Some(RObject::Real(values)) => values.iter().map(|v| RObject::Real(vec![*v])).collect(),
        Some(RObject::Integer(values)) => {
            values.iter().map(|v| RObject::Integer(vec![*v])).collect()
        }
        Some(RObject::Logical(values)) => {
            values.iter().map(|v| RObject::Logical(vec![*v])).collect()
        }
        Some(RObject::String(values)) => values.iter().map(|v| RObject::String(vec![*v])).collect(),
        Some(RObject::Complex(values)) => {
            values.iter().map(|v| RObject::Complex(vec![*v])).collect()
        }
        Some(RObject::Raw(values)) => values.iter().map(|v| RObject::Raw(vec![*v])).collect(),
        Some(RObject::List(elements)) => return Ok(elements.clone()),
        // Pairlist chains iterate their node cars exactly as apply over
        // formals does in GNU.
        Some(RObject::Pairlist { .. }) => {
            let mut out = Vec::new();
            let mut cursor = seq;
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                let (car, cdr) = (*car, *cdr);
                out.push(car);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            return Ok(out);
        }
        // GNU's NULL arrangement exactly — a NULL sequence iterates zero
        // times rather than erroring.
        Some(RObject::Nil) | None => return Ok(Vec::new()),
        _ => {
            return Err(EvalError::TypeError("for sequence must be a vector").into());
        }
    };
    Ok(elements.into_iter().map(|body| heap.alloc(body)).collect())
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
pub fn function_form(heap: &mut Heap, args: ValueId, caller_env: ValueId) -> EvalResult {
    let parts = raw_args(heap, args);
    // The parser emits an optional third environment operand (NIL when
    // absent); explicit environments are outside the migration slice.
    if parts.len() < 2 || parts.len() > 3 {
        return Err(EvalError::UnsupportedForm("function arity").into());
    }
    Ok(heap.alloc(RObject::Closure {
        formals: parts[0],
        body: parts[1],
        env: caller_env,
    }))
}

/// Evaluate every argument in an internal positional call. GNU's internal
/// entries do not match names; their pairlist is positional exactly as the
/// do_* contracts consume it.
pub(super) fn eval_internal_args(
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
/// keep) triples, the keep flag letting the language replacement lattice
/// mark removals without index surgery.
pub(super) fn collect_pairlist_cells(
    heap: &Heap,
    mut cursor: ValueId,
) -> Vec<(ValueId, ValueId, bool)> {
    let mut cells = Vec::new();
    for _ in 0..100_000 {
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

/// A bare unbound symbol object exactly as pairlist tags arrange.
pub(super) fn name_sym_obj(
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
    // Collect UNEVALUATED operands with tags: the expression is positional
    // first, handlers arrive tagged by condition class.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), car));
            }
            _ => positional.push(car),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let expr = match positional.first() {
        Some(e) => *e,
        None => return Err(EvalError::TypeError("tryCatch requires an expression").into()),
    };
    // Exiting warning registration exactly as GNU's .addCondHands
    // arranges: a warning handler entered here catches warnings raised
    // anywhere inside the expression, the outcome unwinding through the
    // restart channel. The registration pops on every exit path.
    let warning_entry = match named.iter().find(|(n, _)| n == "warning").map(|(_, e)| *e) {
        Some(handler_expr) => {
            let handler_value = eval(heap, interner, handler_expr, caller_env)?;
            let id = heap.conditions.next_restart_id.max(1);
            heap.conditions.next_restart_id = id + 1;
            heap.conditions.exiting_warning_handlers.push((
                id,
                handler_value,
                heap.eval.contexts.len(),
            ));
            Some(id)
        }
        None => None,
    };
    let expr_result = eval(heap, interner, expr, caller_env);
    if let Some(id) = warning_entry
        && let Some(pos) = heap
            .conditions
            .exiting_warning_handlers
            .iter()
            .position(|(eid, _, _)| *eid == id)
    {
        heap.conditions.exiting_warning_handlers.remove(pos);
    }
    match expr_result {
        Err(RSignal::RestartInvoke { id, mut args }) if warning_entry == Some(id) => {
            // The exiting warning handler's outcome answers as the
            // tryCatch value exactly as GNU's jump into the handler
            // continuation arranges.
            Ok(args.pop().unwrap_or(ValueId::NIL))
        }
        Ok(value) => Ok(value),
        Err(RSignal::Error(error)) => {
            let handler_expr = match named.iter().find(|(n, _)| n == "error").map(|(_, e)| *e) {
                Some(e) => e,
                // No matching handler: the condition propagates exactly as
                // GNU's unwinding continues outward.
                None => return Err(RSignal::Error(error)),
            };
            let message = match &error {
                EvalError::Condition(text) => text.clone(),
                EvalError::TypeError(text) => text.to_string(),
                EvalError::UnboundVariable(name) => format!("object '{name}' not found"),
                EvalError::MissingArgument(name) => {
                    format!("argument \"{name}\" is missing, with no default")
                }
                other => format!("{other:?}"),
            };
            // The condition object in GNU's shape exactly: message plus
            // call slots in a named list, classed simpleError/error/
            // condition so class() and S3 dispatch read it as the
            // condition it is. The call slot stays NIL until the error
            // channel carries the raising expression — the documented
            // condition-call fidelity gap.
            let message_str = heap.alloc(RObject::String(vec![interner.intern_string(&message)]));
            let raising_call = heap.conditions.error_call;
            heap.conditions.error_call = ValueId::NIL;
            // GNU's doTryCatch attribution exactly: an error raised by
            // primitive code directly inside the expression — no user
            // closure claiming it on the unwind — carries the doTryCatch
            // invocation as its call, exactly as findCall arranges inside
            // GNU's tryCatchOne machinery where doTryCatch is the
            // innermost closure frame.
            let raising_call = if raising_call == ValueId::NIL {
                let sym = |heap: &mut Heap, interner: &mut SymbolInterner, text: &str| {
                    let id = interner.intern_symbol(text);
                    heap.alloc(RObject::Symbol {
                        name: id,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    })
                };
                let node = |heap: &mut Heap, car, cdr| {
                    heap.alloc(RObject::Pairlist {
                        car,
                        cdr,
                        tag: ValueId::NIL,
                    })
                };
                let do_sym = sym(heap, interner, "doTryCatch");
                let return_sym = sym(heap, interner, "return");
                let expr_sym = sym(heap, interner, "expr");
                let name_sym = sym(heap, interner, "name");
                let parentenv_sym = sym(heap, interner, "parentenv");
                let handler_sym = sym(heap, interner, "handler");
                let return_tail = node(heap, expr_sym, ValueId::NIL);
                let return_call = heap.alloc(RObject::Language {
                    car: return_sym,
                    cdr: return_tail,
                    tag: ValueId::NIL,
                });
                let a4 = node(heap, handler_sym, ValueId::NIL);
                let a3 = node(heap, parentenv_sym, a4);
                let a2 = node(heap, name_sym, a3);
                let a1 = node(heap, return_call, a2);
                heap.alloc(RObject::Language {
                    car: do_sym,
                    cdr: a1,
                    tag: ValueId::NIL,
                })
            } else {
                raising_call
            };
            let condition = heap.alloc(RObject::List(vec![message_str, raising_call]));
            let names_vec = heap.alloc(RObject::String(vec![
                interner.intern_string("message"),
                interner.intern_string("call"),
            ]));
            let condition = copy_with_attrib(heap, interner, condition, "names", names_vec)
                .map_err(RSignal::from)?;
            let class_vec = heap.alloc(RObject::String(vec![
                interner.intern_string("simpleError"),
                interner.intern_string("error"),
                interner.intern_string("condition"),
            ]));
            let condition = copy_with_attrib(heap, interner, condition, "class", class_vec)
                .map_err(RSignal::from)?;
            let handler = eval(heap, interner, handler_expr, caller_env)?;
            let handler = force_if_promise(heap, interner, handler)?;
            // GNU's handler lattice exactly — any function answers the
            // condition, primitives dispatching through the eval lattice
            // exactly as doTryCatch arranges; only non-function values
            // error.
            match heap.object(handler) {
                Some(RObject::Closure { formals, body, env }) => {
                    let (formals, body, closure_env) = (*formals, *body, *env);
                    let arg_node = heap.alloc(RObject::Pairlist {
                        car: condition,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    r_core::eval::apply_closure_public(
                        heap,
                        interner,
                        formals,
                        body,
                        closure_env,
                        arg_node,
                        caller_env,
                    )
                }
                Some(RObject::Primitive(_)) => {
                    let arg_node = heap.alloc(RObject::Pairlist {
                        car: condition,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    let call = heap.alloc(RObject::Language {
                        car: handler,
                        cdr: arg_node,
                        tag: ValueId::NIL,
                    });
                    eval(heap, interner, call, caller_env)
                }
                _ => Err(EvalError::TypeError("tryCatch handler must be a function").into()),
            }
        }
        // Control flow is not a condition — break/next/return propagate.
        Err(signal) => Err(signal),
    }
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
        return Err(EvalError::TypeError("switch requires arguments").into());
    }
    let selector_evaluated = eval(heap, interner, entries[0].1, caller_env)?;
    let selector = force_if_promise(heap, interner, selector_evaluated)?;
    let alternatives = &entries[1..];
    if alternatives.is_empty() {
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
fn pairlist_tag_symbol(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    let sym = interner.intern_symbol(text);
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    })
}

/// Build an evaluated-argument pairlist, preserving empty argument names
/// as NIL tags exactly as a do.call-constructed argument lattice does.
pub(super) fn evaluated_pairlist(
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

/// gc() — request collection exactly as GNU arranges: reclamation defers
/// to the statement boundary where the collector sees full root knowledge,
/// the stats matrix returns invisibly with Ncells/Vcells rows.
pub fn gc_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal contract exactly — gc(verbose, reset, full) reads
    // the three logical flags positionally and answers the flat fourteen
    // value vector the closure reshapes into the printed matrix. The
    // flags carry no behavioral weight in the pure world beyond the
    // collection request itself: mid-evaluation collection is unsound —
    // the evaluator's Rust-local temporaries are invisible to the tracer —
    // so the request flags here and the boundary maintenance collects
    // exactly as pressure rounds do.
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let _ = (operands[0], operands[1], operands[2]);
    heap.arena.gc_requested = true;
    let used = heap.live_object_count() as f64;
    // GNU's flat arrangement exactly — do_gc's REALSXP-14 interleaving
    // Ncells/Vcells rows pairwise per column: used, used Mb, trigger,
    // trigger Mb, limit Mb, max used, max Mb. The pure world tracks one
    // synthetic cell pool, so both rows carry the same figures and the
    // unlimited ceiling reads NA exactly as GNU's unlimited build.
    let used_mb = used / (1024.0 * 1024.0);
    let threshold = heap.arena.next_gc_threshold as f64;
    let threshold_mb = threshold / (1024.0 * 1024.0);
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let stats = vec![
        used,
        used,
        used_mb,
        used_mb,
        threshold,
        threshold,
        threshold_mb,
        threshold_mb,
        na,
        32768.0,
        used,
        used,
        used_mb,
        used_mb,
    ];
    Ok(heap.alloc(RObject::Real(stats)))
}

/// Force one unevaluated argument exactly once through the caller
/// environment — the tiny helper the RBG entrypoints order their
/// validation forcing with.
pub(super) fn force_arg(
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
pub(super) fn coerce_logical_scalar(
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

/// Reconstruct the call text for warning attribution exactly as GNU's
/// deparse arranges — the head name riding tagged arguments deparsed
/// from the unevaluated pairlist.
/// Warning attribution for a primitive reached through `.Internal`: GNU's
/// internal bridge is transparent, so the nearest visible closure activation
/// supplies the user's own call (`complex("x")`) rather than the synthesized
/// inner formals (`complex(length.out, real, imaginary)`).
pub fn internal_transparent_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Option<String> {
    let primitive_call = heap.eval.primitive_call;
    let internal_bridge = matches!(
        heap.object(primitive_call),
        Some(RObject::Language { car, .. }) if matches!(
            heap.object(*car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
        )
    );
    if !internal_bridge {
        return None;
    }
    heap.eval.contexts
        .iter()
        .rev()
        .map(|ctx| ctx.call)
        .find(|call| {
            matches!(heap.object(*call), Some(RObject::Language { .. }))
                && !matches!(
                    heap.object(*call),
                    Some(RObject::Language { car, .. }) if matches!(
                        heap.object(*car),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
                    )
                )
        })
        .map(|call| r_core::print::deparse(heap, interner, call))
}

pub fn reconstruct_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    args: ValueId,
) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value_text = r_core::print::deparse(heap, interner, car);
        let piece = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let tag_text = interner.symbol_name(*name).to_string();
                format!("{} = {}", tag_text, value_text)
            }
            _ => value_text,
        };
        pieces.push(piece);
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
    }
    format!("{}({})", head, pieces.join(", "))
}

/// `parse(text=, file=)` — source text parses through the legacy parser
/// inside a thread-local session, each top-level expression importing
/// into the new heap exactly as the sweep harness's upfront import does.
/// The dependency on the legacy parser is a migration bridge: the parse
/// tree crosses into ValueId form immediately, so evaluation stays
/// entirely in the new world.
pub fn parse_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "n",
            "text",
            "prompt",
            "keep.source",
            "srcfile",
            "encoding",
        ],
    )?;
    let string_values = |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> Vec<String> {
        match heap.object(v) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect(),
            _ => Vec::new(),
        }
    };
    // text beats file; explicit NULL text falls through to file exactly
    // as GNU's argument resolution arranges.
    let text_strings = match slots[2] {
        Some(v) if v != ValueId::NIL => Some(string_values(heap, interner, v)),
        _ => None,
    };
    let file_strings = slots[0].map(|v| string_values(heap, interner, v));
    if let Some(t) = &text_strings
        && t.is_empty()
    {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let (source, filename, is_file) = if let Some(t) = text_strings {
        (t.join("\n"), "<text>".to_string(), false)
    } else if let Some(f) = file_strings {
        let path = f.first().cloned().unwrap_or_default();
        if path.is_empty() {
            return Err(EvalError::Condition("cannot open file ''".to_string()).into());
        }
        let content = r_core::vfile::read_to_string(heap, &path).map_err(|_| {
            RSignal::from(EvalError::Condition(format!("cannot open file '{path}'")))
        })?;
        (content, path, true)
    } else {
        (String::new(), "<text>".to_string(), false)
    };
    // CRLF normalizes to one newline before lexing and positions exactly
    // as the native scanner consumes it.
    let source = source.replace("\r\n", "\n");

    // keep.source resolution exactly as GNU — the explicit argument
    // winning, the option defaulting FALSE in the noninteractive runtime.
    let keep = match slots[4] {
        Some(v) => logical_scalar(heap, v),
        None => match lookup_option(heap, interner, "keep.source") {
            Some(v) => logical_scalar(heap, v),
            None => false,
        },
    };
    let n_limit = match slots[1] {
        Some(v) => match heap.object(v) {
            Some(RObject::Real(vv)) if !vv.is_empty() => {
                if vv[0].is_nan() || vv[0] < 0.0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            Some(RObject::Integer(vv)) if !vv.is_empty() => {
                if vv[0] == i32::MIN || vv[0] < 0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            _ => None,
        },
        None => None,
    };
    if let Some(Some(0)) = n_limit {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let n_limit = n_limit.flatten();

    // srcfile resolution exactly as GNU — an explicit environment flags
    // metadata even with keep.source FALSE, a character never creating
    // one, the default synthesizing a srcfilecopy when keeping source.
    let given_env = match slots[5] {
        Some(v) if matches!(heap.object(v), Some(RObject::Environment { .. })) => Some(v),
        _ => None,
    };
    // explicit NULL or character srcfile suppresses metadata even with
    // keep.source TRUE exactly as GNU's srcfile argument arranges.
    let suppress_env = matches!(slots[5], Some(v) if v == ValueId::NIL || matches!(heap.object(v), Some(RObject::String(_))));
    let srcfile = if let Some(env) = given_env {
        Some(env)
    } else if keep && !suppress_env {
        // text lines preserving trailing empties exactly as splitlines
        // arranges; files dropping the single final terminator piece as
        // readLines arranges.
        let mut lines: Vec<String> = source.split('\n').map(|s| s.to_string()).collect();
        if is_file && source.ends_with('\n') {
            lines.pop();
        }
        Some(make_srcfilecopy(
            heap, interner, &filename, &lines, is_file, &source,
        ))
    } else {
        None
    };

    if srcfile.is_some() || n_limit.is_some() {
        let mut parser = r_core::parser::Parser::new(&source, heap, interner);
        if let Some(env) = srcfile {
            parser.set_srcfile(env);
        }
        parser.set_file_input(is_file);
        return parser
            .parse_with_srcrefs(n_limit)
            .map_err(|error| RSignal::from(EvalError::Condition(error.0)));
    }
    parse_source(heap, interner, &source)
}

/// The synthesized srcfile environment exactly as parse.R's srcfilecopy
/// arranges — empty parent, the source lines and provenance fields,
/// classed c('srcfilecopy','srcfile'), no parseData fabrication.
fn make_srcfilecopy(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    filename: &str,
    lines: &[String],
    is_file: bool,
    source: &str,
) -> ValueId {
    let _ = source;
    let env = r_core::env::new_environment(heap, ValueId::EMPTY_ENV);
    let bind = |heap: &mut Heap,
                interner: &mut SymbolInterner,
                env: ValueId,
                name: &str,
                value: RObject| {
        let id = heap.alloc(value);
        let sym = interner.intern_symbol(name);
        let _ = r_core::env::define(heap, env, sym, id);
    };
    let filename_id = interner.intern_string(filename);
    bind(
        heap,
        interner,
        env,
        "filename",
        RObject::String(vec![filename_id]),
    );
    let line_ids: Vec<_> = lines.iter().map(|l| interner.intern_string(l)).collect();
    bind(heap, interner, env, "lines", RObject::String(line_ids));
    bind(
        heap,
        interner,
        env,
        "isFile",
        RObject::Logical(vec![is_file as i32]),
    );
    bind(
        heap,
        interner,
        env,
        "fixedNewlines",
        RObject::Logical(vec![1]),
    );
    let enc_id = interner.intern_string("unknown");
    bind(heap, interner, env, "Enc", RObject::String(vec![enc_id]));
    // the virtual cwd exactly as GETWD arranges under a path policy —
    // the host cwd never leaking through the sandbox.
    let wd = match heap.io.path_policy.as_ref() {
        Some(policy) => policy.virtual_root.clone(),
        None => std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    };
    let wd_id = interner.intern_string(&wd);
    bind(heap, interner, env, "wd", RObject::String(vec![wd_id]));
    let stamp = if is_file {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), filename)
            .and_then(|host| std::fs::metadata(&host).ok())
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    } else {
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    };
    let stamp_id = heap.alloc(RObject::Real(vec![stamp]));
    let ts_class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let stamp_id =
        copy_with_attrib(heap, interner, stamp_id, "class", ts_class).unwrap_or(stamp_id);
    let ts_sym = interner.intern_symbol("timestamp");
    let _ = r_core::env::define(heap, env, ts_sym, stamp_id);
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("srcfilecopy"),
        interner.intern_string("srcfile"),
    ]));
    copy_with_attrib(heap, interner, env, "class", class).unwrap_or(env)
}

/// GNU's brace-block deparsing exactly — nested braces and if/else
/// lattices rendering across lines with four-space indentation, the
/// keyword prefixes riding the emission exactly as deparse.c arranges.
pub(super) fn format_block_stmt(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    depth: usize,
    prefix: &str,
    lines: &mut Vec<String>,
) {
    let indent = "    ".repeat(depth);
    let head_name = match heap.object(obj) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        },
        _ => None,
    };
    if head_name.as_deref() == Some("{") {
        lines.push(format!("{indent}{prefix}{{"));
        if let Some(RObject::Language { cdr, .. }) = heap.object(obj) {
            let mut cursor = *cdr;
            for _ in 0..10_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                let step = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
                    _ => None,
                };
                match step {
                    Some((car, cdr)) => {
                        format_block_stmt(heap, interner, car, depth + 1, "", lines);
                        cursor = cdr;
                    }
                    _ => break,
                }
            }
        }
        lines.push(format!("{indent}}}"));
        return;
    }
    if head_name.as_deref() == Some("if") {
        let cells: Vec<ValueId> = match heap.object(obj) {
            Some(RObject::Language { cdr, .. }) => {
                let mut out = Vec::new();
                let mut cursor = *cdr;
                for _ in 0..10_000 {
                    if cursor == ValueId::NIL {
                        break;
                    }
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, .. }) => {
                            out.push(*car);
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
                out
            }
            _ => Vec::new(),
        };
        if cells.len() >= 2 {
            let cond = r_core::print::deparse(heap, interner, cells[0]);
            let header = format!("{prefix}if ({cond}) ");
            let body = cells[1];
            let body_braced = match heap.object(body) {
                Some(RObject::Language { car, .. }) => match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
                    _ => false,
                },
                _ => false,
            };
            if body_braced {
                format_block_stmt(heap, interner, body, depth, &header, lines);
            } else {
                lines.push(format!("{indent}{header}"));
                format_block_stmt(heap, interner, body, depth + 1, "", lines);
            }
            if let Some(alt) = cells.get(2) {
                format_block_stmt(heap, interner, *alt, depth, "else ", lines);
            }
            return;
        }
    }
    let stmt = r_core::print::deparse(heap, interner, obj);
    lines.push(format!("{indent}{prefix}{stmt}"));
}

/// Parse source text into the expression vector through the new world's
/// own parser — no legacy session, no bridge import: the migration's
/// canonical path. Syntax errors surface as conditions exactly as GNU's
/// parse() raises them.
pub fn parse_source(heap: &mut Heap, interner: &mut SymbolInterner, source: &str) -> EvalResult {
    // Empty source parses to the empty expression vector exactly as GNU.
    if source.trim().is_empty() {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|error| RSignal::from(EvalError::Condition(error.0)))?;
    Ok(heap.alloc(RObject::Expression(expressions)))
}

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
    for i in 0..100_000usize {
        if cursor == ValueId::NIL {
            break;
        }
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
        // GNU's frame semantics: a symbol bound to a promise in the
        // calling frame substitutes the promise's unevaluated expression;
        // plain bindings and misses leave the symbol standing.
        if matches!(heap.object(env), Some(RObject::Environment { .. })) {
            let sym = interner.intern_symbol(&text);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym)
                && let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(binding.value)
                && *promise_expr != ValueId::MISSING
            {
                return *promise_expr;
            }
        }
        return expr;
    }
    if let Some(RObject::Language { car, cdr, tag }) = heap.object(expr).cloned() {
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
        // actual call lattice rather than the literal symbol "...". The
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
                let substituted = match heap.object(dot_car) {
                    Some(RObject::Promise {
                        expr: promise_expr, ..
                    }) if *promise_expr != ValueId::MISSING => {
                        substitute_in_tree(heap, interner, *promise_expr, env)
                    }
                    _ => substitute_in_tree(heap, interner, dot_car, env),
                };
                expanded.push((substituted, dot_tag));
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

/// The bquote tree walk: a call headed by the symbol `.` evaluates its
/// single argument in the caller's frame and splices the value;
/// pairlist tags ride through the rebuild exactly as GNU.
pub fn bquote_splice(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(RObject::Language { car, cdr, tag }) = heap.object(expr).cloned() {
        let is_dot = match heap.object(car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == ".",
            _ => false,
        };
        if is_dot {
            let arg = match heap.object(cdr) {
                Some(RObject::Pairlist { car, .. }) => Some(*car),
                _ => None,
            };
            if let Some(inner) = arg {
                let evaluated = eval(heap, interner, inner, caller_env)?;
                return force_if_promise(heap, interner, evaluated);
            }
        }
        let new_car = bquote_splice(heap, interner, car, caller_env)?;
        let new_cdr = bquote_splice(heap, interner, cdr, caller_env)?;
        return Ok(heap.alloc(RObject::Language {
            car: new_car,
            cdr: new_cdr,
            tag,
        }));
    }
    if let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(expr).cloned() {
        let new_car = bquote_splice(heap, interner, car, caller_env)?;
        let new_cdr = bquote_splice(heap, interner, cdr, caller_env)?;
        return Ok(heap.alloc(RObject::Pairlist {
            car: new_car,
            cdr: new_cdr,
            tag,
        }));
    }
    Ok(expr)
}

/// Decompose a language object into its element list exactly as GNU's
/// pairlist reading arranges — the head at position one, the argument
/// cars following in order.
pub fn language_elements(heap: &Heap, value: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value) {
        out.push(*car);
        let mut cursor = *cdr;
        for _ in 0..1000 {
            if cursor == ValueId::NIL {
                break;
            }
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

/// match.call() — GNU's call reconstruction: the executing closure's
/// invocation re-rendered with every argument tagged by its formal name,
/// dots splicing exactly as matchArgs arranges post-bind. Since the frame
/// already binds arguments under their matched formal names — the exact
/// matching matchArgs performs — the reconstruction walks formals in
/// order and reads each binding's unevaluated promise expression.
pub fn matchcall_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // expand.dots reads from the tagged arguments; everything else
    // defaults to the innermost activation exactly as GNU's no-arg form.
    let mut expand_dots = true;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag)
            && interner.symbol_name(*name) == "expand.dots"
        {
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            if let Some(RObject::Logical(vals)) = heap.object(v) {
                expand_dots = vals.first().copied().unwrap_or(1) != 0;
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let Some(ctx) = heap.eval.contexts.last() else {
        return Err(EvalError::TypeError("match.call requires an active call").into());
    };
    let (frame, call, closure) = (ctx.frame, ctx.call, ctx.closure);
    let formals = match heap.object(closure) {
        Some(RObject::Closure { formals, .. }) => *formals,
        _ => return Err(EvalError::TypeError("match.call requires a closure").into()),
    };
    let head = match heap.object(call) {
        Some(RObject::Language { car, .. }) => *car,
        _ => return Err(EvalError::TypeError("match.call requires a language call").into()),
    };
    // The promise expression exactly as GNU's reconstruction renders the
    // unevaluated argument — already-forced or plain values answer themselves.
    // Dots forwarding re-wraps the carried promise at each layer, so the
    // original expression hides under one promise layer per forward —
    // unwind exactly as GNU's shared-promise splice presents it.
    let expr_of = |heap: &Heap, v: ValueId| -> ValueId {
        let mut out = v;
        for _ in 0..64 {
            match heap.object(out) {
                Some(RObject::Promise { expr, .. }) => out = *expr,
                _ => break,
            }
        }
        out
    };
    // Walk formals in order emitting formal-tagged entries for every
    // binding present in the frame; dots contents append after.
    let mut entries: Vec<(ValueId, Option<String>)> = Vec::new();
    let mut fcursor = formals;
    let dots_sym = interner.intern_symbol("...");
    while let Some((_fcar, fcdr, ftag)) = pairlist_parts(heap, fcursor) {
        let fname = match heap.object(ftag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        if fname != "..." {
            let sym = interner.intern_symbol(&fname);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, sym)
                && binding.value != ValueId::MISSING
            {
                let expr = expr_of(heap, binding.value);
                entries.push((expr, Some(fname)));
            }
        }
        if fcdr == ValueId::NIL {
            break;
        }
        fcursor = fcdr;
    }
    // Dots contents: expanded they splice with their own tags exactly as
    // GNU's ExpandDots; the unexpanded form binds the pairlist as one
    // `...`-tagged entry.
    let dots_present = r_core::env::lookup_in_frame(heap, frame, dots_sym).is_some();
    if dots_present {
        if expand_dots {
            if let Some(cells) = r_core::eval::dots_cells(heap, interner, frame) {
                for (cell_car, cell_tag) in cells {
                    let expr = expr_of(heap, cell_car);
                    let tag_text = match heap.object(cell_tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            let t = interner.symbol_name(*name).to_string();
                            if t.is_empty() { None } else { Some(t) }
                        }
                        _ => None,
                    };
                    entries.push((expr, tag_text));
                }
            }
        } else if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, dots_sym) {
            entries.push((binding.value, Some("...".to_string())));
        }
    }
    // Build the language object: head then the entries in order.
    let mut chain = ValueId::NIL;
    for (expr, tag_text) in entries.iter().rev() {
        let tag = match tag_text {
            Some(text) => heap.alloc(RObject::Symbol {
                name: interner.intern_symbol(text),
                value: ValueId::NIL,
                internal: ValueId::NIL,
            }),
            None => ValueId::NIL,
        };
        chain = heap.alloc(RObject::Pairlist {
            car: *expr,
            cdr: chain,
            tag,
        });
    }
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: chain,
        tag: ValueId::NIL,
    }))
}

pub(super) fn missing_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // missing(x) inspects the UNEVALUATED symbol — TRUE exactly when
    // the frame binding is the missing-argument sentinel.
    let raw = raw_args(heap, args);
    let mut missing = false;
    if let Some(first) = raw.first()
        && let Some(RObject::Symbol { name, .. }) = heap.object(*first)
    {
        let sym = *name;
        missing = match r_core::env::lookup_in_frame(heap, caller_env, sym) {
            Some(binding) => {
                binding.value == ValueId::MISSING
                    || heap.eval.missing_formals.contains(&(caller_env, sym))
            }
            None => false,
        };
        // GNU's missing(...) lattice exactly — TRUE exactly when
        // the frame's dots pairlist carries no arguments.
        if sym == interner.intern_symbol("...") {
            // GNU's missing(...) exactly — the dots cells empty
            // exactly as the frame arrangement arranges.
            missing = match r_core::eval::dots_cells(heap, interner, caller_env) {
                Some(cells) => cells.is_empty(),
                None => true,
            };
        }
    }
    Ok(heap.alloc(RObject::Logical(vec![missing as i32])))
}

pub(super) fn withvisible_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // withVisible captures the evaluation's own visibility into a
    // two-element named list exactly as GNU.
    let raw = raw_args(heap, args);
    let expr = match raw.first() {
        Some(e) => *e,
        None => {
            return Err(EvalError::TypeError("withVisible requires an expression").into());
        }
    };
    let value = eval(heap, interner, expr, caller_env)?;
    let visible = heap.eval.visible;
    let visible_flag = heap.alloc(RObject::Logical(vec![visible as i32]));
    let result = heap.alloc(RObject::List(vec![value, visible_flag]));
    let names_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("value"),
        interner.intern_string("visible"),
    ]));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn as_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The list head becomes the call's function position exactly
    // as GNU — the remaining elements the argument chain.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let items: Vec<ValueId> = match heap.object(operands[0]) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("as.call requires a list").into()),
    };
    if items.is_empty() {
        return Err(EvalError::TypeError("invalid length 0 argument").into());
    }
    let head = items[0];
    let mut chain = ValueId::NIL;
    for item in items[1..].iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag: ValueId::NIL,
        });
    }
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: chain,
        tag: ValueId::NIL,
    }))
}

pub(super) fn call_builtin(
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
    // GNU's evaluation lattice exactly — every trailing argument
    // evaluating before insertion, the constructed call carrying
    // the values exactly as call() arranges.
    let mut chain = ValueId::NIL;
    let mut tail_nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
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

pub(super) fn dots_length_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Dots introspection reads the visible pairlist exactly as
    // GNU — missing dots mean zero-length answers.
    let dots_sym = interner.intern_symbol("...");
    let cells = r_core::eval::dots_cells(heap, interner, caller_env).unwrap_or_default();
    let _ = dots_sym;
    match id {
        DOTS_LENGTH => Ok(heap.alloc(RObject::Integer(vec![cells.len() as i32]))),
        DOTS_NAMES => {
            let names: Vec<_> = cells
                .iter()
                .map(|(_, tag)| match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        // The copy is load-bearing — interning needs
                        // &mut while symbol_name holds &, so the string
                        // must materialize first exactly as the borrow
                        // discipline requires.
                        let sym = interner.symbol_name(*name).to_string();
                        interner.intern_string(&sym)
                    }
                    _ => interner.intern_string(""),
                })
                .collect();
            Ok(heap.alloc(RObject::String(names)))
        }
        _ => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let index = first_real(heap, operands[0]).map_err(RSignal::from)? as usize;
            r_core::eval::dots_elt(heap, interner, caller_env, index)
                .ok_or(EvalError::TypeError("dots index out of range").into())
        }
    }
}

pub(super) fn pairlist_ctor_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // pairlist(...) links its evaluated arguments into the chain,
    // argument tags riding exactly as GNU's dotted-pair shape.
    let mut nodes: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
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

pub(super) fn as_pairlist_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // List-to-chain conversion — the names attribute becomes the
    // node tags exactly as GNU.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let items: Vec<ValueId> = match heap.object(operands[0]) {
        Some(RObject::List(vals)) => vals.clone(),
        _ => return Err(EvalError::TypeError("as.pairlist requires a list").into()),
    };
    let names: Vec<String> = get_attrib(heap, interner, operands[0], "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    let mut chain = ValueId::NIL;
    for (index, item) in items.iter().enumerate().rev() {
        let tag = match names.get(index) {
            Some(n) if !n.is_empty() => {
                let sym = interner.intern_symbol(&n.clone());
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            }
            _ => ValueId::NIL,
        };
        chain = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: chain,
            tag,
        });
    }
    Ok(chain)
}

pub(super) fn on_exit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exit-handler registration: the expression stays
    // UNEVALUATED until the enclosing frame exits. Plain on.exit
    // replaces; add=TRUE appends; after=FALSE prepends; a NULL
    // expression without add clears the handlers outright.
    let mut expr = ValueId::NIL;
    let mut add = false;
    let mut after = true;
    let mut positional_seen = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        match tname.as_deref() {
            Some("add") => {
                let v = eval(heap, interner, car, caller_env)?;
                let v = force_if_promise(heap, interner, v)?;
                add = logical_scalar(heap, v);
            }
            Some("after") => {
                let v = eval(heap, interner, car, caller_env)?;
                let v = force_if_promise(heap, interner, v)?;
                after = logical_scalar(heap, v);
            }
            _ => {
                if !positional_seen {
                    expr = car;
                    positional_seen = true;
                }
            }
        }
        cursor = next;
    }
    let is_null_expr = expr == ValueId::NIL || matches!(heap.object(expr), Some(RObject::Nil));
    let handlers = heap.eval.exit_handlers.entry(caller_env).or_default();
    if is_null_expr && !add {
        handlers.clear();
    } else if is_null_expr {
        // on.exit(NULL, add=TRUE) is a no-op exactly as GNU.
    } else if !add {
        handlers.clear();
        handlers.push(expr);
    } else if after {
        handlers.push(expr);
    } else {
        handlers.insert(0, expr);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn sys_call_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // sys.call(which) — negative or absent indexing reads the
    // innermost activation exactly as GNU's default.
    let raw = raw_args(heap, args);
    let which = match raw.first() {
        Some(expr) => {
            let v = eval(heap, interner, *expr, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            first_real(heap, v).unwrap_or(-1.0) as i64
        }
        None => -1,
    };
    let len = heap.eval.contexts.len() as i64;
    let index = if which <= 0 { len + which } else { which };
    match heap
        .eval
        .contexts
        .get(index.max(0) as usize)
        .or_else(|| heap.eval.contexts.last())
    {
        Some(ctx) => Ok(ctx.call),
        None => Ok(ValueId::NIL),
    }
}

pub(super) fn sys_frame_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Frame numbering reads innermost-first at the top exactly as
    // GNU — sys.frame(sys.nframe()) is the innermost activation.
    let raw = raw_args(heap, args);
    let which = match raw.first() {
        Some(expr) => {
            let v = eval(heap, interner, *expr, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            first_real(heap, v).unwrap_or(0.0) as i64
        }
        None => 0,
    };
    let len = heap.eval.contexts.len() as i64;
    let index = if which == len {
        len - 1
    } else if which < len && which > 0 {
        which - 1
    } else {
        len - 1
    };
    match heap
        .eval
        .contexts
        .get(index.max(0) as usize)
        .or_else(|| heap.eval.contexts.last())
    {
        Some(ctx) => Ok(ctx.frame),
        None => Ok(caller_env),
    }
}

pub(super) fn parent_frame_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's parent frame is the environment the invocation was
    // evaluated in — the calling environment exactly as the
    // context record carries — not the parent closure's own
    // execution frame. The distinction is load-bearing inside
    // local() and eval frames: bindings written into the body's
    // fresh environment are visible through parent.frame()
    // precisely because the call happened there. The n argument
    // walks the calling chain exactly as GNU — each generation
    // outward is one context's calling environment.
    let n = {
        let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
        operands
            .first()
            .and_then(|v| match heap.object(*v) {
                Some(RObject::Real(vals)) => vals.first().map(|x| *x as usize),
                Some(RObject::Integer(vals)) => vals.first().map(|x| *x as usize),
                _ => None,
            })
            .unwrap_or(1)
    };
    let len = heap.eval.contexts.len();
    if len >= n && n >= 1 {
        Ok(heap.eval.contexts[len - n].callenv)
    } else {
        Ok(caller_env)
    }
}

pub(super) fn cstack_info_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // A named integer vector exactly as GNU — not a list.
    let entries: [(&str, i32); 4] = [
        ("size", 8388608),
        ("current", 0),
        ("direction", 1),
        ("eval_depth", 0),
    ];
    let result = heap.alloc(RObject::Integer(entries.iter().map(|(_, v)| *v).collect()));
    let names: Vec<_> = entries
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn forceandcall_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // forceAndCall(n, fun, ...) — strictness makes forcing a no-op;
    // dispatch the trailing arguments exactly as do.call splices.
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::TypeError("forceAndCall requires arguments").into());
    }
    let fun = eval(heap, interner, raw[1], caller_env)?;
    let mut arg_node = ValueId::NIL;
    for expr in raw[2..].iter().rev() {
        let v = eval(heap, interner, *expr, caller_env)?;
        let forced = heap.alloc(RObject::Promise {
            expr: v,
            env: caller_env,
            value: v,
        });
        arg_node = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: arg_node,
            tag: ValueId::NIL,
        });
    }
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = r_core::eval::apply_closure_with_id(
                heap, interner, formals, body, env, arg_node, caller_env, fun,
            )?;
            force_if_promise(heap, interner, applied)
        }
        Some(RObject::Primitive(builtin)) => {
            call_primitive_inner(heap, interner, builtin, arg_node, caller_env)
        }
        _ => Err(EvalError::TypeError("forceAndCall requires a function").into()),
    }
}

pub(super) fn do_call_builtin(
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
            Some(s) if !s.is_empty() && s != "\0NA" => {
                let sym = interner.intern_symbol(s);
                heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                })
            }
            _ => ValueId::NIL,
        };
        arg_node = heap.alloc(RObject::Pairlist {
            car: *item,
            cdr: arg_node,
            tag,
        });
    }
    let call_obj = heap.alloc(RObject::Language {
        car: head,
        cdr: arg_node,
        tag: ValueId::NIL,
    });
    eval(heap, interner, call_obj, envir_v)
}

pub(super) fn quote_builtin(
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

pub(super) fn tilde_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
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

pub(super) fn expression_builtin(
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

pub(super) fn eval_builtin(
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
    // GNU's data lattice exactly as eval.c arranges — a list or
    // data.frame envir evaluating inside a frame binding the named
    // elements exactly as the data-mask arrangement arranges, the
    // enclosure answering enclos or the caller's frame.
    let enclos = operands
        .get(2)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::Environment { .. }) => Some(*v),
            _ => None,
        })
        .unwrap_or(caller_env);
    let eval_env = match operands.get(1).map(|v| heap.object(*v).cloned()) {
        Some(Some(RObject::Environment { .. })) => operands[1],
        Some(Some(RObject::List(items))) => {
            let frame = r_core::env::new_environment(heap, enclos);
            let names_attr = get_attrib(heap, interner, operands[1], "names");
            let names: Vec<String> = match names_attr {
                Some(n) => string_vec(heap, interner, n),
                None => Vec::new(),
            };
            for (pos, item) in items.iter().enumerate() {
                if let Some(name) = names.get(pos)
                    && !name.is_empty()
                {
                    let sym = interner.intern_symbol(name);
                    let _ = r_core::env::define(heap, frame, sym, *item);
                }
            }
            frame
        }
        _ => caller_env,
    };
    match heap.object(operands[0]) {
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

pub(super) fn formals_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The closure's formals pairlist as a named list — defaults
    // ride as their expressions, missing defaults as the empty
    // symbol exactly as GNU's formals list.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let formals = match heap.object(operands[0]) {
        Some(RObject::Closure { formals, .. }) => Some(*formals),
        _ => None,
    };
    let mut items = Vec::new();
    let mut names = Vec::new();
    let mut cursor = formals.unwrap_or(ValueId::NIL);
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        names.push(name);
        let item = if car == ValueId::MISSING || car == ValueId::NIL {
            // The missing default rides as the empty symbol — its
            // typeof reads symbol exactly as GNU's missing marker.
            let empty = interner.intern_symbol("");
            heap.alloc(RObject::Symbol {
                name: empty,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            })
        } else {
            car
        };
        items.push(item);
        cursor = next;
    }
    let result = heap.alloc(RObject::List(items));
    if names.iter().any(|n| !n.is_empty()) {
        let interned: Vec<r_core::intern::InternedStr> =
            names.iter().map(|s| interner.intern_string(s)).collect();
        let names_vec = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, result, "names", names_vec).map_err(RSignal::from);
    }
    Ok(result)
}
