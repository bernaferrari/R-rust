//! S3 method lookup, class-vector resolution, error attribution, and method application.

use super::super::*;

/// GNU's R_LookupMethod for internal-generic dispatch: the calling
/// environment chain answers first (lazily bound promises forced,
/// non-function bindings skipped), then base's registered S3-methods table
/// supplies namespace-registered methods the chain cannot reach. The flag
/// reports whether the method is lexically visible, so callers may keep the
/// method-name symbol as the visible call head; a table-only method must
/// head its call with the closure itself because the symbol cannot resolve.
pub(in crate::primitives) fn resolve_s3_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: r_core::intern::SymId,
) -> Result<Option<(ValueId, bool)>, RSignal> {
    if let Some(method) = lookup_method_function_in_chain(heap, interner, caller_env, sym)?
        && matches!(heap.object(method), Some(RObject::Closure { .. }))
    {
        return Ok(Some((method, true)));
    }
    Ok(
        lookup_chain_or_base_s3_method(heap, interner, ValueId::EMPTY_ENV, sym)?
            .map(|method| (method, false)),
    )
}

/// Check closure identity after method resolution. A replacement, edited
/// body or debugging hook needs the R method frame.
pub(in crate::primitives) fn original_method(
    heap: &Heap,
    sym: r_core::intern::SymId,
    method: ValueId,
) -> bool {
    matches!(heap.object(method), Some(RObject::Closure { formals, body, env })
        if heap.packages.default_methods.get(&sym) == Some(&[method, *formals, *body, *env])
            && !heap.eval.debugged.contains(&method))
}

/// A native S3 implementation has no closure frame to supply the call
/// for a condition. Use the selected class and the original arguments,
/// preserving lazy subscripts and any call already set by nested code.
pub(in crate::primitives) fn attribute_native_method_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    class: &str,
    error: RSignal,
) -> RSignal {
    if heap.conditions.error_call == ValueId::NIL && heap.eval.primitive_call != ValueId::NIL {
        let mut pending = Err(error);
        let _source = heap.hold_pending_error(&mut pending);
        let name = match r_core::diagnostic::checked_message(heap, [generic, ".", class]) {
            Ok(text) => text,
            Err(denied) => return denied.into(),
        };
        let _charge = match heap.reserve_diagnostic(name.capacity()) {
            Ok(charge) => charge,
            Err(denied) => return denied.into(),
        };
        let method_call =
            r_core::eval::rewrite_call_head(heap, interner, heap.eval.primitive_call, &name);
        let frames = [
            r_core::eval::TraceFrame::named(
                interner.intern_symbol(generic),
                heap.eval.primitive_call,
            ),
            r_core::eval::TraceFrame::named(interner.intern_symbol(&name), method_call),
        ];
        r_core::eval::set_error_call_with_frames(heap, interner, method_call, &frames);
        return match pending {
            Err(attributed) => attributed,
            Ok(_) => EvalError::Condition("unexpected evaluation success".to_string()).into(),
        };
    }
    error
}

/// The visible head for an S3 method call: the method-name symbol when the
/// method is lexically visible from the caller, the closure otherwise.
pub(super) fn s3_method_call_head(
    heap: &mut Heap,
    sym: r_core::intern::SymId,
    method: ValueId,
    lexical: bool,
) -> ValueId {
    if lexical {
        heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    } else {
        method
    }
}

/// Formal classes registered during startup do not necessarily have a
/// cached S3 chain yet. Ask methods for the same inheritance chain that
/// cache_class installs when a class is defined interactively.
pub(in crate::primitives) fn dispatch_classes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
) -> Result<Vec<String>, RSignal> {
    let classes = class_vector(heap, interner, object);
    if heap.eval.methods_dispatch_disabled || !heap.get(object).is_some_and(|slot| slot.flags.s4())
    {
        return Ok(classes);
    }
    let Some(name) = classes.first() else {
        return Ok(classes);
    };
    if let Some(chain) = heap.eval.s4_s3_extends.get(name) {
        return Ok(chain.clone());
    }
    let Some(namespace) = heap.packages.package_registry.get("methods").copied() else {
        return Ok(classes);
    };
    let Some(class) = get_attrib(heap, interner, object, "class") else {
        return Ok(classes);
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(object);
    roots.protect(class);
    let symbol = interner.intern_symbol(".extendsForS3");
    let Some(binding) = r_core::env::lookup_in_frame(heap, namespace, symbol) else {
        return Ok(classes);
    };
    let fun = roots.protect(force_if_promise(heap, interner, binding.value)?);
    let chain = apply_fun_to(heap, interner, fun, class, namespace)?;
    let chain = string_vec(heap, interner, chain);
    if chain.is_empty() {
        return Ok(classes);
    }
    heap.eval.s4_s3_extends.insert(name.clone(), chain.clone());
    Ok(chain)
}

/// The class attribute as a vector of class names — empty when unclassed.
pub fn class_vector(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    match get_attrib(heap, interner, value, "class") {
        Some(id) => {
            let classes: Vec<String> = string_vec(heap, interner, id)
                .into_iter()
                .filter(|s| s != "\0NA")
                .collect();
            if !classes.is_empty() {
                return classes;
            }
            implicit_class_vector(heap, interner, value)
        }
        // GNU's implicitClass table exactly — unclassed objects dispatch
        // on their implicit classes exactly as UseMethod arranges.
        None => implicit_class_vector(heap, interner, value),
    }
}

/// GNU's `.class2` default class vector — the dispatch classes unclassed
/// objects carry. Dimensioned values prepend matrix/array exactly as
/// Type2DefaultClass arranges, numeric types expose their type/numeric
/// pair, expression vectors expose `expression`, and language objects
/// expose the grammar head (`(`, `{`, `if`, `for`, `while`, `=`, `<-`)
/// rather than the ordinary `call` fallback.
pub fn implicit_class_vector(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<String> {
    let language_head = match heap.object(value) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => {
                let text = interner.symbol_name(*name);
                Some(match text {
                    "if" | "for" | "while" | "=" | "<-" | "(" | "{" => text,
                    _ => "call",
                })
            }
            _ => Some("call"),
        },
        _ => None,
    };
    let mut base: Vec<String> = if let Some(head) = language_head {
        vec![head.to_string()]
    } else {
        match heap.object(value) {
            Some(RObject::Real(_)) => vec!["double".to_string(), "numeric".to_string()],
            Some(RObject::Integer(_)) => vec!["integer".to_string(), "numeric".to_string()],
            Some(RObject::Logical(_)) => vec!["logical".to_string()],
            Some(RObject::String(_)) => vec!["character".to_string()],
            Some(RObject::Complex(_)) => vec!["complex".to_string()],
            Some(RObject::Raw(_)) => vec!["raw".to_string()],
            Some(RObject::List(_)) => vec!["list".to_string()],
            Some(RObject::Expression(_)) => vec!["expression".to_string()],
            Some(RObject::Symbol { .. }) => vec!["name".to_string()],
            Some(RObject::Environment { .. }) => vec!["environment".to_string()],
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_)) => {
                vec!["function".to_string()]
            }
            Some(RObject::Pairlist { .. }) => vec![types::type_name(heap, value).to_string()],
            Some(RObject::Nil) | None => vec!["NULL".to_string()],
            Some(RObject::Bytecode(_)) => vec!["bytecode".to_string()],
            Some(RObject::External(_)) => vec!["externalptr".to_string()],
            _ => Vec::new(),
        }
    };
    if base.is_empty() {
        return base;
    }
    if let Some(dim) = get_attrib(heap, interner, value, "dim") {
        match vector_length(heap, dim) {
            Some(2) => {
                let mut out = vec!["matrix".to_string(), "array".to_string()];
                // GNU's language class vector has no intrinsic type part; other
                // objects append their type/numeric tail unchanged.
                if language_head.is_some() {
                    out.pop();
                    out.push(base[0].clone());
                } else {
                    out.extend(base);
                }
                base = out;
            }
            Some(n) if n > 0 => {
                let mut out = vec!["array".to_string()];
                if language_head.is_some() {
                    out.push(base[0].clone());
                } else {
                    out.extend(base);
                }
                base = out;
            }
            _ => {}
        }
    }
    base
}

/// Apply an S3 method closure to the object with the pre-forced promise
/// discipline exactly as the apply family — the object passes as a value,
/// never as a re-evaluated expression.
pub fn s3_apply(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    object: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's forwarding exactly: the method inherits the generic's
    // arguments — every frame binding passes through as a symbol
    // reference into the generic frame, so promises chain rather than
    // re-evaluate and the method's formals re-match by name and position
    // exactly as if the method had been called in the generic's place.
    let matched_closure = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|context| context.frame == caller_env)
        .and_then(|context| heap.object(context.closure));
    let frame_entries: Vec<r_core::intern::SymId> =
        if let Some(RObject::Closure { formals, .. }) = matched_closure {
            // Only formal bindings become arguments. A method frame also
            // holds dispatch metadata, temporary locals and on.exit state.
            let mut entries = Vec::new();
            let mut cursor = *formals;
            while let Some((_, next, tag)) = pairlist_parts(heap, cursor) {
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    entries.push(*name);
                }
                cursor = next;
            }
            entries
        } else {
            match heap.object(caller_env) {
                Some(RObject::Environment { frame, .. }) => frame
                    .ordered_bindings()
                    .unwrap_or_default()
                    .iter()
                    .map(|(sym, _)| *sym)
                    .collect(),
                _ => Vec::new(),
            }
        };
    // The dots contents splice into the forwarded arguments exactly as
    // GNU arranges: the method re-matches the generic's original arguments,
    // so names absorbed into `...` by the generic reach the method's own
    // formals through their tags.
    let dots_cells = r_core::eval::dots_cells(heap, interner, caller_env).unwrap_or_default();
    let mut arg_node = ValueId::NIL;
    for (cell, tag) in dots_cells.iter().rev() {
        arg_node = heap.alloc(RObject::Pairlist {
            car: *cell,
            cdr: arg_node,
            tag: *tag,
        });
    }
    for sym in frame_entries.iter().rev() {
        let name_text = interner.symbol_name(*sym).to_string();
        if name_text == "..." {
            continue;
        }
        // Match GNU's missing-argument propagation: a formal missing in the
        // generic never forwards into the method, so the method's own
        // missing() arrangement answers exactly as if the caller had
        // omitted it there.
        let is_missing = r_core::env::lookup_in_frame(heap, caller_env, *sym)
            .is_some_and(|b| b.omitted || b.value == ValueId::MISSING);
        if is_missing {
            continue;
        }
        let sym_obj = heap.alloc(RObject::Symbol {
            name: *sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        arg_node = heap.alloc(RObject::Pairlist {
            car: sym_obj,
            cdr: arg_node,
            tag: ValueId::NIL,
        });
    }
    if frame_entries.is_empty() {
        let forced = heap.alloc(RObject::Promise {
            expr: object,
            env: caller_env,
            value: object,
        });
        arg_node = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
    }
    s3_apply_args(heap, interner, method, arg_node, caller_env)
}

/// Invoke a resolved S3 method with a prepared argument pairlist —
/// closures applying through the shared invocation path, primitives
/// dispatching directly, everything else rejecting as not callable.
pub(in crate::primitives) fn s3_apply_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    arg_node: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    s3_apply_args_named(heap, interner, method, arg_node, caller_env, None)
}

/// Invoke an S3 method, optionally rewriting the dispatched call head to
/// the concrete method name exactly as GNU's UseMethod context arranges.
/// The arguments and calling environments remain the generic's —
/// only attribution-sensitive call metadata changes.
pub(in crate::primitives) fn s3_apply_args_named(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    arg_node: ValueId,
    caller_env: ValueId,
    method_name: Option<r_core::intern::SymId>,
) -> EvalResult {
    s3_apply_args_named_with_call(
        heap,
        interner,
        method,
        arg_node,
        caller_env,
        method_name,
        None,
        None,
    )
}

/// The supplied arguments include cached promises. Keep the primitive's
/// original syntax separately for sys.call(), conditionCall() and forwarding.
pub(in crate::primitives) fn apply_primitive_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    args: ValueId,
    caller_env: ValueId,
    name: r_core::intern::SymId,
) -> EvalResult {
    s3_apply_args_named_with_call(
        heap,
        interner,
        method,
        args,
        caller_env,
        Some(name),
        Some(heap.eval.primitive_call),
        Some(caller_env),
    )
}

/// Invoke an S3 method with explicit call metadata when the generic entry
/// point is primitive. Closure generics already carry their invocation in
/// the evaluator context stack; primitive graphics generics do not, so the
/// wrapper supplies the active primitive call and its caller environment
/// explicitly. `match.call` inside methods such as plot.formula depends on
/// exactly that metadata.
#[allow(clippy::too_many_arguments)]
pub(super) fn s3_apply_args_named_with_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    method: ValueId,
    arg_node: ValueId,
    caller_env: ValueId,
    method_name: Option<r_core::intern::SymId>,
    call_override: Option<ValueId>,
    callenv_override: Option<ValueId>,
) -> EvalResult {
    let original_call = call_override.unwrap_or_else(|| {
        heap.eval
            .contexts
            .last()
            .map(|ctx| ctx.call)
            .unwrap_or(ValueId::NIL)
    });
    let dispatch_call = match (method_name, heap.object(original_call).cloned()) {
        (Some(name), Some(RObject::Language { cdr, tag, .. })) => {
            let head = heap.alloc(RObject::Symbol {
                name,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            heap.alloc(RObject::Language {
                car: head,
                cdr,
                tag,
            })
        }
        _ => original_call,
    };
    match heap.object(method).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            // Match GNU's dispatch context: the method's context
            // carries the calling frame's original argument call with the
            // concrete method head, so sys.call, match.call, and deferred
            // warnings read g.default(...) rather than g(...).
            // The calling environment reads the generic's own caller —
            // parent.frame() inside the method resolving exactly where
            // the user invoked the generic, argument promises still
            // forcing in the generic's frame exactly as GNU arranges.
            let generic_callenv = callenv_override.or_else(|| {
                heap.eval
                    .contexts
                    .iter()
                    .rev()
                    .find(|ctx| ctx.frame == caller_env)
                    .map(|ctx| ctx.callenv)
            });
            let mut bindings = Vec::new();
            if let Some(name) = method_name
                && let Some((generic, _, rest)) = heap.eval.s3_dispatch.last().cloned()
            {
                let method = interner.symbol_name(name).to_owned();
                let classes = method
                    .strip_prefix(&format!("{generic}."))
                    .into_iter()
                    .filter(|s| *s != "default")
                    .chain(rest.iter().map(String::as_str))
                    .map(|s| interner.intern_string(s))
                    .collect();
                for (name, values) in [
                    (".Generic", vec![interner.intern_string(&generic)]),
                    (".Method", vec![interner.intern_string(&method)]),
                    (".Class", classes),
                ] {
                    bindings.push((
                        interner.intern_symbol(name),
                        heap.alloc(RObject::String(values)),
                    ));
                }
                bindings.push((
                    interner.intern_symbol(".GenericCallEnv"),
                    generic_callenv.unwrap_or(caller_env),
                ));
                if heap.eval.contexts.last().is_some_and(|ctx| {
                    call_override == Some(ctx.call)
                        && matches!(heap.object(ctx.closure), Some(RObject::Primitive(_)))
                }) {
                    let group = heap.alloc(RObject::String(vec![interner.intern_string("")]));
                    bindings.push((interner.intern_symbol(".Group"), group));
                    if let Some(base) = heap.packages.base_env_id {
                        bindings.push((interner.intern_symbol(".GenericDefEnv"), base));
                    }
                } else if let Some(def_env) = r_core::env::lookup_in_frame(
                    heap,
                    caller_env,
                    interner.intern_symbol(".GenericDefEnv"),
                )
                .map(|b| b.value)
                .filter(|&v| v != ValueId::UNBOUND)
                {
                    // NextMethod() invokes the next method from the active
                    // method's frame; keep the generic's .GenericDefEnv so
                    // chained dispatches still see non-base package S3 tables.
                    bindings.push((interner.intern_symbol(".GenericDefEnv"), def_env));
                } else if let Some(ctx) = heap
                    .eval
                    .contexts
                    .iter()
                    .rev()
                    .find(|c| c.frame == caller_env)
                    && let Some(RObject::Closure { env, .. }) = heap.object(ctx.closure)
                {
                    bindings.push((interner.intern_symbol(".GenericDefEnv"), *env));
                }
            }
            let applied = r_core::eval::apply_closure_with_bindings(
                heap,
                interner,
                formals,
                body,
                env,
                arg_node,
                caller_env,
                dispatch_call,
                method,
                generic_callenv,
                &bindings,
            )?;
            force_if_promise(heap, interner, applied)
        }
        Some(RObject::Primitive(builtin)) => {
            let roots = heap.eval.eval_roots.frame();
            let saved = roots.protect(heap.eval.primitive_call);
            heap.eval.primitive_call = roots.protect(dispatch_call);
            let result = call_primitive(heap, interner, builtin, arg_node, caller_env);
            heap.eval.primitive_call = saved;
            result
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// The first frame binding in insertion order — retained for dispatch
/// callers whose synthetic invocation has no closure context.
pub fn first_frame_value(heap: &Heap, env: ValueId) -> Option<ValueId> {
    match heap.object(env) {
        Some(RObject::Environment { frame, .. }) => frame
            .ordered_bindings()?
            .first()
            .map(|(_, binding)| binding.value),
        _ => None,
    }
}

/// GNU findFunInEnvRange's function lookup over one environment chain:
/// a non-function binding does not mask a method farther out or in the
/// registered-methods table; the walk simply continues past it.
pub(in crate::primitives) fn lookup_method_function_in_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    start: ValueId,
    sym: r_core::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    let mut cursor = start;
    for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            break;
        }
        if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym)
            && binding.value != ValueId::UNBOUND
        {
            let value = force_if_promise(heap, interner, binding.value)?;
            if matches!(
                heap.object(value),
                Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
            ) {
                return Ok(Some(value));
            }
        }
        match heap.object(cursor) {
            Some(RObject::Environment { enclos, .. }) => cursor = *enclos,
            _ => break,
        }
    }
    Ok(None)
}

/// Resolve a method closure first through the calling environment chain and
/// then through base's registered S3-methods table, exactly as GNU's
/// R_LookupMethod search arranges for internal generic dispatch.
pub(super) fn lookup_chain_or_base_s3_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    sym: r_core::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    if let Some(method) = lookup_method_function_in_chain(heap, interner, caller, sym)? {
        return Ok(Some(method));
    }
    let table = heap
        .packages
        .base_env_id
        .and_then(|base| {
            r_core::env::lookup_in_frame(heap, base, interner.intern_symbol(".__S3MethodsTable__."))
        })
        .map(|binding| binding.value);
    let Some(table) = table else {
        return Ok(None);
    };
    let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) else {
        return Ok(None);
    };
    let method = force_if_promise(heap, interner, binding.value)?;
    if matches!(heap.object(method), Some(RObject::Closure { .. })) {
        Ok(Some(method))
    } else {
        Ok(None)
    }
}
