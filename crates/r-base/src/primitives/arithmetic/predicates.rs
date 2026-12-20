use super::super::*;

/// `is.na(x)` — elementwise NA detection across the atomic types.
pub fn is_na_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let na_int = r_core::object::NA_INTEGER;
    let non_vec_type: Option<&'static str> = match heap.object(value) {
        Some(RObject::Expression(_)) => Some("expression"),
        Some(RObject::Language { .. }) => Some("language"),
        Some(RObject::Symbol { .. }) => Some("symbol"),
        Some(RObject::Closure { .. }) => Some("closure"),
        Some(RObject::Primitive(id)) => Some(id.type_name()),
        Some(RObject::Environment { .. }) => Some("environment"),
        _ => None,
    };
    if let Some(ty) = non_vec_type {
        let msg = format!("is.na() applied to non-(list or vector) of type '{ty}'");
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap, interner, &msg, caller_env, call,
        )?;
    }
    let out: Vec<i32> = match heap.object(value) {
        Some(RObject::Logical(v)) => v.iter().map(|x| (*x == na_int) as i32).collect(),
        Some(RObject::Integer(v)) => v.iter().map(|x| (*x == na_int) as i32).collect(),
        Some(RObject::Real(v)) => v.iter().map(|x| x.is_nan() as i32).collect(),
        // GNU's complex missingness exactly: either component's NA or
        // NaN marks the element — the missing complex poisons wholly.
        Some(RObject::Complex(v)) => v
            .iter()
            .map(|z| (z.r.is_nan() || z.i.is_nan()) as i32)
            .collect(),
        Some(RObject::String(v)) => v
            .iter()
            .map(|x| (interner.string_text(*x) == "\0NA") as i32)
            .collect(),
        Some(RObject::Nil) | Some(RObject::Environment { .. }) => Vec::new(),
        None if value == ValueId::NIL => Vec::new(),
        Some(RObject::Raw(v)) => vec![0; v.len()],
        Some(RObject::Expression(items)) => vec![0; items.len()],
        // Classed objects have already gone through is.na dispatch.
        Some(RObject::List(items)) => items
            .iter()
            .map(|&item| match heap.object(item) {
                Some(RObject::Logical(v)) | Some(RObject::Integer(v)) if v.len() == 1 => {
                    (v[0] == r_core::object::NA_INTEGER) as i32
                }
                Some(RObject::Real(v)) if v.len() == 1 => v[0].is_nan() as i32,
                Some(RObject::Complex(v)) if v.len() == 1 => {
                    (v[0].r.is_nan() || v[0].i.is_nan()) as i32
                }
                Some(RObject::String(v)) if v.len() == 1 => {
                    (interner.string_text(v[0]) == "\0NA") as i32
                }
                _ => 0,
            })
            .collect(),
        Some(RObject::Pairlist { .. }) => {
            let mut flags = Vec::new();
            let mut cursor = value;
            while let Some((car, cdr, _)) = pairlist_parts(heap, cursor) {
                let is_scalar_na = match heap.object(car) {
                    Some(RObject::Logical(v)) | Some(RObject::Integer(v)) if v.len() == 1 => {
                        v[0] == r_core::object::NA_INTEGER
                    }
                    Some(RObject::Real(v)) if v.len() == 1 => v[0].is_nan(),
                    Some(RObject::Complex(v)) if v.len() == 1 => v[0].r.is_nan() || v[0].i.is_nan(),
                    Some(RObject::String(v)) if v.len() == 1 => {
                        interner.string_text(v[0]) == "\0NA"
                    }
                    _ => false,
                };
                flags.push(is_scalar_na as i32);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            flags
        }
        _ => vec![0],
    };
    // GNU's attribute rules exactly — names, dim and dimnames riding
    // the logical result on atomic input, unrelated attributes never
    // copying.
    let mut result = heap.alloc(RObject::Logical(out));
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, value, attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

// A classed value falls back to its is.na method when anyNA dispatch does
// not establish missingness. GNU uses any(is.na(x)) for that fallback.
fn anyna_class_fallback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<bool, RSignal> {
    let operand = heap.alloc(RObject::Promise {
        expr: value,
        env: caller_env,
        value,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: operand,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    if let Some(flags) = try_method_dispatch(heap, interner, "is.na", args, caller_env)? {
        return Ok(
            matches!(heap.object(flags), Some(RObject::Logical(values)) if values.contains(&1)),
        );
    }
    Ok(crate::primitives::types::any_na_scan(
        heap, interner, value, false,
    ))
}

fn anyna_recursive_scan(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    caller_env: ValueId,
) -> Result<bool, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(x);
    let items = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        Some(RObject::Pairlist { .. }) => raw_args(heap, x),
        _ => {
            return Ok(crate::primitives::types::any_na_scan(
                heap, interner, x, true,
            ));
        }
    };
    for item in items {
        if get_attrib(heap, interner, item, "class").is_none() {
            if anyna_recursive_scan(heap, interner, item, caller_env)? {
                return Ok(true);
            }
            continue;
        }
        for class in class_vector(heap, interner, item) {
            let symbol = interner.intern_symbol(&format!("anyNA.{class}"));
            let Some((_, binding)) = r_core::env::lookup(heap, caller_env, symbol) else {
                continue;
            };
            let method = force_if_promise(heap, interner, binding.value)?;
            if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned() {
                let yes = heap.alloc(RObject::Logical(vec![1]));
                let tail = heap.alloc(RObject::Pairlist {
                    car: yes,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let operand = heap.alloc(RObject::Promise {
                    expr: item,
                    env: caller_env,
                    value: item,
                });
                let args = heap.alloc(RObject::Pairlist {
                    car: operand,
                    cdr: tail,
                    tag: ValueId::NIL,
                });
                let answer = r_core::eval::apply_closure_public(
                    heap, interner, formals, body, env, args, caller_env,
                )?;
                let answer = force_if_promise(heap, interner, answer)?;
                // GNU coerces only the first element here. TRUE and NA
                // both establish missingness in the recursive call.
                if crate::primitives::coercion::first_as_logical(heap, answer) != Some(0) {
                    return Ok(true);
                }
                break;
            }
        }
        if anyna_class_fallback(heap, interner, item, caller_env)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(in crate::primitives) fn anyna_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exact argument rules — count validation before
    // matching, exact-then-partial-then-positional arrangement,
    // internal-generic dispatch for classed input, and the
    // elementwise scan exactly as the missingness rules arrange.
    let mut count = 0usize;
    let mut scan = args;
    while let Some(RObject::Pairlist { cdr, .. }) = heap.object(scan) {
        count += 1;
        if *cdr == ValueId::NIL {
            break;
        }
        scan = *cdr;
    }
    if count == 0 || count > 2 {
        return Err(EvalError::Condition("anyNA takes 1 or 2 arguments".to_string()).into());
    }
    // collect (tag-text, expr) exactly as the call arranges
    let mut parts: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        let tag_text = match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        parts.push((tag_text, *car));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
    }
    // GNU's exact-then-partial matching over the (x, recursive)
    // formals, positional fill last
    let formals = ["x", "recursive"];
    let mut slots: Vec<Option<usize>> = vec![None; 2];
    let mut used = vec![false; parts.len()];
    for pass in 0..2 {
        for (i, (tag, _)) in parts.iter().enumerate() {
            if used[i] {
                continue;
            }
            if let Some(name) = tag {
                let hit = formals.iter().position(|f| {
                    if pass == 0 {
                        f == &name.as_str()
                    } else {
                        name.len() < f.len() && f.starts_with(name.as_str())
                    }
                });
                if let Some(fi) = hit
                    && slots[fi].is_none()
                {
                    slots[fi] = Some(i);
                    used[i] = true;
                }
            }
        }
    }
    // positional fill over untagged arguments
    let mut next_formal = 0usize;
    for (i, (tag, _)) in parts.iter().enumerate() {
        if used[i] || tag.is_some() {
            continue;
        }
        while next_formal < 2 && slots[next_formal].is_some() {
            next_formal += 1;
        }
        if next_formal < 2 {
            slots[next_formal] = Some(i);
            used[i] = true;
        }
    }
    // x unfilled — GNU names the first supplied tag exactly
    if slots[0].is_none() {
        let first_tag = parts
            .iter()
            .find_map(|(t, _)| t.clone())
            .unwrap_or_default();
        return Err(EvalError::Condition(format!(
            "supplied argument name '{first_tag}' does not match 'x'"
        ))
        .into());
    }
    // GNU forces both formals through the validation rules —
    // an empty matched argument reports its 1-based call position
    // exactly as the forcing order arranges.
    for (fi, slot) in slots.iter().enumerate() {
        if let Some(pi) = slot
            && parts[*pi].1 == ValueId::MISSING
        {
            return Err(EvalError::Condition(format!("argument {} is empty", pi + 1)).into());
        }
        let _ = fi;
    }
    let Some(x_slot) = slots[0] else {
        return Err(
            EvalError::Condition("argument \"x\" is missing, with no default".to_string()).into(),
        );
    };
    let x_expr = parts[x_slot].1;
    let x_evaled = eval(heap, interner, x_expr, caller_env)?;
    let x = force_if_promise(heap, interner, x_evaled)?;
    // the internal-generic arrangement — classed input dispatches
    // with every original argument forwarded exactly as GNU
    let x_classes = class_vector(heap, interner, x);
    if !x_classes.is_empty() {
        for class in &x_classes {
            let method_sym = interner.intern_symbol(&format!("anyNA.{class}"));
            // GNU's R_LookupMethod chain walk exactly — the unified
            // environment lookup reading ordered and hashed frames alike,
            // exactly as methods defined in the hashed .GlobalEnv resolve.
            let mut found_method = None;
            if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, method_sym) {
                let forced = force_if_promise(heap, interner, binding.value)?;
                if matches!(heap.object(forced), Some(RObject::Closure { .. })) {
                    found_method = Some(forced);
                }
            }
            if let Some(method) = found_method {
                // forward the call with x's value substituted —
                // the remaining tags ride through exactly as the
                // internal generic arranges
                let mut arg_node = ValueId::NIL;
                for (tag, expr) in parts.iter().rev() {
                    let carried = if *expr == x_expr {
                        heap.alloc(RObject::Promise {
                            expr: x,
                            env: caller_env,
                            value: x,
                        })
                    } else {
                        *expr
                    };
                    let tag_obj = match tag {
                        Some(t) => {
                            let sym = interner.intern_symbol(t);
                            heap.alloc(RObject::Symbol {
                                name: sym,
                                value: ValueId::NIL,
                                internal: ValueId::NIL,
                            })
                        }
                        None => ValueId::NIL,
                    };
                    arg_node = heap.alloc(RObject::Pairlist {
                        car: carried,
                        cdr: arg_node,
                        tag: tag_obj,
                    });
                }
                if let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned()
                {
                    let applied = r_core::eval::apply_closure_public(
                        heap, interner, formals, body, env, arg_node, caller_env,
                    )?;
                    return force_if_promise(heap, interner, applied);
                }
            }
        }
    }
    // unused named arguments error with their deparsed text
    for (i, (tag, expr)) in parts.iter().enumerate() {
        if !used[i]
            && let Some(name) = tag
        {
            let deparsed = r_core::print::deparse(heap, interner, *expr);
            return Err(
                EvalError::Condition(format!("unused argument ({name} = {deparsed})")).into(),
            );
        }
    }
    // GNU's recursive formal exactly: defaulting FALSE, coerced
    // logically, the first element deciding — list and pairlist
    // elements counting non-recursively only when the element itself
    // is scalar missing, recursion descending fully exactly as
    // do_anyNA arranges.
    let recursive = if let Some(ri) = slots[1] {
        let rv = eval(heap, interner, parts[ri].1, caller_env)?;
        let rv = force_if_promise(heap, interner, rv)?;
        crate::primitives::coercion::first_as_logical(heap, rv)
            .map(|v| v != 0)
            .unwrap_or(false)
    } else {
        false
    };
    let found = if get_attrib(heap, interner, x, "class").is_some() {
        anyna_class_fallback(heap, interner, x, caller_env)?
    } else if recursive {
        anyna_recursive_scan(heap, interner, x, caller_env)?
    } else {
        crate::primitives::types::any_na_scan(heap, interner, x, false)
    };
    Ok(heap.alloc(RObject::Logical(vec![found as i32])))
}

pub(in crate::primitives) fn is_finite_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's documented matrix: NA answers FALSE for all three;
    // is.nan is TRUE for NaN but FALSE for NA — the low-word payload
    // distinction exactly as R_IsNA/R_IsNaN arrange. Complex values
    // classify componentwise exactly as do_isnan/do_isfinite/do_isinfinite.
    let generic = match id {
        IS_FINITE => "is.finite",
        IS_INFINITE => "is.infinite",
        _ => "is.nan",
    };
    let probe = dispatch_or_eval_probe(heap, interner, generic, args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
    let x = operands[0];
    let classify = |v: f64| -> (bool, bool, bool) {
        // (finite, infinite, nan)
        if v.is_nan() {
            (false, false, r_core::object::is_nan_real(v))
        } else if v.is_infinite() {
            (false, true, false)
        } else {
            (true, false, false)
        }
    };
    let out: Vec<i32> = match heap.object(x) {
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|&v| {
                let (fin, inf, nan) = classify(v);
                let answer = match id {
                    IS_FINITE => fin,
                    IS_INFINITE => inf,
                    _ => nan,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|z| {
                let answer = match id {
                    IS_FINITE => z.r.is_finite() && z.i.is_finite(),
                    IS_INFINITE => {
                        !((z.r.is_nan() || z.r.is_finite()) && (z.i.is_nan() || z.i.is_finite()))
                    }
                    _ => r_core::object::is_nan_real(z.r) || r_core::object::is_nan_real(z.i),
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| {
                let missing = v == r_core::object::NA_INTEGER;
                let answer = match id {
                    IS_FINITE => !missing,
                    _ => false,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                let missing = v == r_core::object::NA_INTEGER;
                let answer = match id {
                    IS_FINITE => !missing,
                    _ => false,
                };
                answer as i32
            })
            .collect(),
        Some(RObject::String(vals)) => vals.iter().map(|_| 0).collect(),
        Some(RObject::Raw(vals)) => vals.iter().map(|_| 0).collect(),
        Some(RObject::Nil) | None => Vec::new(),
        Some(other) => {
            let type_name = match other {
                RObject::List(_) => "list",
                RObject::Pairlist { .. } => "pairlist",
                RObject::Closure { .. } => "closure",
                RObject::Primitive(id) => id.type_name(),
                RObject::Environment { .. } => "environment",
                RObject::Symbol { .. } => "symbol",
                RObject::Language { .. } => "language",
                RObject::Expression(_) => "expression",
                RObject::S4Object => "S4",
                _ => "unknown",
            };
            return Err(EvalError::Condition(format!(
                "default method not implemented for type '{type_name}'"
            ))
            .into());
        }
    };
    // GNU's copyDimAndNames rule exactly as the unary is.* predicates
    // arrange: dimensions, dimnames, and names ride the logical result.
    let mut result = heap.alloc(RObject::Logical(out));
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, x, attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}
