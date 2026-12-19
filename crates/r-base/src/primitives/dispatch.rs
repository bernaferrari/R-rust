use super::*;

/// The result of GNU's DispatchOrEval pre-pass: either the S3 method's
/// answer, or the original argument lattice as promises with the dispatch
/// object's first forcing already cached. Primitive fallback paths must
/// evaluate `promised_args`, never the raw call again — that is what makes
/// a side-effecting first argument evaluate exactly once whether or not a
/// method is found.
pub struct DispatchOrEvalProbe {
    pub dispatched: Option<ValueId>,
    pub promised_args: ValueId,
    pub object: ValueId,
    pub(super) argc: usize,
}

/// GNU eval.c's DispatchOrEval lattice in the form primitive implementations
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
pub(super) fn probe_primitive_methods(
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
pub(super) fn probe_internal_methods(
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

/// `unique(x, incomparables, fromLast)` — GNU's deduplication exactly:
/// first occurrences in original order (last occurrences with fromLast,
/// still in original order), NaN compared bitwise so NaN and NA_real_
/// dedupe separately, the string sentinel dedupes as one NA, and values
/// matching incomparables never compare at all — every occurrence stays.
/// GNU's internal genericity lattice — when the first argument carries a
/// class and `<generic>.<class>` resolves to a closure in the caller
/// lattice, dispatch through the method exactly as UseMethod arranges,
/// the first argument passing evaluated exactly as dispatch arranges.
/// Returns Some(result) when dispatch occurred, None for the default path.
/// GNU's R_LookupMethod for internal-generic dispatch: the calling
/// environment chain answers first (lazily bound promises forced,
/// non-function bindings skipped), then base's registered S3-methods table
/// supplies namespace-registered methods the chain cannot reach. The flag
/// reports whether the method is lexically visible, so callers may keep the
/// method-name symbol as the visible call head; a table-only method must
/// head its call with the closure itself because the symbol cannot resolve.
pub(super) fn resolve_s3_method(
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

/// A native S3 implementation has no closure frame to supply the call
/// for a condition. Use the selected class and the original arguments,
/// preserving lazy subscripts and any call already set by nested code.
pub(super) fn attribute_native_method_error(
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
        return pending.expect_err("attributing an error cannot make it a success");
    }
    error
}

/// The visible head for an S3 method call: the method-name symbol when the
/// method is lexically visible from the caller, the closure otherwise.
fn s3_method_call_head(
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
                    // The argument lattice carries the call's tags exactly
                    // as the original pairlist arranges.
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

/// GNU's DispatchOrEval lattice over pre-evaluated operands exactly as
/// do_length's arrangement arranges — the strict primitive has already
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

/// Formal classes registered during startup do not necessarily have a
/// cached S3 chain yet. Ask methods for the same inheritance chain that
/// cache_class installs when a class is defined interactively.
pub(super) fn dispatch_classes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
) -> Result<Vec<String>, RSignal> {
    let classes = class_vector(heap, interner, object);
    if heap.eval.methods_dispatch_disabled || !heap.get(object).is_some_and(|slot| slot.flags.s4) {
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

/// GNU's `.class2` default lattice — the dispatch classes unclassed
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
                // GNU's language lattice has no intrinsic type part; other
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
        // GNU's missingness lattice exactly — a formal missing in the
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

/// Invoke a resolved S3 method over an already-arranged argument lattice —
/// closures applying through the shared invocation path, primitives
/// dispatching directly, everything else rejecting as not callable.
pub(super) fn s3_apply_args(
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
/// The argument lattice and calling environments remain the generic's —
/// only attribution-sensitive call metadata changes.
pub(super) fn s3_apply_args_named(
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
pub(super) fn apply_primitive_method(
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
fn s3_apply_args_named_with_call(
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
            // GNU's dispatch lattice exactly — the method's context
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
/// callers whose synthetic lattice genuinely has no closure context.
pub fn first_frame_value(heap: &Heap, env: ValueId) -> Option<ValueId> {
    match heap.object(env) {
        Some(RObject::Environment { frame, .. }) => frame
            .ordered_bindings()?
            .first()
            .map(|(_, binding)| binding.value),
        _ => None,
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
            RSignal::Error(EvalError::Condition(format!(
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
        // where it appears in the supplied lattice.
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

/// Registered-method table for the small lattice of graphics generics whose
/// rport entry points are primitive rather than the GNU R-level generic
/// closures. plot's known generic home is base; lines and points belong to
/// graphics exactly as .knownS3Generics arranges.
fn primitive_graphics_method_table(
    heap: &Heap,
    interner: &mut SymbolInterner,
    generic: &str,
) -> Option<ValueId> {
    if generic == "plot" {
        return heap.packages.base_env_id.and_then(|base| {
            r_core::env::lookup_in_frame(heap, base, interner.intern_symbol(".__S3MethodsTable__."))
                .map(|binding| binding.value)
        });
    }
    if matches!(generic, "lines" | "points" | "boxplot") {
        return heap
            .packages
            .namespace_runtime
            .get("graphics")
            .and_then(|runtime| runtime.s3methods_env);
    }
    None
}

/// Resolve one registered method in the generic-home table, forcing the
/// delayed namespace binding only after the user-visible search chain has
/// been exhausted exactly as GNU's S3 method lookup arranges.
fn registered_graphics_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    sym: r_core::intern::SymId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(table) = primitive_graphics_method_table(heap, interner, generic) else {
        return Ok(None);
    };
    let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) else {
        return Ok(None);
    };
    let method = force_if_promise(heap, interner, binding.value)?;
    if matches!(
        heap.object(method),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        Ok(Some(method))
    } else {
        Ok(None)
    }
}

/// Shared DispatchOrEval probe for the primitive graphics generics. Every
/// supplied expression rides as one promise; the first promise is forced
/// once for the class probe; a specific method receives the same lattice;
/// the primitive fallback receives it unchanged. Default methods are
/// deliberately not resolved here: rport's primitive is the default
/// implementation, while the packaged plot.default/lines.default closures
/// still rely on native entry points outside the portable lattice.
fn graphics_s3_probe(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(Option<ValueId>, ValueId), RSignal> {
    let mut items: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let cell = if car == ValueId::MISSING
            || matches!(heap.object(car), Some(RObject::Promise { .. }))
        {
            car
        } else {
            r_core::eval::new_promise(heap, car, caller_env)
        };
        items.push((cell, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut promised_args = ValueId::NIL;
    for (cell, tag) in items.iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car: *cell,
            cdr: promised_args,
            tag: *tag,
        });
    }
    if let Some((first_cell, _)) = items.first()
        && *first_cell != ValueId::MISSING
    {
        let object = force_if_promise(heap, interner, *first_cell)?;
        let classes = class_vector(heap, interner, object);
        for (index, class) in classes.iter().enumerate() {
            if class == "default" {
                continue;
            }
            let sym = interner.intern_symbol(&format!("{generic}.{class}"));
            let mut method = lookup_method_function_in_chain(heap, interner, caller_env, sym)?;
            if method.is_none() {
                method = registered_graphics_method(heap, interner, generic, sym)?;
            }
            if let Some(method) = method {
                let remaining: Vec<String> = if index < classes.len() {
                    classes[index + 1..].to_vec()
                } else {
                    Vec::new()
                };
                heap.eval
                    .s3_dispatch
                    .push((generic.to_string(), object, remaining));
                let result =
                    apply_primitive_method(heap, interner, method, promised_args, caller_env, sym);
                heap.eval.s3_dispatch.pop();
                return result.map(|value| (Some(value), promised_args));
            }
        }
    }
    Ok((None, promised_args))
}

fn graphics_generic_or_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    args: ValueId,
    caller_env: ValueId,
    primitive: fn(&mut Heap, &mut SymbolInterner, ValueId, ValueId) -> EvalResult,
) -> EvalResult {
    let (dispatched, promised_args) = graphics_s3_probe(heap, interner, generic, args, caller_env)?;
    if let Some(result) = dispatched {
        return Ok(result);
    }
    // The fallback may return statistics visibly when plot = FALSE.
    primitive(heap, interner, promised_args, caller_env)
}

/// plot.default draws natively, but plot.xy validates the type after
/// panel.first. Keep the warning and error visible to R condition handlers.
fn plot_xy_type(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: Option<ValueId>,
    caller_env: ValueId,
) -> Result<String, RSignal> {
    let Some(value) = value.filter(|v| *v != ValueId::NIL) else {
        return Ok("p".into());
    };
    let text = coercion::coerce_character(heap, interner, value)?;
    let kind = match heap.object(text) {
        Some(RObject::String(v)) if v.len() == 1 => interner.string_text(v[0]).to_owned(),
        _ => String::new(),
    };
    let first = kind.chars().next().filter(|_| kind != "\0NA");
    let valid = first.is_some_and(|c| "lobcsShpn".contains(c));
    if valid && kind.len() == 1 {
        return Ok(kind);
    }

    // Reconstruct the call from the formals of plot.default. Its arguments
    // are symbols, so reporting a condition never re-evaluates user input.
    let mut symbol = |heap: &mut Heap, name: &str| {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let mut args = ValueId::NIL;
    for name in ["...", "type", "xy"] {
        let car = symbol(heap, name);
        args = heap.alloc(RObject::Pairlist {
            car,
            cdr: args,
            tag: ValueId::NIL,
        });
    }
    let car = symbol(heap, "plot.xy");
    let call = heap.alloc(RObject::Language {
        car,
        cdr: args,
        tag: ValueId::NIL,
    });
    let roots = heap.eval.eval_roots.frame();
    roots.protect(call);
    if first.is_some() && kind.chars().nth(1).is_some() {
        signal_warning_with_call(
            heap,
            interner,
            &format!("plot type '{kind}' will be truncated to first character"),
            caller_env,
            call,
        )?;
    }
    if valid {
        return Ok(kind.chars().take(1).collect());
    }
    let frame =
        r_core::eval::TraceFrame::named(interner.intern_symbol("plot.default"), ValueId::NIL);
    r_core::eval::set_error_call_with_frames(heap, interner, call, &[frame]);
    let message = match first {
        None => "invalid plot type".to_string(),
        Some(c) => format!("invalid plot type '{c}'"),
    };
    Err(EvalError::Condition(message).into())
}
/// Drain queued warnings from `plot.window(...)` or `axis(...)` sub-calls
/// inside `plot_primitive` with GNU's nested call attribution.
fn flush_plot_warnings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    site: r_graphics::PlotCallSite,
) -> Result<(), RSignal> {
    let drained = heap.math.warnings.drain();
    if drained.is_empty() {
        return Ok(());
    }
    let sym = |heap: &mut Heap, interner: &mut SymbolInterner, name: &str| {
        heap.alloc(RObject::Symbol {
            name: interner.intern_symbol(name),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let call = match site {
        r_graphics::PlotCallSite::PlotWindow => {
            let dots = sym(heap, interner, "...");
            let args = heap.alloc(RObject::Pairlist {
                car: dots,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let head = sym(heap, interner, "plot.window");
            heap.alloc(RObject::Language {
                car: head,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
        r_graphics::PlotCallSite::Axis => {
            let dots = sym(heap, interner, "...");
            let mut args = heap.alloc(RObject::Pairlist {
                car: dots,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            for name in ["labels", "at", "side"] {
                let val = sym(heap, interner, name);
                let tag = sym(heap, interner, name);
                args = heap.alloc(RObject::Pairlist {
                    car: val,
                    cdr: args,
                    tag,
                });
            }
            let head = sym(heap, interner, "axis");
            heap.alloc(RObject::Language {
                car: head,
                cdr: args,
                tag: ValueId::NIL,
            })
        }
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(call);
    for msg in drained {
        signal_warning_with_call(heap, interner, msg.trim_end_matches('\n'), caller_env, call)?;
    }
    Ok(())
}

/// plot(x, ...) as GNU arranges it — a generic: classed objects route to
/// plot.<class> through the method-lookup chain exactly as UseMethod does,
/// and only the default fallthrough reaches the drawing primitive. The
/// method's own visibility governs the result exactly as GNU's dispatch.
pub fn plot_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(
        heap,
        interner,
        "plot",
        args,
        caller_env,
        |heap, interner, args, caller_env| {
            plot_primitive(
                heap,
                interner,
                args,
                caller_env,
                plot_xy_type,
                flush_plot_warnings,
            )
        },
    )
}

/// lines(x, ...) is a graphics S3 generic in GNU even though the portable
/// default drawing path is primitive here.
pub fn lines_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(heap, interner, "lines", args, caller_env, lines_primitive)
}

/// points(x, ...) follows GNU's graphics S3 generic lattice, delegating
/// the unclassed default to graphics::points.default (plot.xy + xy.coords)
/// when available so pch/lty/col validation and error calls match GNU.
pub fn points_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (dispatched, promised_args) =
        graphics_s3_probe(heap, interner, "points", args, caller_env)?;
    if let Some(result) = dispatched {
        return Ok(result);
    }
    let sym = interner.intern_symbol("points.default");
    let mut method = lookup_method_function_in_chain(heap, interner, caller_env, sym)?;
    if method.is_none() {
        method = registered_graphics_method(heap, interner, "points", sym)?;
    }
    if let Some(method) = method {
        return apply_primitive_method(heap, interner, method, promised_args, caller_env, sym);
    }
    points_primitive(heap, interner, promised_args, caller_env)
}

/// boxplot(x, ...) is GNU's graphics S3 generic exactly as plot arranges —
/// classed input routes to boxplot.<class> through the method chain and
/// the registered namespace table, the vector lattice falling through to
/// the primitive exactly as boxplot.default arranges.
pub fn boxplot_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    graphics_generic_or_primitive(
        heap,
        interner,
        "boxplot",
        args,
        caller_env,
        boxplot_primitive,
    )
}

/// GNU findFunInEnvRange's function lookup over one environment chain:
/// a non-function binding does not mask a method farther out or in the
/// registered-methods table; the walk simply continues past it.
pub(super) fn lookup_method_function_in_chain(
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
    // cptr->promargs lattice: original caller-order promises with their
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
            // GNU objects.c: base::sort.list is a standalone utility, never
            // an S3 method for sort() on list subclasses.
            if generic == "sort"
                && class == "list"
                && matches!(
                    heap.object(method),
                    Some(RObject::Closure { env, .. })
                        if Some(*env) == heap.packages.base_namespace_id
                            || Some(*env) == heap.packages.base_env_id
                )
            {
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
            // supplied lattice arranges.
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
            // use lattice rather than a valid dispatch frame.
            return match result {
                Ok(value) => Err(RSignal::Return(value, None)),
                Err(signal) => Err(signal),
            };
        }
    }
    // GNU's exact error lattice — the class vector deparses as a single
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

/// Primitive fallback for an exhausted concatenation or extraction NextMethod
/// walk. GNU's internal generic has no `[.default` closure: once the class
/// methods are exhausted, control returns to the primitive's own extraction
/// code with the method invocation's original argument lattice. Rebuild
/// that lattice from the active method frame, replacing only the object
/// with a class-stripped pre-forced promise so the recursive primitive call
/// cannot redispatch into the same S3 lattice.
fn nextmethod_primitive_fallback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    if !matches!(generic, "c" | "[" | "[[" | "[<-" | "[[<-" | "$" | "$<-") {
        return Ok(None);
    }
    let method_context = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
        .map(|ctx| (ctx.supplied, ctx.closure, ctx.call));
    let Some((supplied, closure, method_call)) = method_context else {
        return Ok(None);
    };
    // GNU's primitive fallback receives the same patched lattice a method
    // would: applyMethod hands the primitive matchedarg unchanged, so a
    // formal the method rebound before NextMethod is what the extraction
    // sees, exactly as the oracle's class-stripped mutation arranges.
    let supplied = match heap.object(closure) {
        Some(RObject::Closure { formals, .. }) => {
            patch_args_by_actuals(heap, interner, *formals, supplied, caller_env)
        }
        _ => supplied,
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(supplied);
    if generic == "c" {
        return concat_primitive_inner(heap, interner, supplied, caller_env).map(Some);
    }
    let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = supplied;
    for _ in 0..100_000 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let Some((first_cell, _)) = cells.first().copied() else {
        return Ok(None);
    };
    let first = force_if_promise(heap, interner, first_cell)?;
    // GNU's extraction/replacement asymmetry exactly: extraction subsets
    // drop the class with the object structure, while replacement must
    // observe the intact host — do_subassign's default arrangement
    // preserves the attributes across element assignment, so the
    // replacement walk keeps the object whole and answers the default
    // lattice directly rather than re-entering the dispatching entry.
    let replacement = matches!(generic, "[<-" | "[[<-" | "$<-");
    let stripped = if replacement {
        first
    } else {
        copy_with_attrib(heap, interner, first, "class", ValueId::NIL).map_err(RSignal::from)?
    };
    // Never install the bare object as the call argument: a classed
    // language object would evaluate as a call on the recursive path. The
    // pre-forced promise is a transparent value cell exactly as GNU's
    // dispatch promise lattice arranges.
    let stripped_cell = heap.alloc(RObject::Promise {
        expr: stripped,
        env: caller_env,
        value: stripped,
    });
    let mut rebuilt = ValueId::NIL;
    for (index, (car, tag)) in cells.iter().copied().enumerate().rev() {
        rebuilt = heap.alloc(RObject::Pairlist {
            car: if index == 0 { stripped_cell } else { car },
            cdr: rebuilt,
            tag,
        });
    }
    roots.protect(rebuilt);
    let result = match generic {
        "[" => subset_primitive(heap, interner, rebuilt, caller_env, false).inspect_err(|_| {
            if heap.conditions.error_call == ValueId::NIL {
                let call =
                    r_core::eval::rewrite_call_head(heap, interner, method_call, "[.default");
                r_core::eval::set_error_call(heap, interner, call);
            }
        })?,
        "[[" => extract_primitive(heap, interner, rebuilt, caller_env)?,
        "$" => dollar_primitive(heap, interner, rebuilt, caller_env)?,
        "[<-" => {
            let raw = raw_args(heap, rebuilt);
            super::subassign::subset_assign_default(heap, interner, &raw, caller_env)?
        }
        _ => {
            let operands = eval_args_up_to(heap, interner, rebuilt, caller_env, 3)?;
            if operands.len() < 3 {
                return Err(EvalError::TypeError("replacement requires three arguments").into());
            }
            let object = force_if_promise(heap, interner, operands[0])?;
            let index_v = force_if_promise(heap, interner, operands[1])?;
            let value = force_if_promise(heap, interner, operands[2])?;
            if generic == "$<-" {
                let bare = copy_with_attrib(heap, interner, object, "class", ValueId::NIL)
                    .map_err(RSignal::from)?;
                let bare_prom = heap.alloc(RObject::Promise {
                    expr: bare,
                    env: caller_env,
                    value: bare,
                });
                let val_prom = heap.alloc(RObject::Promise {
                    expr: value,
                    env: caller_env,
                    value,
                });
                let node3 = {
                    let mut node = heap.alloc(RObject::Pairlist {
                        car: val_prom,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    node = heap.alloc(RObject::Pairlist {
                        car: index_v,
                        cdr: node,
                        tag: ValueId::NIL,
                    });
                    heap.alloc(RObject::Pairlist {
                        car: bare_prom,
                        cdr: node,
                        tag: ValueId::NIL,
                    })
                };
                let inner = dollar_assign_primitive(heap, interner, node3, caller_env)?;
                let mut restored = inner;
                for aname in ["tsp", "class", "levels"] {
                    if get_attrib(heap, interner, restored, aname).is_none()
                        && let Some(avalue) = get_attrib(heap, interner, object, aname)
                    {
                        restored = copy_with_attrib(heap, interner, restored, aname, avalue)
                            .unwrap_or(restored);
                    }
                }
                restored
            } else {
                // [[<- — the single-element default arrangement reaches
                // the same lattice through the unclassed host exactly as
                // do_subassign2 arranges.
                let bare = copy_with_attrib(heap, interner, object, "class", ValueId::NIL)
                    .map_err(RSignal::from)?;
                let node3 = {
                    let mut node = heap.alloc(RObject::Pairlist {
                        car: value,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    node = heap.alloc(RObject::Pairlist {
                        car: index_v,
                        cdr: node,
                        tag: ValueId::NIL,
                    });
                    heap.alloc(RObject::Pairlist {
                        car: bare,
                        cdr: node,
                        tag: ValueId::NIL,
                    })
                };
                let inner = subset2_assign_primitive(heap, interner, node3, caller_env)?;
                // The single-replacement lattice preserving the host's
                // attributes exactly as do_subassign2's default arranges.
                let mut restored = inner;
                for aname in ["tsp", "class", "levels"] {
                    if get_attrib(heap, interner, restored, aname).is_none()
                        && let Some(avalue) = get_attrib(heap, interner, object, aname)
                    {
                        restored = copy_with_attrib(heap, interner, restored, aname, avalue)
                            .unwrap_or(restored);
                    }
                }
                restored
            }
        }
    };
    Ok(Some(result))
}

/// Resolve a method closure first through the calling environment chain and
/// then through base's registered S3-methods table, exactly as GNU's
/// R_LookupMethod search arranges for internal generic dispatch.
fn lookup_chain_or_base_s3_method(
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

/// The positional lattice base::chooseOpsMethod is invoked with: the two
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
pub(super) fn group_method(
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
/// dispatch lattice. GNU do_Math2 rearranges round/signif's argument lattice
/// before dispatch — the zip tags and the visible call read the rearranged
/// spine, but the continuation identity must stay the lattice the primitive
/// was entered with, because group_next_method keys its re-entry on exactly
/// that object.
#[allow(clippy::too_many_arguments)]
pub(super) fn group_method_keyed(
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
            || heap.get(v).is_some_and(|slot| slot.flags.s4)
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
        // lattice selected that same closure; the incompatible-conflict path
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
    // error attribution deparssing `Math.factor(factor("a"))` exactly as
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

fn group_next_method(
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

/// GNU match.c's `pmatch` over two single names exactly: exact matching is
/// byte equality; partial matching accepts when the supplied tag is a byte
/// prefix of the formal's name (equality included, the empty tag always).
fn psmatch_formal_tag(formal: &str, tag: &str, exact: bool) -> bool {
    if exact {
        formal == tag
    } else {
        formal.starts_with(tag)
    }
}

/// GNU match.c's patchArgsByActuals exactly — the lattice NextMethod
/// forwards to the next method. The original promargs order and tags
/// survive unchanged, but every actual matched by one of the current
/// method's formals has its cell replaced by a promise reading that
/// formal's name in the CURRENT method frame. Because the invocation bound
/// unmodified formals to the very promise cells the lattice originally
/// carried, forcing the patched cell chains into the original promise and
/// shares its cache — laziness and the evaluate-at-most-once discipline
/// survive — while a formal the method rebound reads the replacement
/// value instead, which is exactly how `x <- x[-1]` before NextMethod
/// reaches the next method. Actuals absorbed by `...` never match a
/// formal and keep their original cells untouched.
///
/// The three passes transcribe GNU's matching order exactly: exact tags
/// first across every non-dots formal, partial prefix matching over the
/// remaining pre-dots formals (exact again once the first `...` is seen),
/// positional filling last with the same parallel-walk alignment. The
/// supplied-missing lattice mirrors GNU's fstype lattice: a missing actual
/// whose frame binding is still missing stays missing, while one the
/// method replaced with a local value patches like a present actual, and
/// the positional pass blanks a positional cell rather than supplying the
/// same formal twice.
fn patch_args_by_actuals(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formals: ValueId,
    supplied: ValueId,
    cloenv: ValueId,
) -> ValueId {
    const FS_UNMATCHED: u8 = 0;
    const FS_MATCHED_PRESENT: u8 = 1;
    const FS_MATCHED_MISSING: u8 = 2;
    const FS_MATCHED_LOCAL: u8 = 3;

    // Shallow-duplicate the supplied lattice: fresh spine cells, the
    // original cars and tags as the patching baseline.
    let mut cars: Vec<ValueId> = Vec::new();
    let mut tags: Vec<ValueId> = Vec::new();
    let mut cursor = supplied;
    for _ in 0..100_000 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cars.push(car);
        tags.push(tag);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if cars.is_empty() {
        return supplied;
    }

    // The formals in declaration order: symbol name and dotsness. GNU
    // indexes farg over the formals pairlist positions exactly.
    let mut formal_names: Vec<(r_core::intern::SymId, bool)> = Vec::new();
    let dots_name = interner.intern_symbol("...");
    let mut fcursor = formals;
    for _ in 0..100_000 {
        let Some((_, cdr, tag)) = pairlist_parts(heap, fcursor) else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            formal_names.push((*name, *name == dots_name));
        }
        if cdr == ValueId::NIL {
            break;
        }
        fcursor = cdr;
    }
    let nf = formal_names.len();
    let nc = cars.len();
    let mut farg = vec![FS_UNMATCHED; nf.max(1)];
    let mut argused = vec![0u8; nc];

    let tag_name = |heap: &Heap, tag: ValueId| -> Option<String> {
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        }
    };

    // patchArgument exactly: a missing actual whose frame binding is
    // still missing stays untouched; anything else — a present actual, a
    // missing actual the method replaced locally, or a formal the method
    // removed entirely — becomes a promise reading the formal's name in
    // the current method frame, unforced so the receiving invocation
    // observes the frame exactly as GNU's mkPROMISE arranges.
    macro_rules! patch_argument {
        ($cell:expr, $formal:expr, $farg_slot:expr) => {{
            let cell = $cell;
            let formal_sym = $formal;
            let mut patch = true;
            if cars[cell] == ValueId::MISSING {
                let frame_missing = matches!(
                    r_core::env::lookup_in_frame(heap, cloenv, formal_sym),
                    Some(binding) if binding.value == ValueId::MISSING
                );
                if frame_missing {
                    if let Some(slot) = $farg_slot {
                        *slot = FS_MATCHED_MISSING;
                    }
                    patch = false;
                } else if let Some(slot) = $farg_slot {
                    *slot = FS_MATCHED_LOCAL;
                }
            } else if let Some(slot) = $farg_slot {
                *slot = FS_MATCHED_PRESENT;
            }
            if patch {
                let sym_obj = heap.alloc(RObject::Symbol {
                    name: formal_sym,
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                });
                cars[cell] = heap.alloc(RObject::Promise {
                    expr: sym_obj,
                    env: cloenv,
                    value: ValueId::UNBOUND,
                });
            }
        }};
    }

    // First pass: exact matches by tag across every non-dots formal.
    for i in 0..nf {
        let (formal_sym, is_dots) = formal_names[i];
        if is_dots {
            continue;
        }
        let formal_text = interner.symbol_name(formal_sym).to_string();
        for j in 0..nc {
            if tag_name(heap, tags[j]).as_deref() == Some(formal_text.as_str()) {
                let mut slot = farg[i];
                patch_argument!(j, formal_sym, Some(&mut slot));
                farg[i] = slot;
                argused[j] = 2;
                break;
            }
        }
    }

    // Second pass: partial matches based on tags — exact again once the
    // first dots formal has been seen, exactly as GNU's seendots switch.
    let mut seendots = false;
    for i in 0..nf {
        if farg[i] != FS_UNMATCHED {
            continue;
        }
        let (formal_sym, is_dots) = formal_names[i];
        if is_dots && !seendots {
            seendots = true;
        } else {
            let formal_text = interner.symbol_name(formal_sym).to_string();
            for j in 0..nc {
                if argused[j] == 0
                    && let Some(actual) = tag_name(heap, tags[j])
                    && psmatch_formal_tag(&formal_text, &actual, seendots)
                {
                    let mut slot = farg[i];
                    patch_argument!(j, formal_sym, Some(&mut slot));
                    farg[i] = slot;
                    argused[j] = 1;
                    break;
                }
            }
        }
    }

    // Third pass: positional filling — the parallel walk advancing the
    // formal cursor past already-present formals and the actual cursor
    // past used or tagged cells exactly as GNU arranges. A formal a
    // tagged-missing actual already patched through a local binding
    // blanks the positional cell rather than supplying the value twice.
    let mut fi = 0usize;
    let mut bi = 0usize;
    while fi < nf && bi < nc {
        let (formal_sym, is_dots) = formal_names[fi];
        if is_dots {
            break;
        }
        if farg[fi] == FS_MATCHED_PRESENT {
            fi += 1;
        } else if argused[bi] != 0 || tags[bi] != ValueId::NIL {
            bi += 1;
        } else {
            if farg[fi] == FS_MATCHED_LOCAL {
                cars[bi] = ValueId::MISSING;
            } else {
                patch_argument!(bi, formal_sym, None::<&mut u8>);
            }
            argused[bi] = 1;
            bi += 1;
            fi += 1;
        }
    }

    // Rebuild the lattice in original order with original tags over the
    // patched cells.
    let mut patched = ValueId::NIL;
    for j in (0..nc).rev() {
        patched = heap.alloc(RObject::Pairlist {
            car: cars[j],
            cdr: patched,
            tag: tags[j],
        });
    }
    patched
}

/// Collect a pairlist spine as `(car, tag)` cells in order, preserving the
/// unevaluated/promise payloads exactly as GNU's argument-chain surgery does.
fn nextmethod_chain_cells(heap: &Heap, mut node: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    for _ in 0..100_000 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, node) else {
            break;
        };
        cells.push((car, tag));
        if cdr == ValueId::NIL {
            break;
        }
        node = cdr;
    }
    cells
}

fn rebuild_nextmethod_chain(heap: &mut Heap, cells: &[(ValueId, ValueId)]) -> ValueId {
    let mut out = ValueId::NIL;
    for &(car, tag) in cells.iter().rev() {
        out = heap.alloc(RObject::Pairlist { car, cdr: out, tag });
    }
    out
}

fn nextmethod_tag_text(heap: &Heap, interner: &SymbolInterner, tag: ValueId) -> Option<String> {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
        _ => None,
    }
}

/// GNU objects.c's matchmethargs/newintoold arrangement: named cells passed
/// to NextMethod replace the same-named forwarded actual, while unmatched
/// new cells append after the original lattice in their own order.
fn merge_nextmethod_arguments(
    heap: &mut Heap,
    interner: &SymbolInterner,
    matched: ValueId,
    additions: Vec<(ValueId, ValueId)>,
) -> ValueId {
    if additions.is_empty() {
        return matched;
    }
    let mut merged = nextmethod_chain_cells(heap, matched);
    let mut appended = Vec::new();
    for (new_car, new_tag) in additions {
        let new_name = nextmethod_tag_text(heap, interner, new_tag);
        let replaced = new_name.as_deref().and_then(|wanted| {
            merged.iter().position(|(_, old_tag)| {
                nextmethod_tag_text(heap, interner, *old_tag).as_deref() == Some(wanted)
            })
        });
        if let Some(index) = replaced {
            merged[index].0 = new_car;
        } else {
            appended.push((new_car, new_tag));
        }
    }
    merged.extend(appended);
    rebuild_nextmethod_chain(heap, &merged)
}

/// The public NextMethod closure has exactly GNU's generic/object/...
/// formals. When the internal primitive is reached through that closure,
/// the dispatching method is the wrapper's caller rather than the wrapper
/// frame itself. Direct internal use retains the legacy method-frame shape.
fn nextmethod_method_env(heap: &Heap, interner: &SymbolInterner, caller_env: ValueId) -> ValueId {
    let Some(ctx) = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == caller_env)
    else {
        return caller_env;
    };
    let is_wrapper = match heap.object(ctx.closure) {
        Some(RObject::Closure { formals, .. }) => {
            let names: Vec<String> = nextmethod_chain_cells(heap, *formals)
                .iter()
                .filter_map(|(_, tag)| nextmethod_tag_text(heap, interner, *tag))
                .collect();
            names == ["generic", "object", "..."]
        }
        _ => false,
    };
    if is_wrapper { ctx.callenv } else { caller_env }
}

/// NextMethod() — dispatch the next class in the active generic's walk,
/// falling back to `.default` when the class walk exhausts exactly as GNU.
pub fn nextmethod_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let method_env = nextmethod_method_env(heap, interner, caller_env);
    if let Some(value) = group_next_method(heap, interner, method_env)? {
        return Ok(value);
    }
    let (generic, object, remaining) = match heap.eval.s3_dispatch.last().cloned() {
        Some(entry) => entry,
        None => {
            // GNU objects.c's context walk exactly: the innermost function
            // frame whose call is not symbol-headed — do.call's closure
            // application or get()() — answers the anonymous-function error
            // before the S3 dispatch variables are ever consulted.
            // GNU objects.c's context lattice exactly: no enclosing closure
            // frame answers the outside-a-function error; the enclosing
            // closure's own call — do.call's verbatim construction carrying
            // the closure object rather than a symbol in head position —
            // answers the anonymous-function error before the S3 dispatch
            // variables are ever consulted.
            // The public NextMethod wrapper closure never counts exactly as
            // GNU's sysparent walk arranges — the frame that matters is the
            // wrapper's caller.
            let is_nextmethod_wrapper = |closure: ValueId| match heap.object(closure) {
                Some(RObject::Closure { formals, .. }) => {
                    let names: Vec<String> = nextmethod_chain_cells(heap, *formals)
                        .iter()
                        .filter_map(|(_, tag)| nextmethod_tag_text(heap, interner, *tag))
                        .collect();
                    names == ["generic", "object", "..."]
                }
                _ => false,
            };
            let closure_frame = heap
                .eval
                .contexts
                .iter()
                .rev()
                .filter(|ctx| matches!(heap.object(ctx.closure), Some(RObject::Closure { .. })))
                .find(|ctx| !is_nextmethod_wrapper(ctx.closure));
            match closure_frame {
                None => {
                    return Err(EvalError::Condition(
                        "'NextMethod' called from outside a function".to_string(),
                    )
                    .into());
                }
                Some(ctx) => {
                    // Anonymous exactly as TYPEOF(CAR(cptr->call)) != SYMSXP:
                    // do.call's verbatim construction embeds the closure
                    // object in head position, and direct anonymous
                    // application carries no symbol-headed call either.
                    let symbol_headed = match heap.object(ctx.call) {
                        Some(RObject::Language { car, .. }) => {
                            matches!(heap.object(*car), Some(RObject::Symbol { .. }))
                        }
                        _ => false,
                    };
                    if !symbol_headed {
                        return Err(EvalError::Condition(
                            "'NextMethod' called from an anonymous function".to_string(),
                        )
                        .into());
                    }
                }
            }
            return Err(
                EvalError::Condition("NextMethod called outside S3 dispatch".to_string()).into(),
            );
        }
    };
    let mut candidates = remaining.clone();
    candidates.push("default".to_string());
    let s3_tbl_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let generic_call_env =
        r_core::env::lookup_in_frame(heap, method_env, interner.intern_symbol(".GenericCallEnv"))
            .map(|b| b.value)
            .filter(|&v| v != ValueId::UNBOUND);
    let generic_def_table =
        r_core::env::lookup_in_frame(heap, method_env, interner.intern_symbol(".GenericDefEnv"))
            .map(|b| b.value)
            .filter(|&v| v != ValueId::UNBOUND)
            .and_then(|def_env| r_core::env::lookup_in_frame(heap, def_env, s3_tbl_sym))
            .map(|b| b.value);
    let base_s3_table = heap
        .packages
        .base_namespace_id
        .and_then(|base_ns| r_core::env::lookup_in_frame(heap, base_ns, s3_tbl_sym))
        .map(|b| b.value);
    for (index, class) in candidates.iter().enumerate() {
        let sym = interner.intern_symbol(&format!("{generic}.{class}"));
        let found = r_core::env::lookup(heap, method_env, sym)
            .map(|(_, binding)| binding.value)
            .or_else(|| {
                generic_call_env.and_then(|env| {
                    r_core::env::lookup(heap, env, sym).map(|(_, binding)| binding.value)
                })
            })
            .or_else(|| {
                generic_def_table
                    .and_then(|tbl| r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value))
            })
            .or_else(|| {
                base_s3_table
                    .and_then(|tbl| r_core::env::lookup_in_frame(heap, tbl, sym).map(|b| b.value))
            });
        if let Some(found_val) = found {
            let method = force_if_promise(heap, interner, found_val)?;
            let next_remaining: Vec<String> = if index < remaining.len() {
                remaining[index + 1..].to_vec()
            } else {
                Vec::new()
            };
            heap.eval
                .s3_dispatch
                .push((generic.clone(), object, next_remaining));
            // GNU NextMethod first reconstructs patchArgsByActuals from the
            // ACTIVE method frame, then merges the literal ... cells passed
            // to the public NextMethod wrapper. Named additions replace the
            // forwarded actual of the same name; unmatched additions append.
            let method_context = heap
                .eval
                .contexts
                .iter()
                .rev()
                .find(|ctx| ctx.frame == method_env)
                .map(|ctx| (ctx.supplied, ctx.closure, ctx.callenv, ctx.call));
            let result = match method_context {
                Some((arg_node, closure, fallback_callenv, method_call)) => {
                    let formals = match heap.object(closure) {
                        Some(RObject::Closure { formals, .. }) => Some(*formals),
                        _ => None,
                    };
                    let forwarded = match formals {
                        Some(formals) => {
                            patch_args_by_actuals(heap, interner, formals, arg_node, method_env)
                        }
                        None => arg_node,
                    };
                    // The wrapper's internal call carries generic, object,
                    // then the literal `...` cell. Read that dots pairlist in
                    // the wrapper frame; direct/internal calls instead treat
                    // any post-object cells as the addition lattice itself.
                    let mut additions = Vec::new();
                    let mut cursor = args;
                    let mut position = 0usize;
                    for _ in 0..100_000 {
                        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
                            break;
                        };
                        position += 1;
                        if position >= 3 {
                            let is_dots = matches!(
                                heap.object(car),
                                Some(RObject::Symbol { name, .. })
                                    if interner.symbol_name(*name) == "..."
                            );
                            if position == 3 && is_dots {
                                additions = r_core::eval::dots_cells(heap, interner, caller_env)
                                    .unwrap_or_default();
                                break;
                            }
                            additions.push((car, tag));
                        }
                        if cdr == ValueId::NIL {
                            break;
                        }
                        cursor = cdr;
                    }
                    let forwarded =
                        merge_nextmethod_arguments(heap, interner, forwarded, additions);
                    let generic_callenv = r_core::env::lookup_in_frame(
                        heap,
                        method_env,
                        interner.intern_symbol(".GenericCallEnv"),
                    )
                    .map(|binding| binding.value)
                    .filter(|value| *value != ValueId::UNBOUND)
                    .or(Some(fallback_callenv));
                    s3_apply_args_named_with_call(
                        heap,
                        interner,
                        method,
                        forwarded,
                        method_env,
                        Some(sym),
                        // Preserve the active method's arguments in sys.call()
                        // and conditionCall() across NextMethod().
                        Some(method_call),
                        generic_callenv,
                    )
                }
                None => s3_apply(heap, interner, method, object, method_env),
            };
            heap.eval.s3_dispatch.pop();
            return result;
        }
    }
    if let Some(result) = nextmethod_primitive_fallback(heap, interner, &generic, method_env)? {
        return Ok(result);
    }
    Err(EvalError::Condition("no method to invoke with NextMethod".to_string()).into())
}

/// Is this object a classed factor — the class chain carrying "factor"
/// exactly as GNU's inherits check.
/// Evaluate one group-method call with `.Generic` installed in a fresh
/// dispatch environment between the method activation frame and the method
/// closure's lexical environment. This is the observable part of GNU's
/// group-dispatch context without mutating the sealed base namespace: the
/// copied closure keeps the same formals/body but lexical lookup crosses the
/// dispatch environment first, exactly as the method activation requires.
pub(super) fn eval_ops_method_call(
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

/// GNU's group-dispatch arrangement exactly — the operator name mapping
/// binding .Generic in the method's environment exactly as the dispatch
/// lattice arranges.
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

/// Bind .Generic in the base environment exactly as the group dispatch
/// arranges — the method reads the operator through the lattice exactly
/// as GNU's frame arrangement arranges.
pub fn bind_ops_generic(heap: &mut Heap, interner: &mut SymbolInterner, op: PrimitiveId) {
    if let Some(base) = heap.packages.base_env_id {
        let sym = interner.intern_symbol(".Generic");
        let text = interner.intern_string(ops_generic_name(op));
        let val = heap.alloc(RObject::String(vec![text]));
        let _ = r_core::env::define(heap, base, sym, val);
    }
}

pub(super) fn methods_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's utils::methods scan exactly as the search-path lattice
    // arranges: generic.function matches `<generic>.` prefixes, class
    // matches `.\<class\>` suffixes, over every function binding visible
    // in the enclosure chain from the user environment through base.
    // The runtime additionally unions the S3 registry exactly as GNU's
    // registered-method table contributes entries the scan-path listing
    // cannot see.
    let mut generic: Option<String> = None;
    let mut class: Option<String> = None;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        // Character variables name the requested generic. A function
        // symbol instead contributes its spelling, as with substitute().
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let text = match (heap.object(value), heap.object(car)) {
            (Some(RObject::String(_)), _) => string_operand(heap, interner, value),
            (_, Some(RObject::Symbol { name, .. })) => Some(interner.symbol_name(*name).to_owned()),
            _ => None,
        };
        match tag_name.as_deref() {
            Some("generic.function") => generic = text,
            Some("class") => class = text,
            _ if positional == 1 && generic.is_none() => {
                generic = text;
            }
            _ if positional == 2 && class.is_none() => {
                class = text;
            }
            _ => {}
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let matches = |name: &str| -> bool {
        if let Some(cls) = class.as_deref() {
            // GNU's class scan matches the `.class` suffix exactly as the
            // methods-by-class grep arranges.
            name.len() > cls.len() + 1 && name.ends_with(cls) && {
                let idx = name.len() - cls.len() - 1;
                name.as_bytes()[idx] == b'.'
            }
        } else if let Some(g) = generic.as_deref() {
            name.len() > g.len() + 1 && name.starts_with(g) && { name.as_bytes()[g.len()] == b'.' }
        } else {
            false
        }
    };
    let mut found = Vec::new();
    let mut origins = Vec::new();
    // The search-path scan — every environment in the enclosure chain
    // from the user environment, function bindings matching the pattern
    // exactly as GNU's per-environment listing arranges. Bindings still
    // riding as lazy promises count through their unforced object only
    // when the closure already materialized — forcing arbitrary lazy
    // bindings would evaluate package data exactly unlike GNU's scan,
    // which sees the closure objects directly.
    let genv = heap.packages.global_env_id.unwrap_or(caller_env);
    for env in super::environment::enclosure_chain(heap, genv) {
        if let Some(RObject::Environment { frame, .. }) = heap.object(env)
            && let Some(bindings) = frame.ordered_bindings()
        {
            for (sym, binding) in bindings {
                let name = interner.symbol_name(*sym).to_string();
                if !matches(&name) {
                    continue;
                }
                let is_function = matches!(
                    heap.object(binding.value),
                    Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
                );
                if is_function && !found.contains(&name) {
                    let origin = if env == genv { ".GlobalEnv" } else { "base" };
                    origins.push((name.clone(), origin.to_string(), true, false));
                    found.push(name);
                }
            }
        }
    }
    // Base has a separate method table outside namespace_runtime.
    // Search-path bindings (e.g. pretty.default) stay visible even
    // when a second registration exists in the base table.
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let base_table = heap
        .packages
        .base_namespace_id
        .and_then(|home| r_core::env::lookup_in_frame(heap, home, table_sym))
        .map(|binding| binding.value);
    let registered_tables: Vec<ValueId> = heap
        .packages
        .namespace_runtime
        .values()
        .filter_map(|runtime| runtime.s3methods_env)
        .chain(base_table)
        .collect();
    for table in registered_tables {
        if let Some(RObject::Environment { frame, .. }) = heap.object(table)
            && let Some(bindings) = frame.ordered_bindings()
        {
            for (sym, _) in bindings {
                let name = interner.symbol_name(*sym).to_string();
                if matches(&name) {
                    let origin = generic
                        .as_deref()
                        .map(|g| format!("registered S3method for {g}"))
                        .unwrap_or_else(|| "registered S3method".to_string());
                    if let Some(existing) = origins
                        .iter_mut()
                        .find(|(candidate, _, _, _)| *candidate == name)
                    {
                        if Some(table) == base_table {
                            continue;
                        }
                        // Namespace internals can leak into rport's enclosure scan
                        // even though GNU's search-path attachment does not expose
                        // them. Registration metadata wins exactly as .S3methods'
                        // rbindSome lattice arranges for non-visible methods.
                        existing.1 = origin;
                        existing.2 = false;
                        existing.3 = false;
                    } else {
                        origins.push((name.clone(), origin, false, false));
                        found.push(name);
                    }
                }
            }
        }
    }

    // methods::.S4methodsForGeneric reads the standard generic's .MTable.
    // Signatures become `<generic>,<signature>-method` rows, visible and
    // attributed to the method definition's environment exactly as GNU.
    if let Some(generic_name) = generic.as_deref() {
        let generic_sym = interner.intern_symbol(generic_name);
        let generic_binding = r_core::env::lookup(heap, caller_env, generic_sym).or_else(|| {
            heap.packages
                .global_env_id
                .and_then(|global| r_core::env::lookup_in_frame(heap, global, generic_sym))
                .map(|binding| (heap.packages.global_env_id.unwrap(), binding))
        });
        if let Some((_, binding)) = generic_binding {
            let generic_value = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure {
                env: generic_env, ..
            }) = heap.object(generic_value)
            {
                let mtable_sym = interner.intern_symbol(".MTable");
                if let Some(mtable_binding) =
                    r_core::env::lookup_in_frame(heap, *generic_env, mtable_sym)
                {
                    let mtable_value = force_if_promise(heap, interner, mtable_binding.value)?;
                    let entries: Vec<(String, ValueId)> =
                        if let Some(RObject::Environment { frame, .. }) = heap.object(mtable_value)
                        {
                            match frame {
                                r_core::object::EnvFrame::Hash(map) => map
                                    .gnu_entries(interner)
                                    .into_iter()
                                    .map(|(sig_sym, method_binding)| {
                                        (
                                            interner.symbol_name(sig_sym).to_string(),
                                            method_binding.value,
                                        )
                                    })
                                    .collect(),
                                _ => frame
                                    .ordered_bindings()
                                    .map(|bindings| {
                                        bindings
                                            .iter()
                                            .map(|(sig_sym, method_binding)| {
                                                (
                                                    interner.symbol_name(*sig_sym).to_string(),
                                                    method_binding.value,
                                                )
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                            }
                        } else {
                            Vec::new()
                        };
                    for (signature, method_value) in entries {
                        let row = format!("{generic_name},{signature}-method");
                        if found.contains(&row) {
                            continue;
                        }
                        let method = force_if_promise(heap, interner, method_value)?;
                        if let Some(RObject::Closure {
                            env: method_env, ..
                        }) = heap.object(method)
                        {
                            let origin = super::environment::environment_name_of(
                                heap,
                                interner,
                                *method_env,
                            );
                            origins.push((row.clone(), origin, true, true));
                            found.push(row);
                        }
                    }
                }
            }
        }
    }

    // GNU's C-locale methods ordering is the locale-insensitive alphabetization
    // users observe in methods(): case does not trump letter order, so
    // as.list.data.frame precedes as.list.Date because "data" < "date".
    found.sort_by_key(|name| name.to_ascii_lowercase());

    // GNU methods() answers a classed MethodsFunction character vector,
    // not a bare character vector. print.MethodsFunction (utils' baked
    // closure) reads rownames(info), visibility, and byclass to produce
    // the multi-column noquote layout and the see-'?methods' trailer.
    let n = found.len();
    let visible = heap.alloc(RObject::Logical(
        found
            .iter()
            .map(|name| {
                if origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, _, visible, _)| *visible)
                    .unwrap_or(true)
                {
                    1
                } else {
                    0
                }
            })
            .collect(),
    ));
    let from = heap.alloc(RObject::String(
        found
            .iter()
            .map(|name| {
                let origin = origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, origin, _, _)| origin.as_str())
                    .unwrap_or("base");
                interner.intern_string(origin)
            })
            .collect(),
    ));
    let generic_text = generic.clone().unwrap_or_default();
    let generic_col = heap.alloc(RObject::String(
        (0..n)
            .map(|_| interner.intern_string(&generic_text))
            .collect(),
    ));
    let is_s4 = heap.alloc(RObject::Logical(
        found
            .iter()
            .map(|name| {
                if origins
                    .iter()
                    .find(|(candidate, _, _, _)| candidate == name)
                    .map(|(_, _, _, is_s4)| *is_s4)
                    .unwrap_or(false)
                {
                    1
                } else {
                    0
                }
            })
            .collect(),
    ));
    let info = crate::primitives::dataframe::build_data_frame(
        heap,
        interner,
        vec![visible, from, generic_col, is_s4],
        vec![
            "visible".into(),
            "from".into(),
            "generic".into(),
            "isS4".into(),
        ],
    )?;
    let rownames = heap.alloc(RObject::String(
        found
            .iter()
            .map(|name| interner.intern_string(name))
            .collect(),
    ));
    let info =
        copy_with_attrib(heap, interner, info, "row.names", rownames).map_err(RSignal::from)?;

    let out: Vec<r_core::intern::InternedStr> =
        found.iter().map(|m| interner.intern_string(m)).collect();
    let result = heap.alloc(RObject::String(out));
    let result = copy_with_attrib(heap, interner, result, "info", info).map_err(RSignal::from)?;
    let byclass = heap.alloc(RObject::Logical(vec![0]));
    let result =
        copy_with_attrib(heap, interner, result, "byclass", byclass).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("MethodsFunction"),
    ]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}
