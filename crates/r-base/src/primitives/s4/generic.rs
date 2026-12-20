//! S4 generic lookup, `standardGeneric` method selection, and `.nextMethod` calls.

use super::super::*;

/// methods::R_getGeneric searches past ordinary functions and generics
/// from other packages, also consulting base for disconnected environments.
pub(in crate::primitives) fn get_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &[ValueId],
) -> EvalResult {
    let name = match heap.object(args[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(values)) if values.len() == 1 => {
            let text = interner.string_text(values[0]).to_owned();
            interner.intern_symbol(&text)
        }
        _ => return Err(EvalError::TypeError("invalid generic function name").into()),
    };
    let package = match heap.object(args[3]) {
        Some(RObject::String(values)) if values.len() == 1 => {
            interner.string_text(values[0]).to_owned()
        }
        _ => return Err(EvalError::TypeError("invalid package name").into()),
    };
    let mut env = args[2];
    let mut base = heap.packages.base_env_id;
    loop {
        if Some(env) == base {
            base = None;
        }
        if let Some(binding) = r_core::env::lookup_in_frame(heap, env, name) {
            let value = read_binding(heap, interner, binding, env)?;
            if matches!(heap.object(value), Some(RObject::Closure { .. }))
                && get_attrib(heap, interner, value, "generic").is_some()
                && (package.is_empty()
                    || get_attrib(heap, interner, value, "package")
                        .and_then(|slot| string_operand(heap, interner, slot))
                        .as_deref()
                        == Some(&package))
            {
                return Ok(value);
            }
        }
        match heap.object(env) {
            Some(RObject::Environment { enclos, .. })
                if *enclos != ValueId::EMPTY_ENV && *enclos != ValueId::NIL =>
            {
                env = *enclos
            }
            _ => {
                if let Some(last) = base.take() {
                    env = last;
                } else {
                    break;
                }
            }
        }
    }
    if logical_scalar(heap, args[1]) {
        let name = interner.symbol_name(name);
        let location = if Some(args[2]) == heap.packages.global_env_id {
            ""
        } else {
            " in the supplied environment"
        };
        return Err(EvalError::Condition(format!(
            "no generic function definition found for '{name}'{location}"
        ))
        .into());
    }
    Ok(ValueId::NIL)
}

fn inheritance_distance(heap: &Heap, class: &str, target: &str) -> Option<usize> {
    let mut current = class;
    for distance in 0..=heap.eval.s4_classes.len() {
        if current == target {
            return Some(distance);
        }
        if current == "integer" && target == "numeric" {
            return Some(distance + 1);
        }
        let Some(entry) = heap.eval.s4_classes.get(current) else {
            break;
        };
        let Some(parent) = entry.parent.as_deref() else {
            break;
        };
        current = parent;
    }
    (target == "ANY").then_some(usize::MAX)
}

fn applicable_methods(
    heap: &Heap,
    interner: &SymbolInterner,
    table: ValueId,
    classes: &[String],
) -> Vec<ValueId> {
    let mut candidates = Vec::new();
    for symbol in r_core::env::frame_symbols(heap, table) {
        let name = interner.symbol_name(symbol);
        let signature: Vec<_> = name.split('#').collect();
        if signature.len() != classes.len() {
            continue;
        }
        let distances: Option<Vec<_>> = classes
            .iter()
            .zip(signature)
            .map(|(class, target)| inheritance_distance(heap, class, target))
            .collect();
        if let Some(distances) = distances
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, symbol)
        {
            candidates.push((distances, name, binding.value));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    candidates.into_iter().map(|(_, _, value)| value).collect()
}

/// Select from the method tables owned by the invoking generic. Its
/// arguments are already promises and must be forwarded without re-evaluation.
pub(in crate::primitives) fn standard_generic(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Signature forcing temporarily detaches handlers. Keep selection and
    // primitive-method fallbacks opaque, as for UseMethod.
    let selection = heap.enter_opaque_primitive();
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let name = string_operand(heap, interner, operands[0]).unwrap_or_default();
    let activation = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|c| {
            c.frame == caller_env
                && get_attrib(heap, interner, c.closure, "generic")
                    .and_then(|v| string_operand(heap, interner, v))
                    .as_deref()
                    == Some(&name)
        })
        .map(|c| (c.closure, c.call, c.supplied, c.callenv));
    let Some((generic, call, supplied, callenv)) = activation else {
        return Err(EvalError::Condition(format!("call to standardGeneric(\"{name}\") apparently not from the body of that generic function")).into());
    };
    let Some(RObject::Closure { env, .. }) = heap.object(generic) else {
        unreachable!()
    };
    let env = *env;
    let field = |heap: &Heap, interner: &mut SymbolInterner, name| {
        r_core::env::lookup_in_frame(heap, env, interner.intern_symbol(name)).map(|b| b.value)
    };
    let mut sig = get_attrib(heap, interner, generic, "signature")
        .map(|v| string_vec(heap, interner, v))
        .unwrap_or_default();
    if let Some(len) = field(heap, interner, ".SigLength") {
        sig.truncate(first_real(heap, len)? as usize);
    }
    let mut classes = Vec::with_capacity(sig.len());
    let mut class_objs = Vec::with_capacity(sig.len());
    let roots = heap.eval.eval_roots.frame();
    let wrap_arg_err = |arg: &str, sig_err: RSignal| -> RSignal {
        match sig_err {
            RSignal::Error(err) => {
                let msg = match *err {
                    EvalError::Condition(m) => m,
                    EvalError::ByteCondition(b) => String::from_utf8_lossy(&b).into_owned(),
                    EvalError::TypeError(m) | EvalError::UnsupportedForm(m) => m.to_string(),
                    EvalError::UnboundVariable(v) => format!("object '{v}' not found"),
                    EvalError::UnboundFunction(f) => format!("could not find function \"{f}\""),
                    EvalError::MissingArgument(a) | EvalError::GetMissingArgument(a) => {
                        format!("argument \"{a}\" is missing, with no default")
                    }
                    EvalError::NotCallable => r_core::diagnostic::NOT_CALLABLE.to_string(),
                    EvalError::RecursiveForcing => {
                        r_core::diagnostic::RECURSIVE_FORCING.to_string()
                    }
                    EvalError::NodeStackOverflow => "node stack overflow".to_string(),
                    EvalError::ExpressionStackOverflow => {
                        "evaluation nested too deeply: infinite recursion / options(expressions=)?"
                            .to_string()
                    }
                };
                RSignal::error(EvalError::Condition(format!(
                    "error in evaluating the argument '{arg}' in selecting a method for function '{name}': {msg}"
                )))
            }
            other => other,
        }
    };
    for arg in &sig {
        let (class_val, class_str) = if arg == "..." {
            let ns = heap.packages.package_registry["methods"];
            let dots_fn =
                r_core::env::lookup_in_frame(heap, ns, interner.intern_symbol(".dotsClass"))
                    .ok_or(EvalError::TypeError("missing methods .dotsClass"))?
                    .value;
            let dots_id = interner.intern_symbol("...");
            let dots_sym = evaluation::name_sym_obj(heap, interner, dots_id);
            let cdr = heap.alloc(RObject::Pairlist {
                car: dots_sym,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let dots_call = heap.alloc(RObject::Language {
                car: dots_fn,
                cdr,
                tag: ValueId::NIL,
            });
            let saved_handlers = std::mem::take(&mut heap.conditions.calling_handlers);
            heap.conditions.calling_handlers = saved_handlers
                .iter()
                .copied()
                .filter(|h| {
                    !matches!(
                        interner.string_text(h.class_name),
                        "error" | "simpleError" | "condition"
                    )
                })
                .collect();
            let eval_res = eval(heap, interner, dots_call, caller_env);
            heap.conditions.calling_handlers = saved_handlers;
            let cval = eval_res.map_err(|err| {
                heap.conditions.error_signaled = false;
                wrap_arg_err("...", err)
            })?;
            let cstr = string_operand(heap, interner, cval).unwrap_or_else(|| "missing".into());
            (cval, cstr)
        } else {
            let sym = interner.intern_symbol(arg);
            let binding = r_core::env::lookup_in_frame(heap, caller_env, sym);
            match binding {
                Some(b) if b.value != ValueId::MISSING && !b.omitted => {
                    let saved_handlers = std::mem::take(&mut heap.conditions.calling_handlers);
                    heap.conditions.calling_handlers = saved_handlers
                        .iter()
                        .copied()
                        .filter(|h| {
                            !matches!(
                                interner.string_text(h.class_name),
                                "error" | "simpleError" | "condition"
                            )
                        })
                        .collect();
                    let eval_res = read_binding(heap, interner, b, caller_env);
                    heap.conditions.calling_handlers = saved_handlers;
                    let object = eval_res.map_err(|err| {
                        heap.conditions.error_signaled = false;
                        wrap_arg_err(arg, err)
                    })?;
                    let class = attributes::data_class(heap, interner, object);
                    let cstr =
                        string_operand(heap, interner, class).unwrap_or_else(|| "NULL".into());
                    (class, cstr)
                }
                _ => {
                    let cval = heap.alloc(RObject::String(vec![interner.intern_string("missing")]));
                    (cval, "missing".into())
                }
            }
        };
        roots.protect(class_val);
        class_objs.push(class_val);
        classes.push(class_str);
    }
    let key = interner.intern_symbol(&classes.join("#"));
    let mut selected = None;
    let all_mtable = field(heap, interner, ".AllMTable");
    for table in [all_mtable, field(heap, interner, ".MTable")] {
        if let Some(table) = table
            && let Some(binding) = r_core::env::lookup_in_frame(heap, table, key)
        {
            selected = Some(read_binding(heap, interner, binding, table)?);
            break;
        }
    }
    // GNU's do_inherited_table: when .AllMTable misses, invoke
    // methods:::.InheritForDispatch(class_objs, fdef, mtable) so baked
    // classes, multiple inheritance, class unions, old classes, and
    // MethodWithNext dispatch with full GNU semantics and populate .AllMTable.
    if selected.is_none()
        && let Some(mtable) = all_mtable
        && let Some(&ns) = heap.packages.package_registry.get("methods")
        && let Some(inherit_binding) =
            r_core::env::lookup_in_frame(heap, ns, interner.intern_symbol(".InheritForDispatch"))
    {
        let class_list = heap.alloc(RObject::List(class_objs));
        roots.protect(class_list);
        let mk_prom = |heap: &mut Heap, val: ValueId| {
            heap.alloc(RObject::Promise {
                expr: val,
                env: caller_env,
                value: val,
            })
        };
        let p3 = mk_prom(heap, mtable);
        let p2 = mk_prom(heap, generic);
        let p1 = mk_prom(heap, class_list);
        let cdr = heap.alloc(RObject::Pairlist {
            car: p3,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let cdr = heap.alloc(RObject::Pairlist {
            car: p2,
            cdr,
            tag: ValueId::NIL,
        });
        let cdr = heap.alloc(RObject::Pairlist {
            car: p1,
            cdr,
            tag: ValueId::NIL,
        });
        let inherit_call = heap.alloc(RObject::Language {
            car: inherit_binding.value,
            cdr,
            tag: ValueId::NIL,
        });
        roots.protect(inherit_call);
        let inherited = eval(heap, interner, inherit_call, caller_env)?;
        if inherited != ValueId::NIL {
            selected = Some(inherited);
        }
    }
    let candidates = field(heap, interner, ".MTable")
        .map(|table| applicable_methods(heap, interner, table, &classes))
        .unwrap_or_default();
    let method = selected
        .or_else(|| candidates.first().copied())
        .or_else(|| get_attrib(heap, interner, generic, "default"))
        .unwrap_or(ValueId::NIL);
    match heap.object(method).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
            // Forward non-promise formal bindings updated in the generic's
            // frame (e.g. by trace() entry tracers modifying arguments before
            // standardGeneric() runs), matching GNU's R_execMethod frame copy.
            let dots_sym = interner.intern_symbol("...");
            let mut fcursor = formals;
            while let Some((fcar, fcdr, ftag)) = pairlist_parts(heap, fcursor) {
                if let Some(RObject::Symbol { name: fsym, .. }) = heap.object(ftag) {
                    let fsym = *fsym;
                    if fsym != dots_sym
                        && let Some(b) = r_core::env::lookup_in_frame(heap, caller_env, fsym)
                        && b.value != ValueId::MISSING
                    {
                        let missing_in_generic = b.omitted;
                        let non_promise =
                            !matches!(heap.object(b.value), Some(RObject::Promise { .. }));
                        let method_has_no_default = fcar == ValueId::MISSING
                            || matches!(
                                heap.object(fcar),
                                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
                            );
                        if (!missing_in_generic && non_promise)
                            || (missing_in_generic && method_has_no_default)
                        {
                            bindings.push((fsym, b.value));
                        }
                    }
                }
                if fcdr == ValueId::NIL {
                    break;
                }
                fcursor = fcdr;
            }
            if let Some(value) = get_attrib(heap, interner, generic, "generic")
                .or_else(|| get_attrib(heap, interner, method, "generic"))
            {
                bindings.push((interner.intern_symbol(".Generic"), value));
            }
            for (slot, name) in [
                ("target", ".target"),
                ("defined", ".defined"),
                ("nextMethod", ".nextMethod"),
            ] {
                if let Some(value) = get_attrib(heap, interner, method, slot) {
                    bindings.push((interner.intern_symbol(name), value));
                }
            }
            if get_attrib(heap, interner, method, "nextMethod").is_none()
                && let Some(next) = candidates.iter().skip_while(|&&m| m != method).nth(1)
            {
                bindings.push((interner.intern_symbol(".nextMethod"), *next));
            }
            // Closure application binds the continuation and roots the
            // activation before any method code can run.
            drop(selection);
            r_core::eval::apply_closure_with_bindings(
                heap,
                interner,
                formals,
                body,
                env,
                supplied,
                caller_env,
                call,
                method,
                Some(callenv),
                &bindings,
            )
        }
        Some(RObject::Primitive(id)) => {
            let same_generic = heap
                .eval
                .primitive_methods
                .get(&id)
                .is_some_and(|entry| entry.generic == Some(generic));
            let previous = if same_generic {
                heap.eval
                    .primitive_methods
                    .get_mut(&id)
                    .map(|entry| std::mem::replace(&mut entry.suppressed, true))
            } else {
                None
            };
            let result = call_primitive(heap, interner, id, supplied, caller_env);
            if let Some(prev) = previous
                && let Some(entry) = heap.eval.primitive_methods.get_mut(&id)
            {
                entry.suppressed = prev;
            }
            result
        }
        _ => Err(EvalError::Condition(format!(
            "unable to find an inherited method for function '{name}' for signature '{}'",
            classes.join(", ")
        ))
        .into()),
    }
}

/// Reconstruct the matched call in the method's own frame, forwarding named
/// arguments as promises of their formal symbols, including explicit missingness.
pub(in crate::primitives) fn next_method_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    matched: ValueId,
    frame: ValueId,
) -> EvalResult {
    let sym = interner.intern_symbol(".nextMethod");
    let method = r_core::env::lookup_in_frame(heap, frame, sym)
        .ok_or(EvalError::TypeError(
            "'.nextMethod' was not assigned in the frame of the method call",
        ))?
        .value;
    let Some(RObject::Language { cdr, .. }) = heap.object(matched) else {
        return Err(EvalError::TypeError("expected a matched method call").into());
    };
    let mut tail = *cdr;
    let mut cells = Vec::new();
    while let Some((expr, rest, tag)) = pairlist_parts(heap, tail) {
        cells.push((
            if tag != ValueId::NIL && expr != ValueId::MISSING {
                tag
            } else {
                expr
            },
            tag,
        ));
        tail = rest;
    }
    for (car, tag) in cells.into_iter().rev() {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag,
        });
    }
    let primitive = match heap.object(method) {
        Some(RObject::Primitive(id)) => Some(*id),
        _ if class_vector(heap, interner, method)
            .iter()
            .any(|c| c == "internalDispatchMethod") =>
        {
            r_core::env::lookup_in_frame(heap, frame, interner.intern_symbol(".Generic"))
                .and_then(|b| string_operand(heap, interner, b.value))
                .and_then(|s| primitive_id_for_name(&s))
        }
        _ => None,
    };
    let head = if let Some(id) = primitive {
        heap.alloc(RObject::Primitive(id))
    } else {
        evaluation::name_sym_obj(heap, interner, sym)
    };
    let call = heap.alloc(RObject::Language {
        car: head,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let mut previous = false;
    if let Some(entry) = primitive.and_then(|id| heap.eval.primitive_methods.get_mut(&id)) {
        previous = std::mem::replace(&mut entry.suppressed, true);
    }
    let result = eval(heap, interner, call, frame);
    if let Some(entry) = primitive.and_then(|id| heap.eval.primitive_methods.get_mut(&id)) {
        entry.suppressed = previous;
    }
    result
}
