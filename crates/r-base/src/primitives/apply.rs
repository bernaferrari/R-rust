use super::*;

/// `lapply(x, f)` / `sapply(x, f)` — apply a closure to each element.
/// Atomic vectors box elements as length-one vectors (GNU exactly); list
/// elements pass through unboxed. Application reuses the closure machinery
/// through a synthetic argument pairlist — the element is already a value,
/// and vector values self-evaluate when the argument promise forces.
/// sapply simplifies homogeneous length-one results into a vector, GNU's
/// canonical simplification shape.
/// GNU's as.list coercion for the apply family exactly — functions
/// iterate as c(formals(x), list(body(x))) exactly as as.list dispatches;
/// primitives carry NULL bodies so they iterate the single body element.
pub fn apply_sequence_elements(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    // Shape extraction first — the match borrows the heap immutably while
    // symbol allocation borrows it mutably exactly as the lattice arranges.
    let closure_parts = match heap.object(x) {
        Some(RObject::Closure { formals, body, .. }) => Some((*formals, *body)),
        _ => None,
    };
    if let Some((formals, body)) = closure_parts {
        {
            let mut out: Vec<ValueId> = Vec::new();
            let mut cursor = formals;
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                let (car, cdr) = (*car, *cdr);
                // GNU's c(formals(x)) materialization exactly — the
                // missing-default sentinel reads as the empty-name symbol
                // once it leaves the pairlist lattice exactly as
                // as.list.function arranges.
                let entry = if car == ValueId::MISSING {
                    let empty_name = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol {
                        name: empty_name,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    })
                } else {
                    car
                };
                out.push(entry);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            out.push(body);
            return Ok(out);
        }
    }
    match heap.object(x) {
        Some(RObject::Primitive(_)) => Ok(vec![heap.alloc(RObject::Nil)]),
        _ => sequence_elements(heap, x),
    }
}

pub fn apply_family(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let fun = roots.protect(r_core::apply::resolve_apply_function(
        heap,
        interner,
        operands[1],
        caller_env,
    )?);
    let x = roots.protect(r_core::apply::apply_input(heap, interner, operands[0])?);
    let elements = apply_sequence_elements(heap, interner, x)?;
    // GNU's variadic forwarding exactly — the trailing operands ride
    // every application behind the element exactly as lapply's ...
    // arranges, their tags carrying the named matching lattice.
    let mut simplify = None;
    let mut use_names = None;
    let mut extra_nodes: Vec<(ValueId, ValueId)> = Vec::new();
    {
        let mut cursor = args;
        let mut position = 0usize;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            let (car, tag, next) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            position += 1;
            if position > 2 {
                if op == SAPPLY
                    && let Some(RObject::Symbol { name, .. }) = heap.object(tag)
                {
                    match interner.symbol_name(*name) {
                        "simplify" => {
                            simplify = Some(car);
                            cursor = next;
                            continue;
                        }
                        "USE.NAMES" => {
                            use_names = Some(car);
                            cursor = next;
                            continue;
                        }
                        _ => {}
                    }
                }
                let promise = if matches!(heap.object(car), Some(RObject::Promise { .. })) {
                    car
                } else {
                    r_core::eval::new_promise(heap, car, caller_env)
                };
                extra_nodes.push((promise, tag));
            }
            cursor = next;
        }
    }
    // Primitives and closures both apply through the shared value passing
    // machinery exactly as GNU's lapplyFUN dispatches.
    let closure_parts = match heap.object(fun) {
        Some(RObject::Closure { formals, body, env }) => Some((*formals, *body, *env)),
        _ => None,
    };
    let mut results = Vec::new();
    for element in elements {
        if let Some((formals, body, closure_env)) = closure_parts {
            let forced = heap.alloc(RObject::Promise {
                expr: element,
                env: caller_env,
                value: element,
            });
            let mut tail = ValueId::NIL;
            for (extra, etag) in extra_nodes.iter().rev() {
                tail = heap.alloc(RObject::Pairlist {
                    car: *extra,
                    cdr: tail,
                    tag: *etag,
                });
            }
            let arg_node = heap.alloc(RObject::Pairlist {
                car: forced,
                cdr: tail,
                tag: ValueId::NIL,
            });
            let applied = r_core::eval::apply_closure_with_id(
                heap,
                interner,
                formals,
                body,
                closure_env,
                arg_node,
                caller_env,
                fun,
            )?;
            let applied = force_if_promise(heap, interner, applied)?;
            results.push(applied);
        } else {
            results.push(apply_fun_to_extra(
                heap,
                interner,
                fun,
                element,
                &extra_nodes,
                caller_env,
            )?);
        }
    }
    // Iteration names ride the output exactly as GNU's apply family —
    // pairlist inputs contribute their tags.
    let use_char_names = if let Some(expr) = use_names {
        let v = eval(heap, interner, expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        logical_scalar(heap, v)
    } else {
        op == SAPPLY
    };
    let iter_names = iteration_names_impl(heap, interner, x, use_char_names);
    let stamp_names =
        |heap: &mut Heap, interner: &mut SymbolInterner, result: ValueId| -> EvalResult {
            if !iter_names.is_empty() {
                let interned: Vec<_> = iter_names
                    .iter()
                    .map(|n| interner.intern_string(n))
                    .collect();
                let names_obj = heap.alloc(RObject::String(interned));
                return copy_with_attrib(heap, interner, result, "names", names_obj)
                    .map_err(Into::into);
            }
            Ok(result)
        };
    if op == LAPPLY {
        let list = heap.alloc(RObject::List(results));
        return stamp_names(heap, interner, list);
    }
    // GNU's simplify arrangement exactly — simplify=FALSE keeps the list
    // lattice with the names stamped exactly as lapply arranges.
    let simplify_flag = if let Some(expr) = simplify {
        let v = eval(heap, interner, expr, caller_env)?;
        let v = force_if_promise(heap, interner, v)?;
        !matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.as_slice() == [0])
    } else {
        true
    };
    if !simplify_flag {
        let list = heap.alloc(RObject::List(results));
        return stamp_names(heap, interner, list);
    }
    // sapply simplification: homogeneous length-one atomic results unbox
    // into a single vector of the common type; anything else stays a list.
    let result_count = results.len();
    let first_result_names = results
        .first()
        .and_then(|first| get_attrib(heap, interner, *first, "names"))
        .unwrap_or(ValueId::NIL);
    let simplified = simplify_sapply(heap, interner, results)?;
    if get_attrib(heap, interner, simplified, "dim").is_some() {
        // GNU simplify2array uses names(x[[1]]) for the first dimension
        // and names(answer) for the final dimension. For the matrix case
        // here the final dimension is the column dimension.
        let column_names = if !iter_names.is_empty() && iter_names.len() == result_count {
            let interned: Vec<_> = iter_names
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            heap.alloc(RObject::String(interned))
        } else {
            ValueId::NIL
        };
        if first_result_names != ValueId::NIL || column_names != ValueId::NIL {
            let dimnames = heap.alloc(RObject::List(vec![first_result_names, column_names]));
            return copy_with_attrib(heap, interner, simplified, "dimnames", dimnames)
                .map_err(RSignal::from);
        }
        return Ok(simplified);
    }
    let out_len = vector_length(heap, simplified).unwrap_or(0);
    if !iter_names.is_empty() && iter_names.len() == out_len {
        stamp_names(heap, interner, simplified)
    } else {
        Ok(simplified)
    }
}

/// GNU's factor-decode lattice exactly — factor-classed results simplify
/// through their character labels exactly as unlist+as.vector arranges,
/// the matrix assembly riding the decoded character vector rather than
/// the integer codes.
fn factor_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "factor"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

fn decode_factor_labels(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId) -> ValueId {
    let levels = get_attrib(heap, interner, value, "levels")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => Some(vals.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let codes = match heap.object(value) {
        Some(RObject::Integer(vals)) => vals.clone(),
        _ => Vec::new(),
    };
    let out: Vec<r_core::intern::InternedStr> = codes
        .iter()
        .map(|&code| {
            if code == r_core::object::NA_INTEGER {
                interner.intern_string("\0NA")
            } else {
                levels
                    .get((code - 1).max(0) as usize)
                    .copied()
                    .unwrap_or_else(|| interner.intern_string(""))
            }
        })
        .collect();
    heap.alloc(RObject::String(out))
}

/// GNU's simplification rule shape: every result a length-one atomic vector
/// of one type unboxes elementwise; otherwise the list stands.
pub fn simplify_sapply(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    results: Vec<ValueId>,
) -> EvalResult {
    if results.is_empty() {
        return Ok(heap.alloc(RObject::List(results)));
    }
    // Factor-classed results decode to their character labels before the
    // homogeneous assembly exactly as GNU's unlist/as.vector lattice
    // arranges — a factor never reaches the matrix as integer codes.
    let all_factors = results.iter().all(|r| factor_classed(heap, interner, *r));
    let results = if all_factors {
        results
            .iter()
            .map(|r| decode_factor_labels(heap, interner, *r))
            .collect()
    } else {
        results
    };
    if results.is_empty() {
        return Ok(heap.alloc(RObject::List(results)));
    }
    // GNU's uniform length-n assembly exactly: results sharing one atomic
    // type and a length beyond one bind column-major into a matrix — the
    // dim-of-slice answers arranging rows precisely as apply shapes them.
    let lens: Vec<usize> = results
        .iter()
        .map(|r| vector_length(heap, *r).unwrap_or(0))
        .collect();
    if lens[0] > 1 && lens.iter().all(|l| *l == lens[0]) {
        let n = lens[0];
        let count = results.len();
        let all_int = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::Integer(vals)) if vals.len() == n));
        let all_real = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::Real(vals)) if vals.len() == n));
        let all_str = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::String(vals)) if vals.len() == n));
        let all_logi = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::Logical(vals)) if vals.len() == n));
        let all_raw = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::Raw(vals)) if vals.len() == n));
        let all_complex = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::Complex(vals)) if vals.len() == n));
        let all_list = results
            .iter()
            .all(|r| matches!(heap.object(*r), Some(RObject::List(vals)) if vals.len() == n));
        if all_list {
            // GNU's list-matrix arrangement exactly — homogeneous list
            // results bind column-major into a matrix of mode list with
            // the dim answering rows-by-count precisely as simplify2array
            // arranges.
            let mut flat: Vec<ValueId> = Vec::with_capacity(n * count);
            for r in &results {
                if let Some(RObject::List(vals)) = heap.object(*r) {
                    for v in vals {
                        flat.push(*v);
                    }
                }
            }
            let matrix = heap.alloc(RObject::List(flat));
            let dim = heap.alloc(RObject::Integer(vec![n as i32, count as i32]));
            return copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from);
        }
        if all_int || all_real || all_str || all_logi || all_raw || all_complex {
            let matrix = if all_complex {
                let mut flat: Vec<r_core::object::RComplex> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::Complex(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::Complex(flat))
            } else if all_int {
                let mut flat: Vec<i32> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::Integer(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::Integer(flat))
            } else if all_real {
                let mut flat: Vec<f64> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::Real(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::Real(flat))
            } else if all_str {
                let mut flat: Vec<r_core::intern::InternedStr> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::String(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::String(flat))
            } else if all_raw {
                let mut flat: Vec<u8> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::Raw(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::Raw(flat))
            } else {
                let mut flat: Vec<i32> = Vec::with_capacity(n * count);
                for r in &results {
                    if let Some(RObject::Logical(vals)) = heap.object(*r) {
                        for v in vals {
                            flat.push(*v);
                        }
                    }
                }
                heap.alloc(RObject::Logical(flat))
            };
            let dim = heap.alloc(RObject::Integer(vec![n as i32, count as i32]));
            return copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from);
        }
    }
    enum Kind {
        Logical,
        Integer,
        Real,
        Complex,
        String,
        Raw,
    }
    let mut kind: Option<Kind> = None;
    for result in &results {
        let this = match heap.object(*result) {
            Some(RObject::Logical(v)) if v.len() == 1 => Kind::Logical,
            Some(RObject::Integer(v)) if v.len() == 1 => Kind::Integer,
            Some(RObject::Real(v)) if v.len() == 1 => Kind::Real,
            Some(RObject::Complex(v)) if v.len() == 1 => Kind::Complex,
            Some(RObject::String(v)) if v.len() == 1 => Kind::String,
            Some(RObject::Raw(v)) if v.len() == 1 => Kind::Raw,
            _ => return Ok(heap.alloc(RObject::List(results))),
        };
        match (&kind, &this) {
            (None, _) => kind = Some(this),
            (Some(Kind::Logical), Kind::Logical) => {}
            (Some(Kind::Integer), Kind::Integer) => {}
            (Some(Kind::Real), Kind::Real) => {}
            (Some(Kind::Complex), Kind::Complex) => {}
            (Some(Kind::String), Kind::String) => {}
            (Some(Kind::Raw), Kind::Raw) => {}
            (Some(Kind::Raw), _) | (_, Kind::Raw) => {
                return Ok(heap.alloc(RObject::List(results)));
            }
            // Character mixtures dominate — GNU coerces to character when
            // any result is character.
            (Some(Kind::String), _) | (_, Kind::String) => kind = Some(Kind::String),
            // Complex dominates the numeric lattice exactly as GNU's type
            // hierarchy arranges — logical, integer and real scalars lift
            // into complex with a zero imaginary part.
            (Some(Kind::Complex), _) | (_, Kind::Complex) => kind = Some(Kind::Complex),
            (Some(Kind::Logical), Kind::Integer) | (Some(Kind::Integer), Kind::Logical) => {
                kind = Some(Kind::Integer)
            }
            _ => kind = Some(Kind::Real),
        }
    }
    match kind {
        Some(Kind::Logical) => {
            let mut out = Vec::new();
            for result in results {
                match heap.object(result) {
                    Some(RObject::Logical(v)) => out.push(v[0]),
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                }
            }
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(Kind::Integer) => {
            let mut out = Vec::new();
            for result in results {
                match heap.object(result) {
                    Some(RObject::Integer(v) | RObject::Logical(v)) => out.push(v[0]),
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                }
            }
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(Kind::Complex) => {
            // GNU's numeric-to-complex lifting exactly: the real part
            // carries the coerced value and the imaginary part is zero,
            // missingness propagating through the real part's NA.
            let mut out = Vec::new();
            for result in results {
                let lifted = match heap.object(result) {
                    Some(RObject::Complex(v)) => v[0],
                    Some(RObject::Real(v)) => r_core::object::RComplex { r: v[0], i: 0.0 },
                    Some(RObject::Integer(v)) => r_core::object::RComplex {
                        r: if v[0] == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v[0] as f64
                        },
                        i: 0.0,
                    },
                    Some(RObject::Logical(v)) => r_core::object::RComplex {
                        r: if v[0] == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v[0] as f64
                        },
                        i: 0.0,
                    },
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                };
                out.push(lifted);
            }
            Ok(heap.alloc(RObject::Complex(out)))
        }
        Some(Kind::String) => {
            let mut out = Vec::new();
            for result in results {
                let interned = match heap.object(result) {
                    Some(RObject::String(v)) => v[0],
                    // GNU's character-dominant simplification exactly —
                    // atomic scalar results coerce through the ordinary
                    // as.character lattice rather than rejecting the
                    // mixture. Missing atomic values become the character
                    // missing sentinel, not the literal text "NA".
                    Some(RObject::Logical(v)) => interner.intern_string(match v[0] {
                        r_core::object::NA_INTEGER => "\0NA",
                        0 => "FALSE",
                        _ => "TRUE",
                    }),
                    Some(RObject::Integer(v)) => {
                        let text = if v[0] == r_core::object::NA_INTEGER {
                            "\0NA".to_string()
                        } else {
                            v[0].to_string()
                        };
                        interner.intern_string(&text)
                    }
                    Some(RObject::Real(v)) => {
                        let text = if v[0].is_nan() {
                            if v[0].to_bits() == r_core::object::NA_REAL_BITS {
                                "\0NA".to_string()
                            } else {
                                "NaN".to_string()
                            }
                        } else {
                            r_core::print::format_real(v[0])
                        };
                        interner.intern_string(&text)
                    }
                    Some(RObject::Complex(v)) => {
                        let text = if r_core::object::is_na_real(v[0].r)
                            || r_core::object::is_na_real(v[0].i)
                        {
                            "\0NA".to_string()
                        } else {
                            r_core::print::format_complex(v[0])
                        };
                        interner.intern_string(&text)
                    }
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                };
                out.push(interned);
            }
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(Kind::Raw) => {
            let mut out = Vec::new();
            for result in results {
                match heap.object(result) {
                    Some(RObject::Raw(v)) => out.push(v[0]),
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                }
            }
            Ok(heap.alloc(RObject::Raw(out)))
        }
        _ => {
            let mut out = Vec::new();
            for result in results {
                match heap.object(result) {
                    Some(RObject::Real(v)) => out.push(v[0]),
                    Some(RObject::Integer(v) | RObject::Logical(v)) => {
                        if v[0] == r_core::object::NA_INTEGER {
                            out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                        } else {
                            out.push(v[0] as f64);
                        }
                    }
                    _ => return Err(EvalError::TypeError("simplify kind drift").into()),
                }
            }
            Ok(heap.alloc(RObject::Real(out)))
        }
    }
}

/// Apply a closure or primitive-reference to one vector argument — the
/// same dual shape lapply resolves.
pub fn apply_fun_to(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    arg: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The argument arrives already evaluated — wrapping it in a pre-forced
    // promise keeps primitive argument forcing value-faithful exactly as
    // GNU: forcing yields the object itself rather than re-evaluating it
    // as an expression, which would mis-evaluate symbols as lookups.
    let forced = heap.alloc(RObject::Promise {
        expr: arg,
        env: caller_env,
        value: arg,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = r_core::eval::apply_closure_with_id(
                heap, interner, formals, body, env, arg_node, caller_env, fun,
            )?;
            force_if_promise(heap, interner, applied)
        }
        Some(RObject::Primitive(builtin)) => {
            call_primitive(heap, interner, builtin, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// Variadic application exactly as GNU's apply family arranges — the
/// element riding first with every forwarded argument appended in order,
/// tags preserved so named formals match.
pub fn apply_fun_to_extra(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    arg: ValueId,
    extras: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> EvalResult {
    let forced = heap.alloc(RObject::Promise {
        expr: arg,
        env: caller_env,
        value: arg,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    for (value, tag) in extras {
        // Lazy extras arrive as unforced promises and ride into the call
        // untouched exactly as GNU's ... forwarding; plain values get the
        // pre-forced wrapper.
        let forced_extra = if matches!(heap.object(*value), Some(RObject::Promise { .. })) {
            *value
        } else {
            heap.alloc(RObject::Promise {
                expr: *value,
                env: caller_env,
                value: *value,
            })
        };
        let node = heap.alloc(RObject::Pairlist {
            car: forced_extra,
            cdr: ValueId::NIL,
            tag: *tag,
        });
        // append at the end of the chain
        let mut cursor = arg_node;
        while let Some(RObject::Pairlist { cdr, .. }) = heap.object(cursor) {
            let cdr = *cdr;
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cursor) {
            *cdr = node;
        }
        let _ = arg_node;
    }
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = r_core::eval::apply_closure_with_id(
                heap, interner, formals, body, env, arg_node, caller_env, fun,
            )?;
            force_if_promise(heap, interner, applied)
        }
        Some(RObject::Primitive(builtin)) => {
            call_primitive(heap, interner, builtin, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// Apply one function value to positionally-constructed arguments —
/// the shared helper Filter/Reduce/mapply compose over, mirroring
/// apply_family's closure path for the multi-argument case.
pub fn apply_fun_multi(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    arguments: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    if arguments.len() == 1 {
        return apply_fun_to(heap, interner, fun, arguments[0], caller_env);
    }
    // Closure path: bind the arguments in order exactly as a direct
    // call would.
    let closure_parts = match heap.object(fun) {
        Some(RObject::Closure { formals, body, env }) => Some((*formals, *body, *env)),
        _ => None,
    };
    if let Some((formals, body, closure_env)) = closure_parts {
        let mut arg_node = ValueId::NIL;
        for value in arguments.iter().rev() {
            let forced = heap.alloc(RObject::Promise {
                expr: *value,
                env: caller_env,
                value: *value,
            });
            arg_node = heap.alloc(RObject::Pairlist {
                car: forced,
                cdr: arg_node,
                tag: ValueId::NIL,
            });
        }
        let applied = r_core::eval::apply_closure_with_id(
            heap,
            interner,
            formals,
            body,
            closure_env,
            arg_node,
            caller_env,
            fun,
        )?;
        return force_if_promise(heap, interner, applied);
    }
    // Primitives dispatch through the same pairlist chain exactly as
    // apply_fun_to's single-argument shape.
    if let Some(RObject::Primitive(builtin)) = heap.object(fun).cloned() {
        let mut arg_node = ValueId::NIL;
        for value in arguments.iter().rev() {
            let forced = heap.alloc(RObject::Promise {
                expr: *value,
                env: caller_env,
                value: *value,
            });
            arg_node = heap.alloc(RObject::Pairlist {
                car: forced,
                cdr: arg_node,
                tag: ValueId::NIL,
            });
        }
        return call_primitive(heap, interner, builtin, arg_node, caller_env);
    }
    Err(EvalError::NotCallable.into())
}

/// Filter(f, x) — keep the elements f answers TRUE for exactly as
/// GNU: truthy length-one logicals decide, anything else drops.
pub fn filter_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let fun = operands[0];
    let elements = sequence_elements(heap, operands[1])?;
    let mut kept: Vec<ValueId> = Vec::new();
    for element in &elements {
        let verdict = apply_fun_to(heap, interner, fun, *element, caller_env)?;
        let verdict = force_if_promise(heap, interner, verdict)?;
        let truthy = match heap.object(verdict) {
            Some(RObject::Logical(values)) => values.first().is_some_and(|v| *v == 1),
            Some(RObject::Integer(values)) => values.first().is_some_and(|v| *v != 0),
            Some(RObject::Real(values)) => values.first().is_some_and(|v| *v != 0.0),
            _ => false,
        };
        if truthy {
            kept.push(*element);
        }
    }
    // The result carries the input's shape exactly as GNU: atomic
    // vectors stay atomic, lists stay lists.
    match heap.object(operands[1]) {
        Some(RObject::List(_)) => Ok(heap.alloc(RObject::List(kept))),
        Some(RObject::Real(_)) => {
            let vals: Vec<f64> = kept
                .iter()
                .filter_map(|v| match heap.object(*v) {
                    Some(RObject::Real(r)) => r.first().copied(),
                    _ => None,
                })
                .collect();
            Ok(heap.alloc(RObject::Real(vals)))
        }
        Some(RObject::Integer(_)) => {
            let vals: Vec<i32> = kept
                .iter()
                .filter_map(|v| match heap.object(*v) {
                    Some(RObject::Integer(r)) => r.first().copied(),
                    _ => None,
                })
                .collect();
            Ok(heap.alloc(RObject::Integer(vals)))
        }
        _ => Ok(heap.alloc(RObject::List(kept))),
    }
}

/// Reduce(f, x, init, right, accumulate) — GNU's fold exactly:
/// left-to-right by default, init prepends, accumulate collects every
/// intermediate exactly as accumulate=TRUE.
pub fn reduce_primitive(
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
        &["f", "x", "init", "right", "accumulate"],
    )?;
    let fun = match slots[0] {
        Some(f) => f,
        None => {
            return Err(RSignal::Error(EvalError::Condition(
                "argument \"f\" is missing".to_string(),
            )));
        }
    };
    let elements = match slots[1] {
        Some(x) => sequence_elements(heap, x)?,
        None => Vec::new(),
    };
    let right = slots[3].is_some_and(|v| match heap.object(v) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            values.first().is_some_and(|x| *x != 0)
        }
        _ => false,
    });
    let accumulate = slots[4].is_some_and(|v| match heap.object(v) {
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            values.first().is_some_and(|x| *x != 0)
        }
        _ => false,
    });
    let mut seq: Vec<ValueId> = elements;
    if let Some(init) = slots[2] {
        if right {
            seq.push(init);
        } else {
            seq.insert(0, init);
        }
    }
    if right {
        seq.reverse();
    }
    if seq.is_empty() {
        return Ok(ValueId::NIL);
    }
    if seq.len() == 1 {
        return Ok(seq[0]);
    }
    let mut acc = seq[0];
    let mut collected: Vec<ValueId> = if accumulate { vec![acc] } else { Vec::new() };
    for element in &seq[1..] {
        acc = apply_fun_multi(heap, interner, fun, &[acc, *element], caller_env)?;
        acc = force_if_promise(heap, interner, acc)?;
        if accumulate {
            collected.push(acc);
        }
    }
    if accumulate {
        let mut out = collected;
        if right {
            out.reverse();
        }
        return Ok(heap.alloc(RObject::List(out)));
    }
    Ok(acc)
}

/// GNU's internal mapply measures object inputs through the length
/// primitive so internal generic dispatch remains observable. The value cell
/// itself is what do_mapply places in the one-argument pairlist.
fn mapply_input_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
    roots: &r_core::roots::RootFrame,
) -> Result<usize, RSignal> {
    let length_args = heap.alloc(RObject::Pairlist {
        car: value,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let length_value = roots.protect(length_primitive(heap, interner, length_args, caller_env)?);
    Ok(match heap.object(length_value) {
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            values.first().copied().unwrap_or(0).max(0) as usize
        }
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(0.0).max(0.0) as usize,
        _ => 0,
    })
}

/// Build `object[[index]]` as source syntax. mapply's GNU implementation
/// repeatedly evaluates these extraction expressions rather than expanding
/// every input before the first callback, so method side effects interleave
/// with FUN exactly and substitute() in an extraction method reads
/// `dots[[1L]]`.
fn bracket2_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
) -> ValueId {
    let bracket_sym = interner.intern_symbol("[[");
    let bracket = evaluation::name_sym_obj(heap, interner, bracket_sym);
    let index_cell = heap.alloc(RObject::Pairlist {
        car: index,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let call_args = heap.alloc(RObject::Pairlist {
        car: object,
        cdr: index_cell,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: bracket,
        cdr: call_args,
        tag: ValueId::NIL,
    })
}

/// mapply(f, ..., SIMPLIFY) — GNU's parallel map exactly: arguments
/// recycle to the longest, f applies positionally, and simplification
/// follows sapply's rule. USE.NAMES rides the first argument's names
/// in the full implementation; the core composition first.
pub fn mapply_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Manual positional walk — the trailing SIMPLIFY/USE.NAMES are
    // named-only exactly as GNU's signature.
    let roots = heap.eval.eval_roots.frame();
    let mut fun = None;
    let mut tags = Vec::new();
    let mut extra = Vec::new();
    let mut positional: Vec<ValueId> = Vec::new();
    let mut simplify = true;
    let mut use_names = true;
    let mut cursor = args;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = if tag == ValueId::NIL {
            String::new()
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            }
        };
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        roots.protect(value);
        match tag_name.as_str() {
            "SIMPLIFY" => {
                simplify = match heap.object(value) {
                    Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
                        values.first().is_some_and(|x| *x != 0)
                    }
                    _ => true,
                };
            }
            "USE.NAMES" => {
                use_names = match heap.object(value) {
                    Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
                        values.first().is_some_and(|x| *x != 0)
                    }
                    _ => true,
                };
            }
            "FUN" => {
                fun = Some(value);
            }
            "MoreArgs" if value != ValueId::NIL => {
                let Some(RObject::List(items)) = heap.object(value).cloned() else {
                    return Err(EvalError::TypeError("'MoreArgs' must be a list").into());
                };
                let names = get_attrib(heap, interner, value, "names")
                    .map(|n| string_vec(heap, interner, n))
                    .unwrap_or_default();
                for (i, item) in items.into_iter().enumerate() {
                    let tag = names
                        .get(i)
                        .filter(|n| !n.is_empty())
                        .map(|n| {
                            let s = interner.intern_symbol(n);
                            evaluation::name_sym_obj(heap, interner, s)
                        })
                        .unwrap_or(ValueId::NIL);
                    roots.protect(tag);
                    extra.push((item, tag));
                }
            }
            "MoreArgs" => {}
            _ => {
                positional.push(value);
                tags.push(tag);
            }
        }
        cursor = next;
    }
    let fun = match fun {
        Some(fun) => fun,
        None if !positional.is_empty() => {
            tags.remove(0);
            positional.remove(0)
        }
        _ => return Err(EvalError::TypeError("argument 'FUN' is missing").into()),
    };
    // GNU's mapply closure applies match.fun before entering its internal
    // parallel-map lattice.  Character callbacks therefore resolve through
    // the caller's enclosure chain here, skipping non-function bindings
    // exactly as findFun arranges; without this, the string itself became
    // the language head and the eventual application failed as a
    // non-function call.
    let fun = r_core::apply::resolve_apply_function(heap, interner, fun, caller_env)?;
    roots.protect(fun);
    if positional.is_empty() {
        return Ok(heap.alloc(RObject::List(Vec::new())));
    }
    // do_mapply runs inside base's mapply closure frame: dots is local to
    // that frame, while the base namespace (and then the caller-visible
    // search lattice through GNU's method lookup) remains the enclosure.
    // A small environment with the same shape lets the synthetic
    // dots[[j]][[i]] expressions carry GNU's substitution surface instead
    // of expanding every input before the first callback.
    let base_home = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .unwrap_or(caller_env);
    let mapply_env = roots.protect(r_core::env::new_environment(heap, base_home));
    let dots = roots.protect(heap.alloc(RObject::List(positional.clone())));
    let dots_sym = interner.intern_symbol("dots");
    let _ = r_core::env::define(heap, mapply_env, dots_sym, dots);
    let dots_expr = roots.protect(evaluation::name_sym_obj(heap, interner, dots_sym));

    let mut lengths = Vec::with_capacity(positional.len());
    let mut longest = 0usize;
    let mut zero = false;
    for value in &positional {
        let length = mapply_input_length(heap, interner, *value, mapply_env, &roots)?;
        lengths.push(length);
        zero |= length == 0;
        longest = longest.max(length);
        if zero && longest != 0 {
            return Ok(heap.alloc(RObject::List(Vec::new())));
        }
    }
    if longest == 0 || zero {
        return Ok(heap.alloc(RObject::List(Vec::new())));
    }

    let real_indices = longest > i32::MAX as usize;
    let mut counters = vec![0usize; positional.len()];
    let mut results = Vec::with_capacity(longest);
    for _ in 0..longest {
        for (counter, length) in counters.iter_mut().zip(&lengths) {
            *counter += 1;
            if *counter > *length {
                *counter = 1;
            }
        }

        let iteration_roots = heap.eval.eval_roots.frame();
        let mut cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(positional.len() + extra.len());
        let mut varying_promises = Vec::with_capacity(positional.len());
        for (position, (&counter, &tag)) in counters.iter().zip(&tags).enumerate() {
            let varying_index = heap.alloc(RObject::Integer(vec![position as i32 + 1]));
            let element_index = if real_indices {
                heap.alloc(RObject::Real(vec![counter as f64]))
            } else {
                heap.alloc(RObject::Integer(vec![counter as i32]))
            };
            let varying = bracket2_call(heap, interner, dots_expr, varying_index);
            let element = bracket2_call(heap, interner, varying, element_index);
            let promise = r_core::eval::new_promise(heap, element, mapply_env);
            iteration_roots.protect(promise);
            varying_promises.push(promise);
            cells.push((promise, tag));
        }
        cells.extend(extra.iter().copied());

        let mut call_args = ValueId::NIL;
        for (car, tag) in cells.iter().rev() {
            call_args = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: call_args,
                tag: *tag,
            });
        }
        iteration_roots.protect(call_args);
        let call = heap.alloc(RObject::Language {
            car: fun,
            cdr: call_args,
            tag: ValueId::NIL,
        });
        iteration_roots.protect(call);

        // R_forceAndCall forces exactly the varying arguments before the
        // closure activation. The promise cells then ride into the closure
        // unchanged, so extraction happens once and substitute() still sees
        // the dots[[j]][[i]] source expression.
        for promise in &varying_promises {
            force_if_promise(heap, interner, *promise)?;
        }
        let applied = eval(heap, interner, call, mapply_env)?;
        let value = force_if_promise(heap, interner, applied)?;
        roots.protect(value);
        results.push(value);
    }
    if lengths
        .iter()
        .zip(&counters)
        .any(|(length, counter)| counter != length)
    {
        signal_warning_with_call(
            heap,
            interner,
            "longer argument not a multiple of length of shorter",
            mapply_env,
            heap.eval.primitive_call,
        )?;
    }
    let result_count = results.len();
    let result = if simplify {
        simplify_sapply(heap, interner, results)?
    } else {
        heap.alloc(RObject::List(results))
    };
    if !use_names {
        return Ok(result);
    }
    // Naming applies after simplification and therefore preserves the
    // atomic vector or matrix produced by uniform results.
    let source = positional[0];
    let names = get_attrib(heap, interner, source, "names").or_else(|| {
        if matches!(heap.object(source), Some(RObject::String(values)) if values.len() == result_count) {
            Some(source)
        } else {
            None
        }
    });
    let Some(names) = names.filter(|&names| vector_length(heap, names) == Some(result_count))
    else {
        return Ok(result);
    };
    roots.protect(result);
    if get_attrib(heap, interner, result, "dim").is_some() {
        let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, names]));
        return copy_with_attrib(heap, interner, result, "dimnames", dimnames)
            .map_err(RSignal::from);
    }
    copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
}

/// Map(f, ...) — GNU's mapply without simplification exactly: the
/// list-shaped answer every time.
pub fn map_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Compose over mapply's machinery by evaluating mapply with
    // SIMPLIFY=FALSE — rewrapping the argument chain with the two extra
    // tagged nodes exactly as GNU's Map definition does in R code.
    let mut chain = args;
    let mut nodes: Vec<(ValueId, ValueId)> = Vec::new();
    for _ in 0..100_000 {
        if chain == ValueId::NIL {
            break;
        }
        match heap.object(chain) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                nodes.push((*car, *tag));
                chain = *cdr;
            }
            _ => break,
        }
    }
    let false_val = heap.alloc(RObject::Logical(vec![0]));
    let simplify_tag = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("SIMPLIFY"),
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    nodes.push((false_val, simplify_tag));
    let mut rebuilt = ValueId::NIL;
    for (car, tag) in nodes.into_iter().rev() {
        rebuilt = heap.alloc(RObject::Pairlist {
            car,
            cdr: rebuilt,
            tag,
        });
    }
    mapply_primitive(heap, interner, rebuilt, caller_env)
}

/// Negate(f) — GNU's function-transformer exactly: a closure whose body
/// negates f's answer, preserving formals.
pub fn negate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let fun = operands[0];
    let (formals, env) = match heap.object(fun) {
        Some(RObject::Closure { formals, env, .. }) => (*formals, *env),
        _ => {
            // Primitive negation: a variadic closure forwarding dots.
            (ValueId::NIL, caller_env)
        }
    };
    // The negating closure: function(...) -f(...) shape is beyond the
    // evaluator's closure-construction slice for variadic forwarding;
    // fixed-formals closures construct exactly.
    if formals == ValueId::NIL {
        return Err(RSignal::Error(EvalError::Condition(
            "Negate over primitives is outside the closure-construction slice".to_string(),
        )));
    }
    // Build the body as a language object: `-`(f(arg1, arg2, ...)) over
    // the formals' own symbols exactly as GNU's Negate definitions.
    let inner_call = negation_body(heap, interner, fun, formals);
    Ok(heap.alloc(RObject::Closure {
        formals,
        body: inner_call,
        env,
    }))
}

/// Construct the `-`(f(x, y, ...)) call over a formals chain — every
/// argument forwarded by its own symbol exactly as GNU Negate's body.
/// Calls are pairlist chains here exactly as GNU's LANGSXP shape.
pub fn negation_body(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    formals: ValueId,
) -> ValueId {
    let mut nodes: Vec<(ValueId, ValueId)> = vec![(fun, ValueId::NIL)];
    let mut cursor = formals;
    for _ in 0..10_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (tag, cdr) = match heap.object(cursor) {
            Some(RObject::Pairlist { tag, cdr, .. }) => (*tag, *cdr),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag).cloned() {
            let sym = heap.alloc(RObject::Symbol {
                name,
                value: ValueId::UNBOUND,
                internal: ValueId::UNBOUND,
            });
            nodes.push((sym, tag));
        }
        cursor = cdr;
    }
    let mut inner = ValueId::NIL;
    for (car, tag) in nodes.into_iter().rev() {
        inner = heap.alloc(RObject::Pairlist {
            car,
            cdr: inner,
            tag,
        });
    }
    let minus_sym = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("!"),
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: inner,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Pairlist {
        car: minus_sym,
        cdr: arg_node,
        tag: ValueId::NIL,
    })
}

/// The asplit mechanics: result positions walk the margin subspace
/// column-major, slices walk the complement subspace column-major —
/// both dim-attributed exactly as GNU.
pub fn asplit_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    dims: &[usize],
    margin: &[usize],
) -> EvalResult {
    let n = dims.len();
    let in_margin = |d: usize| margin.contains(&(d + 1));
    let slice_dim_indices: Vec<usize> = (0..n).filter(|d| !in_margin(*d)).collect();
    let margin_dim_indices: Vec<usize> = (0..n).filter(|d| in_margin(*d)).collect();
    let result_dims: Vec<usize> = margin_dim_indices.iter().map(|d| dims[*d]).collect();
    let slice_dims: Vec<usize> = slice_dim_indices.iter().map(|d| dims[*d]).collect();
    let result_len: usize = result_dims.iter().product();
    let slice_len: usize = slice_dims.iter().product();
    let mut in_strides = vec![1usize; n];
    for k in 1..n {
        in_strides[k] = in_strides[k - 1] * dims[k - 1];
    }
    // Precompute per-result-position input index vectors for one slice.
    let mut slices: Vec<ValueId> = Vec::with_capacity(result_len);
    for result_pos in 0..result_len {
        // Margin coordinate tuple column-major over result dims.
        let mut coords = vec![0usize; n];
        let mut rem = result_pos;
        for (seq, d) in margin_dim_indices.iter().enumerate() {
            let dim_size = result_dims[seq];
            coords[*d] = rem % dim_size.max(1);
            rem /= dim_size.max(1);
        }
        // Slice iteration: column-major over the complement subspace.
        let mut indices = Vec::with_capacity(slice_len);
        for slice_pos in 0..slice_len {
            let mut sub = slice_pos;
            let mut coord = coords.clone();
            for (seq, d) in slice_dim_indices.iter().enumerate() {
                let dim_size = slice_dims[seq];
                coord[*d] = sub % dim_size.max(1);
                sub /= dim_size.max(1);
            }
            let mut linear = 0usize;
            for k in 0..n {
                linear += coord[k] * in_strides[k];
            }
            indices.push(linear);
        }
        macro_rules! slice_of {
            ($v:expr, $variant:ident) => {{
                let out: Vec<_> = indices.iter().filter_map(|i| $v.get(*i).copied()).collect();
                heap.alloc(RObject::$variant(out))
            }};
        }
        let slice = match heap.object(value) {
            Some(RObject::Integer(v)) => slice_of!(v, Integer),
            Some(RObject::Real(v)) => slice_of!(v, Real),
            Some(RObject::Logical(v)) => slice_of!(v, Logical),
            Some(RObject::String(v)) => slice_of!(v, String),
            Some(RObject::Complex(v)) => slice_of!(v, Complex),
            _ => return Err(EvalError::TypeError("asplit requires a vector").into()),
        };
        // Slice dim attribute: the complement dimensions exactly as GNU —
        // dropped only when the complement is empty.
        let slice = if !slice_dims.is_empty() {
            let dim_obj = heap.alloc(RObject::Integer(
                slice_dims.iter().map(|d| *d as i32).collect(),
            ));
            copy_with_attrib(heap, interner, slice, "dim", dim_obj).map_err(RSignal::from)?
        } else {
            slice
        };
        slices.push(slice);
    }
    let result = heap.alloc(RObject::List(slices));
    let dim_obj = heap.alloc(RObject::Integer(
        result_dims.iter().map(|d| *d as i32).collect(),
    ));
    copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
}

pub(super) fn apply_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Margin application over a 2D matrix exactly as GNU's core
    // semantics: margin 1 iterates rows, margin 2 columns, each
    // slice passed through FUN column-major.
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let roots = heap.eval.eval_roots.frame();
    let mut extras = Vec::new();
    let mut fun_expr = ValueId::NIL;
    let mut cursor = args;
    let mut i = 0;
    while let Some((expr, rest, tag)) = pairlist_parts(heap, cursor) {
        if i == 2 {
            fun_expr = expr;
        } else if i >= 3 {
            let promise = r_core::eval::new_promise(heap, expr, caller_env);
            roots.protect(promise);
            extras.push((promise, tag));
        }
        cursor = rest;
        i += 1;
    }
    // GNU's apply() runs FUN <- match.fun(FUN): if the evaluated argument is
    // not callable (e.g. a local variable named `diff = TRUE` shadowing
    // `base::diff` in summaryRprof), substitute the caller expression and
    // resolve the symbol with mode = "function".
    let fun = match heap.object(operands[2]) {
        Some(RObject::Closure { .. } | RObject::Primitive(_)) => operands[2],
        Some(RObject::String(names)) if names.len() == 1 => {
            r_core::apply::resolve_apply_function(heap, interner, operands[2], caller_env)?
        }
        Some(RObject::Symbol { name, .. }) => {
            let text = interner.symbol_name(*name).to_owned();
            let s = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
            r_core::apply::resolve_apply_function(heap, interner, s, caller_env)?
        }
        _ => {
            if let Some(RObject::Symbol { name, .. }) = heap.object(fun_expr) {
                let text = interner.symbol_name(*name).to_owned();
                let s = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
                r_core::apply::resolve_apply_function(heap, interner, s, caller_env)?
            } else {
                operands[2]
            }
        }
    };
    roots.protect(fun);
    // GNU's object coercion exactly at the apply boundary: a
    // data.frame is dimensioned through its implicit row/column
    // shape, then crosses as.matrix before the slicing lattice
    // reads dimensions. The input list self-evaluates inside the
    // coercion primitive, so the one-cell call carries the already
    // evaluated frame without re-reading a caller symbol.
    let mut x = operands[0];
    if data_frame_shape(heap, interner, x).is_some() {
        let coercion_args = heap.alloc(RObject::Pairlist {
            car: x,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        x = as_matrix_primitive(heap, interner, coercion_args, caller_env)?;
    }
    let dims: Vec<usize> = match get_attrib(heap, interner, x, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if dims.is_empty() {
        return Err(EvalError::TypeError("apply requires a matrix").into());
    }
    let margin = first_real(heap, operands[1])? as usize;
    if margin < 1 || margin > dims.len() {
        return Err(EvalError::TypeError("apply requires a matrix").into());
    }
    let count = dims[margin - 1];
    let dimnames = get_attrib(heap, interner, x, "dimnames")
        .and_then(|id| match heap.object(id) {
            Some(RObject::List(names)) => Some(names.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let dimension_names = |axis: usize| dimnames.get(axis).copied().unwrap_or(ValueId::NIL);
    let margin_names = dimension_names(margin - 1);
    let slice_names: Vec<_> = (0..dims.len())
        .filter(|&axis| axis != margin - 1)
        .map(dimension_names)
        .collect();
    // GNU's n-dimensional slicing exactly: the margin coordinate
    // fixes at each index, the remaining coordinates sweeping in
    // column-major order — the slice carries the remaining dims
    // exactly when more than one survives.
    let strides: Vec<usize> = {
        let mut st = Vec::with_capacity(dims.len());
        let mut acc = 1usize;
        for d in &dims {
            st.push(acc);
            acc *= d;
        }
        st
    };
    let slice_dims: Vec<usize> = dims
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != margin - 1)
        .map(|(_, d)| *d)
        .collect();
    let slice_len: usize = slice_dims.iter().product();
    let mut results = Vec::new();
    for idx in 0..count {
        // Sweep the remaining coordinates column-major, gathering
        // each element into the slice's storage type.
        let mut positions = Vec::with_capacity(slice_len);
        let mut coords = vec![0usize; dims.len()];
        coords[margin - 1] = idx;
        for _ in 0..slice_len {
            positions.push(
                coords
                    .iter()
                    .zip(&strides)
                    .map(|(c, stride)| c * stride)
                    .sum(),
            );
            for k in 0..dims.len() {
                if k == margin - 1 {
                    continue;
                }
                coords[k] += 1;
                if coords[k] < dims[k] {
                    break;
                }
                coords[k] = 0;
            }
        }
        let slice = if matches!(
            heap.object(x),
            Some(
                RObject::Logical(_)
                    | RObject::Integer(_)
                    | RObject::Real(_)
                    | RObject::Complex(_)
                    | RObject::String(_)
            )
        ) {
            extract_elements(heap, interner, x, &positions)?
        } else if positions.is_empty() {
            heap.alloc(RObject::Logical(Vec::new()))
        } else {
            let elements = positions
                .iter()
                .map(|&position| {
                    extract_elements(heap, interner, x, &[position]).unwrap_or(ValueId::NIL)
                })
                .collect();
            unify_slice_elements(heap, interner, elements)
        };
        let slice = if slice_dims.len() > 1 {
            let dim_obj = heap.alloc(RObject::Integer(
                slice_dims.iter().map(|d| *d as i32).collect(),
            ));
            let array = copy_with_attrib(heap, interner, slice, "dim", dim_obj)?;
            if slice_names.iter().any(|&name| name != ValueId::NIL) {
                let names = heap.alloc(RObject::List(slice_names.clone()));
                copy_with_attrib(heap, interner, array, "dimnames", names)?
            } else {
                array
            }
        } else if let [name] = slice_names.as_slice()
            && *name != ValueId::NIL
        {
            copy_with_attrib(heap, interner, slice, "names", *name)?
        } else {
            slice
        };
        let applied = apply_fun_to_extra(heap, interner, fun, slice, &extras, caller_env)?;
        roots.protect(applied);
        results.push(applied);
    }
    // GNU's empty lattice exactly: a zero-length margin evaluates
    // FUN once on the prototype empty slice — the NULL answer
    // giving NULL, scalar typed answers giving the length-zero
    // typed vector exactly as the X2FUN arrangement arranges;
    // an all-NULL sweep answers NULL likewise.
    if results.is_empty() {
        let proto = match heap.object(x) {
            Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
            Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(Vec::new())),
            Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
            Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
            _ => heap.alloc(RObject::Real(Vec::new())),
        };
        let probe = apply_fun_to_extra(heap, interner, fun, proto, &extras, caller_env)?;
        if probe == ValueId::NIL {
            return Ok(ValueId::NIL);
        }
        return Ok(match heap.object(probe) {
            Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
            Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(Vec::new())),
            Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
            Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
            Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
            _ => ValueId::NIL,
        });
    }
    if results.iter().all(|r| *r == ValueId::NIL) {
        return Ok(ValueId::NIL);
    }
    let first_names = get_attrib(heap, interner, results[0], "names");
    let common_names = first_names
        .filter(|&names| {
            results[1..].iter().all(|&value| {
                let other = get_attrib(heap, interner, value, "names");
                other == Some(names)
                    || matches!(
                        (heap.object(names), other.and_then(|id| heap.object(id))),
                        (Some(RObject::String(a)), Some(RObject::String(b))) if a == b
                    )
            })
        })
        .unwrap_or(ValueId::NIL);
    let answer = simplify_sapply(heap, interner, results)?;
    if get_attrib(heap, interner, answer, "dim").is_some() {
        if common_names != ValueId::NIL || margin_names != ValueId::NIL {
            let names = heap.alloc(RObject::List(vec![common_names, margin_names]));
            return Ok(copy_with_attrib(heap, interner, answer, "dimnames", names)?);
        }
    } else if margin_names != ValueId::NIL && vector_length(heap, answer) == Some(count) {
        return Ok(copy_with_attrib(
            heap,
            interner,
            answer,
            "names",
            margin_names,
        )?);
    }
    Ok(answer)
}

pub(super) fn ave_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Group means projected back onto the elements exactly as
    // GNU's default FUN — groupers recycle to x's length, NA
    // poisons its whole group, output always double.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands[0];
    let x_len = vector_length(heap, x).unwrap_or(0);
    let values = reals_of_value(heap, x).map_err(RSignal::from)?;
    let mut groupers: Vec<ValueId> = Vec::new();
    let mut fun_value = ValueId::NIL;
    let mut cursor = args;
    let mut position = 0usize;
    for _ in 0..1000 {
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
        position += 1;
        if tag_name.as_deref() == Some("FUN") {
            let v = eval(heap, interner, car, caller_env)?;
            fun_value = force_if_promise(heap, interner, v)?;
        } else if position > 1 && tag_name.is_none() {
            let v = eval(heap, interner, car, caller_env)?;
            groupers.push(force_if_promise(heap, interner, v)?);
        }
        cursor = next;
    }
    // GNU's FUN lattice exactly — a non-default function applying
    // per group through the call arrangement exactly as ave
    // arranges, integer results preserving exactly as the
    // replacement lattice arranges.
    if fun_value != ValueId::NIL {
        let keys_for_fun: Vec<String> = (0..x_len)
            .map(|i| {
                groupers
                    .iter()
                    .map(|g| {
                        let glen = vector_length(heap, *g).unwrap_or(1).max(1);
                        element_text(heap, interner, *g, i % glen)
                    })
                    .collect::<Vec<_>>()
                    .join("\x01")
            })
            .collect();
        let mut unique_keys: Vec<String> = Vec::new();
        for k in &keys_for_fun {
            if !unique_keys.contains(k) {
                unique_keys.push(k.clone());
            }
        }
        let x_is_int = matches!(heap.object(x), Some(RObject::Integer(_)));
        let mut out_int: Vec<i32> = vec![0; x_len];
        let mut out_real: Vec<f64> = vec![0.0; x_len];
        let mut all_int = x_is_int;
        for key in &unique_keys {
            let idxs: Vec<usize> = keys_for_fun
                .iter()
                .enumerate()
                .filter(|(_, k)| *k == key)
                .map(|(i, _)| i)
                .collect();
            // The group vector reconstructs in x's own type exactly
            // as the split arrangement arranges.
            let group_vals: Vec<f64> = idxs
                .iter()
                .map(|i| values.get(*i).copied().unwrap_or(f64::NAN))
                .collect();
            let group_obj = if x_is_int {
                heap.alloc(RObject::Integer(
                    group_vals.iter().map(|v| *v as i32).collect(),
                ))
            } else {
                heap.alloc(RObject::Real(group_vals))
            };
            // The nested call arrangement exactly — FUN applying
            // through eval's own dispatch exactly as a direct call.
            let arg_node = heap.alloc(RObject::Pairlist {
                car: group_obj,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: fun_value,
                cdr: arg_node,
                tag: ValueId::NIL,
            });
            let applied = eval(heap, interner, call, caller_env)?;
            let applied = force_if_promise(heap, interner, applied)?;
            match heap.object(applied) {
                // GNU's recycling lattice exactly — the FUN result
                // projecting across the group through modular
                // indexing exactly as the replacement arrangement.
                Some(RObject::Integer(iv)) => {
                    let n = iv.len().max(1);
                    for (pos, i) in idxs.iter().enumerate() {
                        out_int[*i] = iv
                            .get(pos % n)
                            .copied()
                            .unwrap_or(r_core::object::NA_INTEGER);
                        out_real[*i] = out_int[*i] as f64;
                    }
                }
                Some(RObject::Real(rv)) => {
                    all_int = false;
                    let n = rv.len().max(1);
                    for (pos, i) in idxs.iter().enumerate() {
                        out_real[*i] = rv.get(pos % n).copied().unwrap_or(f64::NAN);
                    }
                }
                _ => {
                    all_int = false;
                    let rv = reals_of_value(heap, applied).unwrap_or_default();
                    let n = rv.len().max(1);
                    for (pos, i) in idxs.iter().enumerate() {
                        out_real[*i] = rv.get(pos % n).copied().unwrap_or(f64::NAN);
                    }
                }
            }
        }
        if all_int {
            return Ok(heap.alloc(RObject::Integer(out_int)));
        }
        return Ok(heap.alloc(RObject::Real(out_real)));
    }
    let keys: Vec<String> = (0..x_len)
        .map(|i| {
            groupers
                .iter()
                .map(|g| {
                    let glen = vector_length(heap, *g).unwrap_or(1).max(1);
                    element_text(heap, interner, *g, i % glen)
                })
                .collect::<Vec<_>>()
                .join("\x01")
        })
        .collect();
    // Per-group sums and counts; NA poisoning exactly as mean
    // without na.rm.
    let mut sums: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut poisoned: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    for (i, key) in keys.iter().enumerate() {
        let v = values.get(i).copied().unwrap_or(f64::NAN);
        *counts.entry(key.clone()).or_insert(0) += 1;
        if v.is_nan() {
            poisoned.insert(key.clone(), true);
        } else {
            *sums.entry(key.clone()).or_insert(0.0) += v;
        }
    }
    let out: Vec<f64> = keys
        .iter()
        .map(|key| {
            if poisoned.get(key).copied().unwrap_or(false) {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                let sum = sums.get(key).copied().unwrap_or(0.0);
                let count = counts.get(key).copied().unwrap_or(1) as f64;
                sum / count
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

fn by_call_object(heap: &mut Heap, interner: &mut SymbolInterner, raw: &[ValueId]) -> ValueId {
    let symbol = |heap: &mut Heap, interner: &mut SymbolInterner, text: &str| {
        let sym = interner.intern_symbol(text);
        evaluation::name_sym_obj(heap, interner, sym)
    };
    let head = symbol(heap, interner, "by.data.frame");
    let fun_tag = symbol(heap, interner, "FUN");
    let indices_tag = symbol(heap, interner, "INDICES");
    let data_tag = symbol(heap, interner, "data");
    let fun_node = heap.alloc(RObject::Pairlist {
        car: raw.get(2).copied().unwrap_or(ValueId::MISSING),
        cdr: ValueId::NIL,
        tag: fun_tag,
    });
    let indices_node = heap.alloc(RObject::Pairlist {
        car: raw.get(1).copied().unwrap_or(ValueId::MISSING),
        cdr: fun_node,
        tag: indices_tag,
    });
    let data_node = heap.alloc(RObject::Pairlist {
        car: raw.first().copied().unwrap_or(ValueId::MISSING),
        cdr: indices_node,
        tag: data_tag,
    });
    heap.alloc(RObject::Language {
        car: head,
        cdr: data_node,
        tag: ValueId::NIL,
    })
}

/// by.data.frame's native arrangement for the scalar-FUN lattice: row
/// numbers are grouped by the index columns, every group evaluates FUN on
/// `data[rows, , drop = FALSE]`, and the scalar summaries form the dim /
/// dimnames / call / class structure GNU's tapply-backed method returns.
fn by_data_frame_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() < 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    let data_evaluated = eval(heap, interner, raw[0], caller_env)?;
    let data = force_if_promise(heap, interner, data_evaluated)?;
    let indices_evaluated = eval(heap, interner, raw[1], caller_env)?;
    let indices = force_if_promise(heap, interner, indices_evaluated)?;
    let fun_evaluated = eval(heap, interner, raw[2], caller_env)?;
    let fun = force_if_promise(heap, interner, fun_evaluated)?;

    let (index_cols, mut index_names): (Vec<ValueId>, Vec<String>) = match heap.object(indices) {
        // GNU's is.list() test is the whole lattice here: a data frame
        // index such as a["ppg.id"] contributes its columns as the index
        // vectors rather than acting as one opaque column object.
        Some(RObject::List(items)) => {
            let names = get_attrib(heap, interner, indices, "names")
                .map(|id| string_vec(heap, interner, id))
                .unwrap_or_default();
            (items.clone(), names)
        }
        _ => {
            let name = r_core::print::deparse(heap, interner, raw[1]);
            (vec![indices], vec![name])
        }
    };
    if index_names.len() < index_cols.len() {
        index_names.resize(index_cols.len(), String::new());
    }

    let (nrow, _) = data_frame_shape(heap, interner, data).unwrap_or((0, 0));
    let mut col_levels: Vec<Vec<String>> = Vec::new();
    let mut col_texts: Vec<Vec<String>> = Vec::new();
    for col in &index_cols {
        let levels_attr =
            get_attrib(heap, interner, *col, "levels").map(|id| string_vec(heap, interner, id));
        let is_factor =
            levels_attr.is_some() && matches!(heap.object(*col), Some(RObject::Integer(_)));
        let (levels, texts) = if is_factor {
            let levels = levels_attr.unwrap_or_default();
            let texts = match heap.object(*col) {
                Some(RObject::Integer(codes)) => codes
                    .iter()
                    .map(|&code| {
                        if code == r_core::object::NA_INTEGER {
                            "\0NA".to_string()
                        } else {
                            levels.get((code - 1) as usize).cloned().unwrap_or_default()
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            (levels, texts)
        } else if matches!(heap.object(*col), Some(RObject::String(_))) {
            let texts = string_vec(heap, interner, *col);
            let mut levels = texts.clone();
            levels.retain(|text| text != "\0NA");
            levels.sort();
            levels.dedup();
            (levels, texts)
        } else {
            let texts: Vec<String> = (0..vector_length(heap, *col).unwrap_or(0))
                .map(|i| element_text(heap, interner, *col, i))
                .collect();
            let mut levels = texts.clone();
            levels.retain(|text| text != "\0NA");
            levels.sort();
            levels.dedup();
            (levels, texts)
        };
        col_levels.push(levels);
        col_texts.push(texts);
    }

    let dims: Vec<usize> = col_levels.iter().map(Vec::len).collect();
    let total: usize = dims.iter().product();
    // GNU's arrangement exactly as by.data.frame's structure(tapply(...))
    // arranges — every cell stores the full FUN result, simplification
    // to a typed array happening only when every participating cell is
    // a scalar atomic of one kind exactly as tapply's simplify lattice
    // arranges. Empty combinations carry NULL in the list lattice and
    // NA in the simplified lattice.
    let mut cells: Vec<ValueId> = Vec::with_capacity(total);
    for flat in 0..total {
        let mut rem = flat;
        let mut combo: Vec<usize> = Vec::with_capacity(dims.len());
        for &dim in &dims {
            combo.push(rem % dim.max(1));
            rem /= dim.max(1);
        }
        let positions: Vec<usize> = (0..nrow)
            .filter(|&row| {
                col_texts.iter().enumerate().all(|(margin, texts)| {
                    texts
                        .get(row)
                        .map(|text| text == &col_levels[margin][combo[margin]])
                        .unwrap_or(false)
                })
            })
            .collect();
        if positions.is_empty() {
            cells.push(ValueId::NIL);
            continue;
        }
        let row_index = heap.alloc(RObject::Integer(
            positions.iter().map(|row| *row as i32 + 1).collect(),
        ));
        let keep_frame = heap.alloc(RObject::Logical(vec![0]));
        let subset = data_frame_matrix_subset(
            heap,
            interner,
            data,
            vec![data, row_index, ValueId::MISSING, keep_frame],
            caller_env,
        )?;
        let applied = apply_fun_to(heap, interner, fun, subset, caller_env)?;
        cells.push(applied);
    }

    // The simplification lattice exactly as tapply arranges — every
    // non-NULL cell scalar atomic and homogeneous collapses to the
    // typed array, empty positions answering NA in the cell type.
    #[derive(Clone, Copy, PartialEq)]
    enum CellKind {
        Logical,
        Integer,
        Real,
    }
    let mut kind: Option<CellKind> = None;
    let mut simplifies = total > 0;
    for &cell in &cells {
        if cell == ValueId::NIL {
            continue;
        }
        let cell_kind = match heap.object(cell) {
            Some(RObject::Logical(v)) if v.len() == 1 => CellKind::Logical,
            Some(RObject::Integer(v)) if v.len() == 1 => CellKind::Integer,
            Some(RObject::Real(v)) if v.len() == 1 => CellKind::Real,
            _ => {
                simplifies = false;
                break;
            }
        };
        kind = Some(match kind {
            None => cell_kind,
            Some(prev) if prev == cell_kind => prev,
            Some(_) => {
                simplifies = false;
                break;
            }
        });
    }
    let values = if total == 0 {
        // tapply's empty-array initializer is logical in GNU: no level
        // combinations exist at all, so no FUN result ever participates
        // in the type lattice.
        heap.alloc(RObject::Logical(Vec::new()))
    } else if simplifies && kind.is_some() {
        let na_int = r_core::object::NA_INTEGER;
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        match kind.unwrap() {
            CellKind::Logical => heap.alloc(RObject::Logical(
                cells
                    .iter()
                    .map(|&c| match heap.object(c) {
                        Some(RObject::Logical(v)) => v[0],
                        _ => na_int,
                    })
                    .collect(),
            )),
            CellKind::Integer => heap.alloc(RObject::Integer(
                cells
                    .iter()
                    .map(|&c| match heap.object(c) {
                        Some(RObject::Integer(v)) => v[0],
                        _ => na_int,
                    })
                    .collect(),
            )),
            CellKind::Real => heap.alloc(RObject::Real(
                cells
                    .iter()
                    .map(|&c| match heap.object(c) {
                        Some(RObject::Real(v)) => v[0],
                        _ => na_real,
                    })
                    .collect(),
            )),
        }
    } else {
        heap.alloc(RObject::List(cells.clone()))
    };
    let dim_obj = heap.alloc(RObject::Integer(
        dims.iter().map(|dim| *dim as i32).collect(),
    ));
    let mut result =
        copy_with_attrib(heap, interner, values, "dim", dim_obj).map_err(RSignal::from)?;

    let dimname_entries: Vec<ValueId> = col_levels
        .iter()
        .map(|levels| {
            // GNU array() normalizes a zero-length dimname vector on a
            // zero-width margin to NULL rather than character(0).
            if levels.is_empty() {
                ValueId::NIL
            } else {
                let interned: Vec<r_core::intern::InternedStr> = levels
                    .iter()
                    .map(|level| interner.intern_string(level))
                    .collect();
                heap.alloc(RObject::String(interned))
            }
        })
        .collect();
    let dimnames = heap.alloc(RObject::List(dimname_entries));
    let dimnames = if !index_names.is_empty() {
        let interned: Vec<r_core::intern::InternedStr> = index_names
            .iter()
            .map(|name| interner.intern_string(name))
            .collect();
        let names_obj = heap.alloc(RObject::String(interned));
        copy_with_attrib(heap, interner, dimnames, "names", names_obj).map_err(RSignal::from)?
    } else {
        dimnames
    };
    result =
        copy_with_attrib(heap, interner, result, "dimnames", dimnames).map_err(RSignal::from)?;
    let call = by_call_object(heap, interner, &raw);
    result = copy_with_attrib(heap, interner, result, "call", call).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("by")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn by_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Data frames take GNU's by.data.frame path: row subsets evaluate
    // FUN rather than the frame columns feeding tapply as one flat list.
    if let Some(first) = raw_args(heap, args).first().copied() {
        let evaluated = eval(heap, interner, first, caller_env)?;
        let data = force_if_promise(heap, interner, evaluated)?;
        if data_frame_shape(heap, interner, data).is_some() {
            return by_data_frame_builtin(heap, interner, args, caller_env);
        }
    }
    // GNU's by over atomic data IS tapply plus the "by" class — the
    // dim/dimnames shape tapply already produces carries over.
    let applied = call_primitive_inner(heap, interner, TAPPLY, args, caller_env)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("by")]));
    copy_with_attrib(heap, interner, applied, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn tapply_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU tapply: the index is a vector or a list of vectors; each
    // contributes a dimension whose levels come from factor levels
    // or sorted-unique values. The result is an array filled
    // column-major over the level combinations; empty combinations
    // yield NA exactly as the oracle documents.
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let x = operands[0];
    let index = operands[1];
    let fun = operands[2];
    // GNU's ... forwarding exactly — every argument past FUN rides into
    // each group application as a lazy promise exactly as the apply
    // family arranges, tags preserved for the formal matching.
    let mut extras: Vec<(ValueId, ValueId)> = Vec::new();
    {
        let mut cursor = args;
        let mut position = 0usize;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            position += 1;
            if position > 3 {
                let lazy = r_core::eval::new_promise(heap, car, caller_env);
                extras.push((lazy, tag));
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
    }
    let (index_cols, index_names): (Vec<ValueId>, Vec<String>) = match heap.object(index) {
        Some(RObject::List(items)) => {
            let names = match get_attrib(heap, interner, index, "names") {
                Some(id) => string_vec(heap, interner, id),
                None => Vec::new(),
            };
            (items.clone(), names)
        }
        _ => (vec![index], Vec::new()),
    };
    // Per-column levels and per-row level text.
    let mut col_levels: Vec<Vec<String>> = Vec::new();
    let mut col_texts: Vec<Vec<String>> = Vec::new();
    for col in &index_cols {
        let has_levels = get_attrib(heap, interner, *col, "levels").is_some();
        let mut numeric_texts: Option<Vec<String>> = None;
        let levels: Vec<String> = match get_attrib(heap, interner, *col, "levels") {
            Some(id) => string_vec(heap, interner, id),
            None => match heap.object(*col) {
                // GNU coerces a non-factor index through the factor
                // lattice: numeric values contribute sorted unique
                // numeric levels, not character-sorted labels. This is
                // load-bearing for regularize.values' match(x,x) index.
                Some(RObject::Integer(codes)) => {
                    let mut vals: Vec<i32> = codes
                        .iter()
                        .copied()
                        .filter(|&v| v != r_core::object::NA_INTEGER)
                        .collect();
                    vals.sort_unstable();
                    vals.dedup();
                    numeric_texts = Some(
                        codes
                            .iter()
                            .map(|&v| {
                                if v == r_core::object::NA_INTEGER {
                                    "\0NA".to_string()
                                } else {
                                    v.to_string()
                                }
                            })
                            .collect(),
                    );
                    vals.iter().map(ToString::to_string).collect()
                }
                Some(RObject::Real(values)) => {
                    let mut vals: Vec<f64> =
                        values.iter().copied().filter(|v| !v.is_nan()).collect();
                    vals.sort_by(f64::total_cmp);
                    vals.dedup_by(|a, b| a.to_bits() == b.to_bits());
                    numeric_texts = Some(
                        values
                            .iter()
                            .map(|v| {
                                if v.is_nan() {
                                    "\0NA".to_string()
                                } else {
                                    v.to_string()
                                }
                            })
                            .collect(),
                    );
                    vals.iter().map(|v| v.to_string()).collect()
                }
                _ => {
                    let mut vals = string_vec(heap, interner, *col);
                    vals.retain(|s| s != "\0NA");
                    vals.sort();
                    vals.dedup();
                    vals
                }
            },
        };
        let is_factor = matches!(heap.object(*col), Some(RObject::Integer(_))) && has_levels;
        let texts: Vec<String> = if is_factor {
            match heap.object(*col) {
                Some(RObject::Integer(codes)) => codes
                    .iter()
                    .map(|&c| {
                        if c == r_core::object::NA_INTEGER {
                            "\0NA".to_string()
                        } else {
                            levels.get((c - 1) as usize).cloned().unwrap_or_default()
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            }
        } else if let Some(texts) = numeric_texts {
            texts
        } else {
            string_vec(heap, interner, *col)
        };
        col_levels.push(levels);
        col_texts.push(texts);
    }
    let x_len = vector_length(heap, x).unwrap_or(0);
    let dims: Vec<usize> = col_levels.iter().map(|l| l.len()).collect();
    let total: usize = dims.iter().product();
    let mut cell_results: Vec<Option<ValueId>> = vec![None; total];
    for (flat, cell_result) in cell_results.iter_mut().enumerate() {
        // Decode the flat index column-major: first dimension fastest.
        let mut rem = flat;
        let mut combo: Vec<usize> = Vec::with_capacity(dims.len());
        for &d in &dims {
            combo.push(rem % d.max(1));
            rem /= d.max(1);
        }
        let positions: Vec<usize> = (0..x_len)
            .filter(|&row| {
                col_texts.iter().enumerate().all(|(j, texts)| {
                    texts
                        .get(row)
                        .map(|t| t == &col_levels[j][combo[j]])
                        .unwrap_or(false)
                })
            })
            .collect();
        if positions.is_empty() {
            continue;
        }
        let sub = extract_positions(heap, interner, x, &positions)?;
        let applied = apply_fun_to_extra(heap, interner, fun, sub, &extras, caller_env)?;
        *cell_result = Some(applied);
    }
    // GNU's simplify lattice exactly — length-one atomic answers fold
    // into an array of the common type exactly as simplify2array's type
    // ladder arranges, empty combinations answering the type's missing
    // arrangement; any other shape recedes to the list array.
    let mut kind_rank: i32 = -1;
    let mut scalar_ok = true;
    for cell in &cell_results {
        let rank = match heap.object(cell.unwrap_or(ValueId::NIL)) {
            Some(RObject::Raw(v)) if v.len() == 1 => 0,
            Some(RObject::Logical(v)) if v.len() == 1 => 1,
            Some(RObject::Integer(v)) if v.len() == 1 => 2,
            Some(RObject::Real(v)) if v.len() == 1 => 3,
            Some(RObject::Complex(v)) if v.len() == 1 => 4,
            Some(RObject::String(v)) if v.len() == 1 => 5,
            _ if cell.is_none() => kind_rank.max(0),
            _ => {
                scalar_ok = false;
                break;
            }
        };
        // Empty cells ride the ladder without lifting it.
        if cell.is_some() {
            kind_rank = kind_rank.max(rank);
        }
    }
    // GNU's empty arrangement exactly — FUN never running answers the
    // logical NA array exactly as the array initializer arranges, the
    // type ladder never engaging without a result to read.
    let scalar_lattice = scalar_ok && kind_rank >= -1;
    // GNU's list-array lattice exactly — when any group's answer is not a
    // scalar numeric, the array is a list whose cells hold each group's
    // full result exactly as GNU's vector("list") arrangement arranges,
    // empty combinations staying NULL exactly as the lattice arranges.
    if !scalar_lattice {
        let cells: Vec<ValueId> = cell_results
            .iter()
            .map(|cell| cell.unwrap_or(ValueId::NIL))
            .collect();
        let values: ValueId = heap.alloc(RObject::List(cells));
        let dn_inners: Vec<ValueId> = col_levels
            .iter()
            .map(|levels| {
                let interned: Vec<r_core::intern::InternedStr> =
                    levels.iter().map(|s| interner.intern_string(s)).collect();
                heap.alloc(RObject::String(interned))
            })
            .collect();
        let dn_list = heap.alloc(RObject::List(dn_inners));
        let dn_list = if !index_names.is_empty() {
            let nm: Vec<r_core::intern::InternedStr> = index_names
                .iter()
                .map(|s| interner.intern_string(s))
                .collect();
            let names_obj = heap.alloc(RObject::String(nm));
            copy_with_attrib(heap, interner, dn_list, "names", names_obj).map_err(RSignal::from)?
        } else {
            dn_list
        };
        let dim_vec = heap.alloc(RObject::Integer(dims.iter().map(|&d| d as i32).collect()));
        let with_dim =
            copy_with_attrib(heap, interner, values, "dim", dim_vec).map_err(RSignal::from)?;
        return copy_with_attrib(heap, interner, with_dim, "dimnames", dn_list)
            .map_err(RSignal::from);
    }
    let na_i = r_core::object::NA_INTEGER;
    let na_r = f64::from_bits(r_core::object::NA_REAL_BITS);
    // Per-cell scalar extraction across the type ladder — empty
    // combinations answer the kind's missing arrangement exactly as
    // GNU's array initializer arranges.
    let cell_scalar = |cell: &Option<ValueId>| -> (u8, i32, f64, (f64, f64), String) {
        let mut out = (0u8, na_i, na_r, (na_r, na_r), "\0NA".to_string());
        if let Some(id) = cell {
            match heap.object(*id) {
                Some(RObject::Raw(v)) if v.len() == 1 => {
                    out.0 = v[0];
                    out.1 = v[0] as i32;
                    out.2 = v[0] as f64;
                    out.3 = (v[0] as f64, 0.0);
                    out.4 = (v[0] as f64).to_string();
                }
                Some(RObject::Logical(v)) if v.len() == 1 => {
                    out.0 = if v[0] == na_i { 0 } else { v[0] as u8 };
                    out.1 = v[0];
                    out.2 = if v[0] == na_i { na_r } else { v[0] as f64 };
                    out.3 = (out.2, 0.0);
                    out.4 = if v[0] == na_i {
                        "\0NA".to_string()
                    } else if v[0] != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    };
                }
                Some(RObject::Integer(v)) if v.len() == 1 => {
                    out.0 = if v[0] == na_i { 0 } else { v[0] as u8 };
                    out.1 = v[0];
                    out.2 = if v[0] == na_i { na_r } else { v[0] as f64 };
                    out.3 = (out.2, 0.0);
                    out.4 = if v[0] == na_i {
                        "\0NA".to_string()
                    } else {
                        v[0].to_string()
                    };
                }
                Some(RObject::Real(v)) if v.len() == 1 => {
                    out.0 = if v[0].is_nan() { 0 } else { v[0] as u8 };
                    out.1 = if v[0].is_nan() { na_i } else { v[0] as i32 };
                    out.2 = v[0];
                    out.3 = (v[0], 0.0);
                    out.4 = if v[0].is_nan() {
                        "\0NA".to_string()
                    } else {
                        r_core::print::format_real(v[0])
                    };
                }
                Some(RObject::Complex(v)) if v.len() == 1 => {
                    out.2 = v[0].r;
                    out.3 = (v[0].r, v[0].i);
                    out.4 = r_core::print::format_real(v[0].r);
                }
                Some(RObject::String(v)) if v.len() == 1 => {
                    out.4 = interner.string_text(v[0]).to_string();
                }
                _ => {}
            }
        }
        out
    };
    let values: ValueId = if total == 0 {
        // With no level combinations GNU's array initializer never sees a
        // FUN result and the empty arranges as logical, not integer.
        heap.alloc(RObject::Logical(Vec::new()))
    } else {
        let scalars: Vec<_> = cell_results.iter().map(cell_scalar).collect();
        match if kind_rank < 0 { 1 } else { kind_rank } {
            0 => heap.alloc(RObject::Raw(scalars.iter().map(|s| s.0).collect())),
            1 => heap.alloc(RObject::Logical(scalars.iter().map(|s| s.1).collect())),
            2 => heap.alloc(RObject::Integer(scalars.iter().map(|s| s.1).collect())),
            3 => heap.alloc(RObject::Real(scalars.iter().map(|s| s.2).collect())),
            4 => {
                let items: Vec<r_core::object::RComplex> = scalars
                    .iter()
                    .map(|s| r_core::object::RComplex { r: s.3.0, i: s.3.1 })
                    .collect();
                heap.alloc(RObject::Complex(items))
            }
            _ => {
                let items: Vec<r_core::intern::InternedStr> = scalars
                    .iter()
                    .map(|s| interner.intern_string(&s.4))
                    .collect();
                heap.alloc(RObject::String(items))
            }
        }
    };
    // dimnames: one character vector per dimension, the list itself
    // named by the index list's names exactly as GNU.
    let dn_inners: Vec<ValueId> = col_levels
        .iter()
        .map(|levels| {
            if levels.is_empty() {
                ValueId::NIL
            } else {
                let interned: Vec<r_core::intern::InternedStr> =
                    levels.iter().map(|s| interner.intern_string(s)).collect();
                heap.alloc(RObject::String(interned))
            }
        })
        .collect();
    let dn_list = heap.alloc(RObject::List(dn_inners));
    let dn_list = if !index_names.is_empty() {
        let nm: Vec<r_core::intern::InternedStr> = index_names
            .iter()
            .map(|s| interner.intern_string(s))
            .collect();
        let names_obj = heap.alloc(RObject::String(nm));
        copy_with_attrib(heap, interner, dn_list, "names", names_obj).map_err(RSignal::from)?
    } else {
        dn_list
    };
    let dim_vec = heap.alloc(RObject::Integer(dims.iter().map(|&d| d as i32).collect()));
    // GNU tapply returns an unclassed dimensioned vector: class() answers
    // the implicit "array" class through dim alone, and a one-dimensional
    // result reads names through dimnames[[1]]. Neither class nor names is
    // materialized in the attribute chain.
    let with_dim =
        copy_with_attrib(heap, interner, values, "dim", dim_vec).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_dim, "dimnames", dn_list).map_err(RSignal::from)
}

pub(super) fn vapply_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Like sapply with a type template: each application must yield
    // the template's type, and the results always combine into a
    // template-typed vector — GNU's type-safe apply exactly.
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let fun = roots.protect(r_core::apply::resolve_apply_function(
        heap,
        interner,
        operands[1],
        caller_env,
    )?);
    let x = roots.protect(r_core::apply::apply_input(heap, interner, operands[0])?);
    let template = operands[2];
    // GNU's variadic forwarding exactly — every argument past the
    // template rides into each application with its tag preserved.
    // GNU's ... forwarding exactly: extras stay unforced shared
    // promises tagged as supplied, riding into each application —
    // a stop() in an unused extra never fires. USE.NAMES is
    // vapply's own trailing formal: consumed here, never forwarded.
    let mut extras: Vec<(ValueId, ValueId)> = Vec::new();
    let mut use_names = true;
    {
        let mut cursor = args;
        let mut position = 0usize;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            position += 1;
            if position > 3 {
                let tag_name = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                if tag_name.as_deref() == Some("USE.NAMES") {
                    let v = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, v)?;
                    use_names = !matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(1) == 0);
                } else {
                    let lazy = r_core::eval::new_promise(heap, car, caller_env);
                    extras.push((lazy, tag));
                }
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
    }
    let elements = apply_sequence_elements(heap, interner, x)?;
    let mut results: Vec<ValueId> = Vec::with_capacity(elements.len());
    for element in elements {
        let applied = apply_fun_to_extra(heap, interner, fun, element, &extras, caller_env)?;
        results.push(applied);
    }
    let names = get_attrib(heap, interner, x, "names");
    let template_len = vector_length(heap, template).unwrap_or(1);
    for (pos, result) in results.iter().enumerate() {
        let len = vector_length(heap, *result).unwrap_or(1);
        if len != template_len {
            return Err(EvalError::Condition(format!(
                "values must be length {template_len}, but FUN(X[[{}]]) result is length {len}",
                pos + 1
            ))
            .into());
        }
    }
    // simplify2array's column-major lattice exactly: every application
    // contributes one column of template_len rows; a scalar template
    // remains a plain vector while longer templates carry
    // c(template length, length(X)) dimensions.
    let mut combined: ValueId = match heap.object(template) {
        Some(RObject::String(_)) => {
            let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
            for &result in &results {
                out.extend(strings_of_value(heap, interner, result).map_err(RSignal::from)?);
            }
            heap.alloc(RObject::String(out))
        }
        Some(RObject::Integer(_)) => {
            let mut out: Vec<i32> = Vec::new();
            for &result in &results {
                match heap.object(result) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        out.extend(vals.iter().copied())
                    }
                    Some(RObject::Real(vals)) => out.extend(vals.iter().map(|v| {
                        if v.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            *v as i32
                        }
                    })),
                    _ => out.extend(std::iter::repeat_n(
                        r_core::object::NA_INTEGER,
                        template_len,
                    )),
                }
            }
            heap.alloc(RObject::Integer(out))
        }
        Some(RObject::Logical(_)) => {
            let mut out: Vec<i32> = Vec::new();
            for &result in &results {
                out.extend(logicals_of_value(heap, result).map_err(RSignal::from)?);
            }
            heap.alloc(RObject::Logical(out))
        }
        _ => {
            let mut out: Vec<f64> = Vec::new();
            for &result in &results {
                out.extend(numeric_vector(heap, result));
            }
            heap.alloc(RObject::Real(out))
        }
    };
    let x_len = results.len();
    let matrix_shaped = template_len != 1 && (x_len > 0 || template_len > 1);
    let col_names = if use_names {
        let iter_names = iteration_names_impl(heap, interner, x, true);
        if !iter_names.is_empty() && iter_names.len() == x_len {
            let interned: Vec<_> = iter_names
                .iter()
                .map(|n| interner.intern_string(n))
                .collect();
            Some(heap.alloc(RObject::String(interned)))
        } else {
            names.filter(|&nm| vector_length(heap, nm).unwrap_or(0) == x_len)
        }
    } else {
        None
    };
    if matrix_shaped {
        let dim = heap.alloc(RObject::Integer(vec![template_len as i32, x_len as i32]));
        combined = copy_with_attrib(heap, interner, combined, "dim", dim).map_err(RSignal::from)?;
        let row_names = get_attrib(heap, interner, template, "names")
            .or_else(|| {
                results
                    .iter()
                    .find_map(|&r| get_attrib(heap, interner, r, "names"))
            })
            .filter(|&nm| vector_length(heap, nm).unwrap_or(0) == template_len);
        if row_names.is_some() || col_names.is_some() {
            let dn = heap.alloc(RObject::List(vec![
                row_names.unwrap_or(ValueId::NIL),
                col_names.unwrap_or(ValueId::NIL),
            ]));
            combined = copy_with_attrib(heap, interner, combined, "dimnames", dn)
                .map_err(RSignal::from)?;
        }
        Ok(combined)
    } else if let Some(nm) = col_names {
        copy_with_attrib(heap, interner, combined, "names", nm).map_err(RSignal::from)
    } else {
        Ok(combined)
    }
}
