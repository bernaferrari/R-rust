//! S4 dispatch for primitive and group-generic functions.

use super::super::*;

/// Primitive generics run with the original call and the already-forced first operand.
pub(in crate::primitives) fn dispatch_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    object: ValueId,
    args: ValueId,
    caller: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    if heap.eval.methods_dispatch_disabled || heap.eval.primitive_methods_disabled {
        return Ok(None);
    }
    if !heap.eval.primitive_methods.contains_key(&id)
        && heap.get(object).is_some_and(|slot| slot.flags.s4())
        && let Some(&methods_ns) = heap.packages.package_registry.get("methods")
        && let Some(&prim_name) = primitive_names()
            .iter()
            .find(|n| primitive_id_for_name(n) == Some(id))
    {
        let meta_sym = interner.intern_symbol(&format!(".__T__{prim_name}:base"));
        if r_core::env::lookup_in_frame(heap, methods_ns, meta_sym).is_some()
            && let Some(gg_binding) =
                r_core::env::lookup_in_frame(heap, methods_ns, interner.intern_symbol("getGeneric"))
        {
            let gg_fun = force_if_promise(heap, interner, gg_binding.value)?;
            let name_val = heap.alloc(RObject::String(vec![interner.intern_string(prim_name)]));
            let name_prom = heap.alloc(RObject::Promise {
                expr: name_val,
                env: caller,
                value: name_val,
            });
            let cdr = heap.alloc(RObject::Pairlist {
                car: name_prom,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: gg_fun,
                cdr,
                tag: ValueId::NIL,
            });
            let roots = heap.eval.eval_roots.frame();
            roots.protect(call);
            if let Ok(gen_val) = eval(heap, interner, call, caller)
                && matches!(heap.object(gen_val), Some(RObject::Closure { .. }))
            {
                let table = match heap.object(gen_val) {
                    Some(RObject::Closure { env, .. }) => Some(*env),
                    _ => None,
                };
                let entry = heap.eval.primitive_methods.entry(id).or_default();
                entry.generic.get_or_insert(gen_val);
                if entry.table.is_none() {
                    entry.table = table;
                }
            }
        }
    }
    let Some(entry) = heap.eval.primitive_methods.get(&id) else {
        return Ok(None);
    };
    if entry.suppressed {
        return Ok(None);
    }
    let Some(generic) = entry.generic else {
        return Ok(None);
    };
    let class =
        get_attrib(heap, interner, object, "class").and_then(|v| string_operand(heap, interner, v));
    if !heap.get(object).is_some_and(|slot| slot.flags.s4())
        && !class.is_some_and(|class| heap.eval.s4_classes.contains_key(&class))
    {
        return Ok(None);
    }
    // GNU first performs the table quick check and invokes a matching
    // method directly. Doing so before entering the stored generic is also
    // what lets primitive aliases share their canonical method table: a
    // method registered through as.numeric is found when the as.double
    // standardGeneric falls through to .Primitive("as.double").
    if let Some(table) = entry.table {
        let method_table =
            r_core::env::lookup_in_frame(heap, table, interner.intern_symbol(".AllMTable"))
                .map(|binding| binding.value)
                .unwrap_or(table);
        let class_value = attributes::data_class(heap, interner, object);
        if let Some(class) = string_operand(heap, interner, class_value) {
            let key = interner.intern_symbol(&class);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, method_table, key) {
                let method = read_binding(heap, interner, binding, method_table)?;
                if class_vector(heap, interner, method)
                    .iter()
                    .any(|class| class == "internalDispatchMethod")
                {
                    return Ok(None);
                }
                match heap.object(method).cloned() {
                    Some(RObject::Closure { formals, body, env }) => {
                        let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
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
                        return r_core::eval::apply_closure_with_bindings(
                            heap,
                            interner,
                            formals,
                            body,
                            env,
                            args,
                            caller,
                            heap.eval.primitive_call,
                            method,
                            None,
                            &bindings,
                        )
                        .map(Some);
                    }
                    // Primitive/internal default markers mean no S4 method
                    // dispatch, exactly as R_possible_dispatch arranges.
                    Some(RObject::Primitive(_)) => return Ok(None),
                    _ => {}
                }
            }
        }
    }
    let Some(RObject::Closure { formals, body, env }) = heap.object(generic).cloned() else {
        return Ok(None);
    };
    r_core::eval::apply_closure_dispatched(
        heap,
        interner,
        formals,
        body,
        env,
        args,
        caller,
        generic,
        heap.eval.primitive_call,
    )
    .map(Some)
}

/// Group-generic primitive S4 dispatch (Ops, Math, Summary, Complex, matrixOps),
/// matching GNU `DispatchGroup` -> `R_possible_dispatch(..., promisedArgs = FALSE)`.
pub(in crate::primitives) fn dispatch_group_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    group: &str,
    id: PrimitiveId,
    args: ValueId,
    caller: ValueId,
    operands: &[ValueId],
) -> Result<Option<ValueId>, RSignal> {
    // DispatchGroup's fast pretest uses only the first two normalized
    // operands. A later named x cannot by itself start method selection.
    if group == "Summary"
        && operands.iter().take(2).all(|&v| {
            get_attrib(heap, interner, v, "class").is_none()
                && !heap.get(v).is_some_and(|slot| slot.flags.s4())
        })
    {
        return Ok(None);
    }
    if !operands
        .iter()
        .any(|&v| heap.get(v).is_some_and(|slot| slot.flags.s4()))
    {
        return Ok(None);
    }
    let Some(entry) = heap.eval.primitive_methods.get(&id) else {
        return Ok(None);
    };
    if entry.suppressed
        || heap.eval.methods_dispatch_disabled
        || heap.eval.primitive_methods_disabled
    {
        return Ok(None);
    }
    let Some(generic) = entry.generic else {
        return Ok(None);
    };
    // A reset may leave the primitive table unset. Direct Summary methods
    // still quick-match by position, before the generic matches named x.
    // Ignore inherited group entries cached after full dispatch here.
    let table = entry.table.or_else(|| {
        if group != "Summary" {
            return None;
        }
        let RObject::Closure { env, .. } = heap.object(generic)? else {
            return None;
        };
        let length =
            r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".SigLength"))?;
        // GNU R_quick_dispatch has a 200-byte signature buffer. Invalid
        // or oversized signatures must leave selection to the generic.
        if !(1.0..200.0).contains(&first_real(heap, length.value).ok()?) {
            return None;
        }
        r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".MTable"))
            .map(|binding| binding.value)
    });
    let strip_tags = group == "Ops" || group == "matrixOps";
    let mut cells = Vec::with_capacity(operands.len());
    let mut tail = args;
    for &value in operands {
        let Some((expr, cdr, tag)) = pairlist_parts(heap, tail) else {
            return Ok(None);
        };
        tail = cdr;
        let promise = heap.alloc(RObject::Promise {
            expr,
            env: caller,
            value,
        });
        cells.push((promise, if strip_tags { ValueId::NIL } else { tag }));
    }
    let mut promised_args = ValueId::NIL;
    for (car, tag) in cells.into_iter().rev() {
        promised_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: promised_args,
            tag,
        });
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(promised_args);

    // Summary replaces the primitive call's argument list before
    // DispatchGroup. Retain its head for both direct and generic S4 methods.
    let visible = match heap.object(heap.eval.primitive_call) {
        Some(RObject::Language { car, tag, .. }) if group == "Summary" => {
            roots.protect(heap.alloc(RObject::Language {
                car: *car,
                cdr: args,
                tag: *tag,
            }))
        }
        _ => heap.eval.primitive_call,
    };

    if let Some(table) = table {
        let method_table =
            r_core::env::lookup_in_frame(heap, table, interner.intern_symbol(".AllMTable"))
                .map(|binding| binding.value)
                .unwrap_or(table);
        let sig_len = if let Some(RObject::Closure { env, .. }) = heap.object(generic)
            && let Some(binding) =
                r_core::env::lookup_in_frame(heap, *env, interner.intern_symbol(".SigLength"))
        {
            first_real(heap, binding.value).unwrap_or(operands.len() as f64) as usize
        } else {
            get_attrib(heap, interner, generic, "signature")
                .map(|v| string_vec(heap, interner, v).len())
                .unwrap_or(operands.len())
        };
        let mut classes = Vec::with_capacity(sig_len);
        for i in 0..sig_len {
            if let Some(&operand) = operands.get(i) {
                let class_value = attributes::data_class(heap, interner, operand);
                classes.push(
                    string_operand(heap, interner, class_value).unwrap_or_else(|| "NULL".into()),
                );
            } else {
                classes.push("missing".into());
            }
        }
        let key = interner.intern_symbol(&classes.join("#"));
        if let Some(binding) = r_core::env::lookup_in_frame(heap, method_table, key) {
            let method = read_binding(heap, interner, binding, method_table)?;
            if class_vector(heap, interner, method)
                .iter()
                .any(|class| class == "internalDispatchMethod")
            {
                return Ok(None);
            }
            match heap.object(method).cloned() {
                Some(RObject::Closure { formals, body, env }) => {
                    let mut bindings = vec![(interner.intern_symbol(".Method"), method)];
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
                    return r_core::eval::apply_closure_with_bindings(
                        heap,
                        interner,
                        formals,
                        body,
                        env,
                        promised_args,
                        caller,
                        visible,
                        method,
                        None,
                        &bindings,
                    )
                    .map(Some);
                }
                Some(RObject::Primitive(_)) => return Ok(None),
                _ => {}
            }
        }
    }
    let Some(RObject::Closure { formals, body, env }) = heap.object(generic).cloned() else {
        return Ok(None);
    };
    r_core::eval::apply_closure_dispatched(
        heap,
        interner,
        formals,
        body,
        env,
        promised_args,
        caller,
        generic,
        visible,
    )
    .map(Some)
}

pub(in crate::primitives) fn set_primitive_methods(
    heap: &mut Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let code = string_operand(heap, interner, values[2]).ok_or(EvalError::TypeError(
        "argument 'code' must be a character string",
    ))?;
    if values[1] == ValueId::NIL {
        let old = !heap.eval.primitive_methods_disabled;
        match code.as_bytes().first().map(u8::to_ascii_lowercase) {
            Some(b'c') => heap.eval.primitive_methods_disabled = true,
            Some(b's') => heap.eval.primitive_methods_disabled = false,
            _ => {}
        }
        return Ok(heap.alloc(RObject::Logical(vec![i32::from(old)])));
    }
    let id = match heap.object(values[1]) {
        Some(RObject::Primitive(id)) => *id,
        _ => get_attrib(heap, interner, values[1], "internal")
            .and_then(|v| string_operand(heap, interner, v))
            .and_then(|n| primitive_id_for_name(&n))
            .ok_or(EvalError::TypeError("invalid primitive method target"))?,
    };
    match code.as_str() {
        "clear" => {
            heap.eval.primitive_methods.remove(&id);
        }
        "set" | "reset" | "suppress" => {
            if values[3] != ValueId::NIL
                && !matches!(heap.object(values[3]), Some(RObject::Closure { .. }))
            {
                return Err(EvalError::TypeError(
                    "the formal definition of a primitive generic must be a function object",
                )
                .into());
            }
            let entry = heap.eval.primitive_methods.entry(id).or_default();
            entry.suppressed = code == "suppress";
            if !entry.suppressed && values[3] != ValueId::NIL {
                entry.generic.get_or_insert(values[3]);
            }
            if code == "set" && values[4] != ValueId::NIL {
                entry.table = Some(values[4]);
            }
        }
        _ => {
            return Err(EvalError::Condition(format!(
                "invalid primitive methods code (\"{code}\"): should be \"clear\", \"reset\", \"set\", or \"suppress\""
            ))
            .into());
        }
    }
    Ok(values[0])
}
