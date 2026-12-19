use super::print_default::printer_integer;
use super::*;

/// GNU's internal S3 genericity exactly — classed objects offer their
/// coercion to the method dispatch before the primitive arrangement
/// applies, the class vector walking in order with the default method
/// closing exactly as UseMethod arranges.
pub fn coerce_s3_method(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    generic: &str,
    x: ValueId,
    caller_env: ValueId,
) -> Option<ValueId> {
    /// GNU's method lookup is function lookup, not variable lookup: a
    /// non-callable binding of the method name is skipped exactly as
    /// findFunInEnvRange skips it, while lazy registrations force before
    /// their type is inspected.
    fn callable_method(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        value: ValueId,
    ) -> Option<ValueId> {
        let forced = force_if_promise(heap, interner, value).ok()?;
        matches!(
            heap.object(forced),
            Some(RObject::Closure { .. } | RObject::Primitive(_))
        )
        .then_some(forced)
    }

    fn lookup_callable_chain(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        start: ValueId,
        sym: r_core::intern::SymId,
    ) -> Option<ValueId> {
        let mut cursor = start;
        for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
            if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
                return None;
            }
            if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym)
                && !binding.active
                && let Some(method) = callable_method(heap, interner, binding.value)
            {
                return Some(method);
            }
            cursor = r_core::env::enclosure_of(heap, cursor)?;
        }
        None
    }

    /// Registered methods live in frame-local `.__S3MethodsTable__.`
    /// environments. HashMap iteration order is not semantic, so consult the
    /// base generic home first, then GNU's default package load order, then
    /// every remaining registered namespace in deterministic name order.
    fn registered_namespaces(heap: &Heap) -> Vec<ValueId> {
        let mut names = Vec::new();
        names.push("base".to_string());
        for name in [
            "stats",
            "graphics",
            "grDevices",
            "utils",
            "datasets",
            "methods",
        ] {
            if !names.iter().any(|seen| seen == name) {
                names.push(name.to_string());
            }
        }
        for asset in crate::packages::PACKAGE_ASSETS {
            if !names.iter().any(|seen| seen == asset.name) {
                names.push(asset.name.to_string());
            }
        }
        let mut remainder: Vec<String> = heap
            .packages
            .package_registry
            .keys()
            .filter(|name| !names.iter().any(|seen| seen == *name))
            .cloned()
            .collect();
        remainder.sort();
        names.extend(remainder);
        names
            .iter()
            .filter_map(|name| heap.packages.package_registry.get(name).copied())
            .collect()
    }

    let class_attr = get_attrib(heap, interner, x, "class")?;
    let classes = string_vec(heap, interner, class_attr);
    let mut candidates: Vec<String> = classes.iter().map(|c| format!("{generic}.{c}")).collect();
    candidates.push(format!("{generic}.default"));
    for name in candidates {
        let sym = interner.intern_symbol(&name);
        // GNU's R_LookupMethod is not plain lexical lookup: the generic may
        // run inside a base namespace closure (notably through sprintf's
        // .Internal wrapper) while the method itself belongs to the user's
        // workspace. The lookup therefore consults the immediate caller
        // chain, then the global-environment search chain, and finally the
        // registered namespace S3 tables — the workspace-first ordering is
        // also what makes user methods mask package registrations.
        let mut found = lookup_callable_chain(heap, interner, caller_env, sym);
        if found.is_none()
            && let Some(global) = heap.packages.global_env_id
            && global != caller_env
        {
            found = lookup_callable_chain(heap, interner, global, sym);
        }
        if found.is_none() {
            let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
            for namespace in registered_namespaces(heap) {
                let Some(table_binding) = r_core::env::lookup_in_frame(heap, namespace, table_sym)
                else {
                    continue;
                };
                let Some(table) = force_if_promise(heap, interner, table_binding.value).ok() else {
                    continue;
                };
                if let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym) {
                    found = callable_method(heap, interner, binding.value);
                    if found.is_some() {
                        break;
                    }
                }
            }
        }
        if let Some(method) = found {
            let _ = method;
            let arg_node = heap.alloc(RObject::Pairlist {
                car: x,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            // GNU's applyMethod arrangement exactly: the visible call
            // head stays the method-name symbol — error attribution
            // deparssing `print.zz(x)` exactly as the oracle arranges.
            let head = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: head,
                cdr: arg_node,
                tag: ValueId::NIL,
            });
            if let Ok(result) = eval(heap, interner, call, caller_env) {
                return force_if_promise(heap, interner, result).ok();
            }
        }
    }
    None
}

/// Invoke base's print generic on an already-computed value through GNU's
/// PrintObjectS3 mask arrangement. The function object is resolved from the
/// base namespace rather than spelled as a user-visible symbol, so rebinding
/// `print` in the workspace does not hijack auto-printing or capture.output,
/// while S3 method lookup still begins in the mask and reaches user methods.
pub fn print_value_through_base_print(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let print_sym = interner.intern_symbol("print");
    let base = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .ok_or(EvalError::UnboundFunction("print".to_string()))?;
    let print_fun = r_core::env::lookup(heap, base, print_sym)
        .map(|(_, binding)| binding.value)
        .filter(|fun| matches!(heap.object(*fun), Some(RObject::Closure { .. })))
        .ok_or(EvalError::UnboundFunction("print".to_string()))?;
    roots.protect(print_fun);

    let xsym = interner.intern_symbol("x");
    let mask = roots.protect(r_core::env::new_environment(heap, caller_env));
    r_core::env::define(heap, mask, xsym, value)
        .map_err(|_| EvalError::UnboundVariable("x".to_string()))?;
    let xobj = roots.protect(heap.alloc(RObject::Symbol {
        name: xsym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let node = roots.protect(heap.alloc(RObject::Pairlist {
        car: xobj,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let call = roots.protect(heap.alloc(RObject::Language {
        car: print_fun,
        cdr: node,
        tag: ValueId::NIL,
    }));
    eval(heap, interner, call, mask)?;
    let nil = ValueId::NIL;
    let _ = r_core::env::define(heap, mask, xsym, nil);
    Ok(())
}

pub(crate) fn print_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let arguments = raw_args_tagged(heap, args);
    let mut named = arguments.iter().enumerate().filter(|(_, (_, tag))| {
        matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "x")
    });
    let receiver = named
        .next()
        .map(|(index, _)| index)
        .or_else(|| arguments.iter().position(|(_, tag)| *tag == ValueId::NIL))
        .ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))?;
    if named.next().is_some() {
        return Err(EvalError::TypeError(
            "formal argument \"x\" matched by multiple actual arguments",
        )
        .into());
    }
    let expr = arguments[receiver].0;
    let roots = heap.eval.eval_roots.frame();
    let value = eval(heap, interner, expr, caller_env)?;
    let source = roots.protect(force_if_promise(heap, interner, value)?);
    if let Some(class_attr) = get_attrib(heap, interner, source, "class") {
        let classes = string_vec(heap, interner, class_attr);
        for (class_index, cls) in classes.iter().enumerate() {
            // summaryDefault has a specialist printer in GNU's base
            // namespace. Until that closure migrates, the classed
            // fallthrough must not accidentally select print.table:
            // summaryDefault merely carries table as a secondary
            // class for layout heritage, and the default path
            // below implements the specialist's exact two-row shape.
            if cls == "table"
                && classes[..class_index]
                    .iter()
                    .any(|prior| prior == "summaryDefault")
            {
                break;
            }
            let method_name = format!("print.{cls}");
            let sym = interner.intern_symbol(&method_name);
            let mut method_found = r_core::env::lookup(heap, caller_env, sym)
                .and_then(|(_, binding)| force_if_promise(heap, interner, binding.value).ok())
                .filter(|m| matches!(heap.object(*m), Some(RObject::Closure { .. })));
            if method_found.is_none() {
                let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
                let mut namespaces: Vec<ValueId> = Vec::new();
                for name in [
                    "base",
                    "stats",
                    "graphics",
                    "grDevices",
                    "utils",
                    "datasets",
                    "methods",
                ] {
                    if let Some(&ns) = heap.packages.package_registry.get(name) {
                        namespaces.push(ns);
                    }
                }
                let mut extra: Vec<(&String, ValueId)> = heap
                    .packages
                    .package_registry
                    .iter()
                    .filter(|(k, _)| {
                        !matches!(
                            k.as_str(),
                            "base"
                                | "stats"
                                | "graphics"
                                | "grDevices"
                                | "utils"
                                | "datasets"
                                | "methods"
                        )
                    })
                    .map(|(k, &v)| (k, v))
                    .collect();
                extra.sort_by_key(|(k, _)| k.as_str());
                namespaces.extend(extra.into_iter().map(|(_, ns)| ns));
                for ns in namespaces {
                    if let Some(tb) = r_core::env::lookup_in_frame(heap, ns, table_sym)
                        && let Ok(table) = force_if_promise(heap, interner, tb.value)
                        && let Some(binding) = r_core::env::lookup_in_frame(heap, table, sym)
                        && let Ok(m) = force_if_promise(heap, interner, binding.value)
                        && matches!(heap.object(m), Some(RObject::Closure { .. }))
                    {
                        method_found = Some(m);
                        break;
                    }
                }
            }
            if let Some(method) = method_found {
                // Forward the original expressions. Only x has been forced to select the method.
                let promise = heap.alloc(RObject::Promise {
                    expr,
                    env: caller_env,
                    value: source,
                });
                let mut node = ValueId::NIL;
                for (index, &(car, tag)) in arguments.iter().enumerate().rev() {
                    node = heap.alloc(RObject::Pairlist {
                        car: if index == receiver { promise } else { car },
                        cdr: node,
                        tag,
                    });
                }
                let remaining: Vec<String> = classes[class_index + 1..].to_vec();
                heap.eval
                    .s3_dispatch
                    .push(("print".to_string(), source, remaining));
                let result = dispatch::s3_apply_args_named(
                    heap,
                    interner,
                    method,
                    node,
                    caller_env,
                    Some(sym),
                );
                heap.eval.s3_dispatch.pop();
                let result = result?;
                return force_if_promise(heap, interner, result);
            }
        }
    }

    let mut digits_override: Option<i32> = None;
    let mut quote = true;
    let mut right = false;
    let mut print_gap = 1usize;
    let mut na_print: Option<String> = None;
    let mut max_print: Option<usize> = None;
    let mut width_override: Option<usize> = None;
    let mut positional = 1usize;
    for (index, &(car, tag)) in arguments.iter().enumerate() {
        if index == receiver {
            continue;
        }
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let logicalish = |v: ValueId| -> Option<bool> {
            match heap.object(v) {
                Some(RObject::Logical(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Integer(vals)) => vals
                    .first()
                    .map(|x| *x != 0 && *x != r_core::object::NA_INTEGER),
                Some(RObject::Real(vals)) => vals.first().map(|x| *x != 0.0 && !x.is_nan()),
                _ => None,
            }
        };
        let numberish = |v: ValueId| -> Option<f64> {
            match heap.object(v) {
                Some(RObject::Real(vals)) => vals.first().copied(),
                Some(RObject::Integer(vals)) => vals.first().map(|x| *x as f64),
                Some(RObject::Logical(vals)) => vals.first().map(|x| {
                    if *x == r_core::object::NA_INTEGER {
                        f64::NAN
                    } else {
                        *x as f64
                    }
                }),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("digits") => digits_override = numberish(value).map(|v| (v as i32).clamp(1, 22)),
            Some("quote") => quote = logicalish(value).unwrap_or(true),
            Some("right") => right = logicalish(value).unwrap_or(false),
            Some("print.gap") => print_gap = numberish(value).unwrap_or(1.0).max(0.0) as usize,
            Some("na.print") => na_print = string_operand(heap, interner, value),
            Some("max") => max_print = numberish(value).filter(|v| *v >= 0.0).map(|v| v as usize),
            Some("width") => {
                width_override = numberish(value).filter(|v| *v >= 1.0).map(|v| v as usize)
            }
            Some(_) => {}
            None => {
                if positional == 1 {
                    digits_override = numberish(value).map(|v| (v as i32).clamp(1, 22));
                } else if positional == 2 {
                    quote = logicalish(value).unwrap_or(true);
                } else if positional == 3 {
                    na_print = string_operand(heap, interner, value);
                } else if positional == 4 {
                    print_gap = numberish(value).unwrap_or(1.0).max(0.0) as usize;
                } else if positional == 5 {
                    right = logicalish(value).unwrap_or(false);
                } else if positional == 6 {
                    max_print = numberish(value).filter(|v| *v >= 0.0).map(|v| v as usize);
                } else if positional == 7 {
                    width_override = numberish(value).filter(|v| *v >= 1.0).map(|v| v as usize);
                }
                positional += 1;
            }
        }
    }
    recursive::render(
        heap,
        interner,
        source,
        caller_env,
        &recursive::PrintSettings {
            digits: digits_override,
            quote,
            right,
            gap: print_gap,
            na: na_print,
            max: max_print,
            width: width_override,
            class_blind: false,
            use_source: true,
            root_source_text: None,
            forward_args: ValueId::NIL,
        },
    )?;
    // GNU: print returns its argument invisibly.
    Ok(source)
}

pub(in crate::primitives) fn prmatrix(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let vals = eval_args(heap, names, args, env, 6)?;
    let source = vals[0];
    let quote = printer_integer(heap, names, vals[3], env)? != 0;
    let right = printer_integer(heap, names, vals[4], env)? != 0;
    let na = if vals[5] == ValueId::NIL {
        None
    } else {
        let strings = string_vec(heap, names, vals[5]);
        Some(
            strings
                .into_iter()
                .next()
                .ok_or(EvalError::TypeError("invalid 'na.print' specification"))?,
        )
    };
    let mut labels = [ValueId::NIL; 2];
    let dims = get_attrib(heap, names, source, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .ok_or(EvalError::TypeError("a matrix is required"))?;
    for (i, lab) in labels.iter_mut().enumerate() {
        let n = vector_length(heap, vals[i + 1]).unwrap_or(0);
        if n == 0 {
            continue;
        }
        if !matches!(heap.object(vals[i + 1]), Some(RObject::String(_))) {
            return Err(EvalError::TypeError(if i == 0 {
                "invalid row labels"
            } else {
                "invalid column labels"
            })
            .into());
        }
        if n < dims[i] as usize {
            return Err(EvalError::TypeError(if i == 0 {
                "too few row labels"
            } else {
                "too few column labels"
            })
            .into());
        }
        *lab = vals[i + 1];
    }
    let dn = heap.alloc(RObject::List(labels.to_vec()));
    let display = copy_with_attrib(heap, names, source, "dimnames", dn)?;
    print_default_render(
        heap, names, display, None, quote, right, 1, na, None, None, true, true,
    );
    heap.eval.visible = false;
    Ok(source)
}
