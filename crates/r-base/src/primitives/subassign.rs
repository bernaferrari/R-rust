use super::*;

// A single sparse subscript may request many gigabytes of padding.
// Admit the full output (including names or pairlist cells) before growing
// any temporary Rust vector. Match the ceiling for language replacement
// when the host has not configured a tighter allocation budget.
fn grow_replacement<T: Clone>(
    heap: &Heap,
    out: &mut Vec<T>,
    len: usize,
    fill: T,
    companion_bytes: usize,
) -> Result<(), EvalError> {
    if len <= out.len() {
        return Ok(());
    }
    let bytes = size_of::<T>() + companion_bytes;
    heap.check_allocation(len, bytes)?;
    if len > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
        return Err(EvalError::TypeError("allocation is too large"));
    }
    out.try_reserve_exact(len - out.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    out.resize(len, fill);
    Ok(())
}

/// One link in a complex assignment target. The frame keeps the original
/// call head and the pairlist tail following the object argument; getter and
/// replacement calls are rebuilt with GNU's `*tmp*` marker in the object
/// position while every additional argument keeps its original expression
/// and tag.
struct TargetFrame {
    head: ValueId,
    rest: ValueId,
}

fn pairlist_cells(heap: &Heap, mut cursor: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cells.push((car, tag));
        cursor = cdr;
    }
    cells
}

fn symbol_object(heap: &mut Heap, name: r_core::intern::SymId) -> ValueId {
    heap.alloc(RObject::Symbol {
        name,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    })
}

/// Flatten the object-threaded target chain into outer-to-inner calls plus
/// its terminal symbol. This is the shape GNU's evalseq walks: for
/// `x[[i]][[j]][k]` the frames are the `k`, `j`, and `i` calls in that
/// order, with `x` terminating the recursion.
fn flatten_target_frames(
    heap: &Heap,
    target: ValueId,
) -> Result<(Vec<TargetFrame>, ValueId), RSignal> {
    let mut frames = Vec::new();
    let mut cursor = target;
    loop {
        match heap.object(cursor) {
            Some(RObject::Language { car, cdr, .. }) => {
                let Some((object, rest, _)) = pairlist_parts(heap, *cdr) else {
                    return Err(
                        EvalError::TypeError("invalid (NULL) left side of assignment").into(),
                    );
                };
                frames.push(TargetFrame { head: *car, rest });
                cursor = object;
            }
            Some(RObject::Symbol { .. }) => return Ok((frames, cursor)),
            _ => {
                return Err(EvalError::TypeError(
                    "target of assignment expands to non-language object",
                )
                .into());
            }
        }
    }
}

/// Rebuild an accessor call with `*tmp*` as its object argument. GNU uses
/// LCONS for the object cell, so any tag the source target may have had on
/// that first argument is deliberately discarded; the remaining arguments
/// share their source expressions and tags.
fn getter_call(heap: &mut Heap, frame: &TargetFrame, tmp_object: ValueId) -> ValueId {
    let first = heap.alloc(RObject::Pairlist {
        car: tmp_object,
        cdr: frame.rest,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: frame.head,
        cdr: first,
        tag: ValueId::NIL,
    })
}

/// Resolve the replacement-function head for one target call. Ordinary
/// symbolic heads gain the `<-` suffix. Namespace-qualified heads gain it on
/// the exported symbol exactly as GNU's applydefine arranges for
/// `foo::bar(x) <- value`; every other head shape is invalid.
fn replacement_head(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: ValueId,
) -> Result<ValueId, RSignal> {
    match heap.object(head).cloned() {
        Some(RObject::Symbol { name, .. }) => {
            let replacement = format!("{}<-", interner.symbol_name(name));
            let sym = interner.intern_symbol(&replacement);
            Ok(symbol_object(heap, sym))
        }
        Some(RObject::Language { car, cdr, .. }) => {
            let namespace_op = match heap.object(car) {
                Some(RObject::Symbol { name, .. }) => {
                    matches!(interner.symbol_name(*name), "::" | ":::")
                }
                _ => false,
            };
            let cells = pairlist_cells(heap, cdr);
            if !namespace_op || cells.len() != 2 {
                return Err(EvalError::TypeError("invalid function in complex assignment").into());
            }
            let Some(RObject::Symbol { name, .. }) = heap.object(cells[1].0).cloned() else {
                return Err(EvalError::TypeError("invalid function in complex assignment").into());
            };
            let replacement = format!("{}<-", interner.symbol_name(name));
            let replacement_sym = interner.intern_symbol(&replacement);
            let replacement_obj = symbol_object(heap, replacement_sym);
            let second = heap.alloc(RObject::Pairlist {
                car: replacement_obj,
                cdr: ValueId::NIL,
                tag: cells[1].1,
            });
            let first = heap.alloc(RObject::Pairlist {
                car: cells[0].0,
                cdr: second,
                tag: cells[0].1,
            });
            Ok(heap.alloc(RObject::Language {
                car,
                cdr: first,
                tag: ValueId::NIL,
            }))
        }
        _ => Err(EvalError::TypeError("invalid function in complex assignment").into()),
    }
}

/// Build GNU's replacement call `fun<-`(`*tmp*`, ..., value = rhs-promise).
/// The RHS object is intentionally the same promise cell across the whole
/// unwind: applydefine's single-evaluation discipline and substitute()
/// view of the first replacement both depend on that object identity.
fn replacement_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    frame: &TargetFrame,
    tmp_object: ValueId,
    rhs_promise: ValueId,
) -> Result<ValueId, RSignal> {
    let head = replacement_head(heap, interner, frame.head)?;
    let value_tag_sym = interner.intern_symbol("value");
    let value_tag = symbol_object(heap, value_tag_sym);
    let mut chain = heap.alloc(RObject::Pairlist {
        car: rhs_promise,
        cdr: ValueId::NIL,
        tag: value_tag,
    });
    // `$<-` and `@<-` are literal-designator primitives in the evaluator's
    // call lattice, so the designator rides unchanged here exactly as GNU's
    // replaceCall arranges — including the non-syntactic `...` field name.
    for (expr, tag) in pairlist_cells(heap, frame.rest).into_iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: expr,
            cdr: chain,
            tag,
        });
    }
    let first = heap.alloc(RObject::Pairlist {
        car: tmp_object,
        cdr: chain,
        tag: ValueId::NIL,
    });
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr: first,
        tag: ValueId::NIL,
    }))
}

/// Render the value stored in the setter's forced promise. Keep the
/// original promise and source call intact for handlers and substitution.
pub(super) fn setter_diagnostic(
    heap: &mut Heap,
    call: ValueId,
) -> Option<(r_core::intern::SymId, ValueId)> {
    let (setter, _) = heap.eval.replacement_call?;
    if setter != call {
        return None;
    }
    let RObject::Language { car: head, cdr, .. } = *heap.object(call)? else {
        return None;
    };
    let RObject::Symbol { name, .. } = *heap.object(head)? else {
        return None;
    };
    let mut args = pairlist_cells(heap, cdr);
    let (rhs, _) = args.last_mut()?;
    let RObject::Promise { value, .. } = *heap.object(*rhs)? else {
        return None;
    };
    if value == ValueId::UNBOUND {
        return None;
    }
    *rhs = value;
    let mut tail = ValueId::NIL;
    for (car, tag) in args.into_iter().rev() {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag,
        });
    }
    Some((
        name,
        heap.alloc(RObject::Language {
            car: head,
            cdr: tail,
            tag: ValueId::NIL,
        }),
    ))
}

fn update_tmp_binding(
    heap: &mut Heap,
    env: ValueId,
    tmp_sym: r_core::intern::SymId,
    value: ValueId,
) -> Result<(), RSignal> {
    r_core::env::define(heap, env, tmp_sym, value)
        .map_err(|_| RSignal::Error(EvalError::TypeError("cannot replace binding")))
}

fn define_superassignment_fallback(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: r_core::intern::SymId,
    value: ValueId,
) -> Result<(), RSignal> {
    let global = {
        let marker = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, marker) {
            Some((_, binding)) => binding.value,
            None => {
                let mut cursor = caller_env;
                for _ in 0..1000 {
                    match r_core::env::enclosure_of(heap, cursor) {
                        Some(next) if next != cursor && !next.is_sentinel() => cursor = next,
                        _ => break,
                    }
                }
                cursor
            }
        }
    };
    write_replacement_binding(heap, interner, global, sym, value)
}

/// Check the lock at writeback. Indexes and user-defined replacement
/// functions run first and can change the lock while they evaluate.
/// Low-level env::define itself permits replacing a locked cell.
fn write_replacement_binding(
    heap: &mut Heap,
    interner: &SymbolInterner,
    target: ValueId,
    sym: r_core::intern::SymId,
    value: ValueId,
) -> Result<(), RSignal> {
    let result = if r_core::env::binding_is_locked(heap, target, sym) {
        Err(r_core::env::EnvError::LockedBinding)
    } else {
        r_core::env::define(heap, target, sym, value)
    };
    result.map_err(|error| EvalError::Condition(error.message(interner.symbol_name(sym))).into())
}

fn final_complex_assignment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    sym: r_core::intern::SymId,
    value: ValueId,
    outer: bool,
) -> Result<(), RSignal> {
    if outer {
        let search_start = r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        match r_core::env::assign(heap, search_start, sym, value) {
            Ok(r_core::env::AssignOutcome::Assigned)
            | Ok(r_core::env::AssignOutcome::ReplacedActiveBinding) => Ok(()),
            Ok(r_core::env::AssignOutcome::NoExistingBinding) => {
                define_superassignment_fallback(heap, interner, caller_env, sym, value)
            }
            Err(error) => {
                Err(EvalError::Condition(error.message(interner.symbol_name(sym))).into())
            }
        }
    } else {
        write_replacement_binding(heap, interner, caller_env, sym, value)
    }
}

struct AssignmentRhs {
    promise: ValueId,
    value: ValueId,
}

/// Evaluate GNU's complex-assignment decomposition after the RHS promise
/// and `*tmp*` cell have been prepared by [`assign_replacement`].
fn complex_assignment_define(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    rhs: AssignmentRhs,
    caller_env: ValueId,
    outer: bool,
    tmp_sym: r_core::intern::SymId,
) -> EvalResult {
    let AssignmentRhs {
        promise: rhs_promise,
        value: rhs_value,
    } = rhs;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(target);
    roots.protect(rhs_promise);
    roots.protect(rhs_value);

    let (frames, base_expr) = flatten_target_frames(heap, target)?;
    debug_assert!(
        !frames.is_empty(),
        "assignment targets enter as language nodes"
    );
    let base_sym = match heap.object(base_expr) {
        Some(RObject::Symbol { name, .. }) => *name,
        _ => {
            return Err(EvalError::TypeError(
                "target of assignment expands to non-language object",
            )
            .into());
        }
    };

    // evalseq bottoms out at the target symbol. Superassignment starts the
    // search in the enclosing environment exactly as GNU; ordinary complex
    // assignment forces through the visible chain and then ensures a local
    // cell so the final writeback cannot mutate the enclosing binding.
    let base_eval_env = if outer {
        r_core::env::enclosure_of(heap, caller_env).unwrap_or(caller_env)
    } else {
        caller_env
    };
    let base_value = eval(heap, interner, base_expr, base_eval_env)?;
    let base_value = force_if_promise(heap, interner, base_value)?;
    roots.protect(base_value);
    if !outer
        && r_core::env::lookup_in_frame(heap, caller_env, base_sym).is_none()
        && r_core::env::lookup(heap, caller_env, base_sym).is_some()
    {
        r_core::env::define(heap, caller_env, base_sym, base_value)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("assign define")))?;
    }

    let tmp_sym_obj = symbol_object(heap, tmp_sym);
    roots.protect(tmp_sym_obj);
    let mut partials = vec![base_value];

    // Partially evaluate the object chain, innermost-first but never the
    // outermost target itself. This is the ordering GNU's evalseq exposes:
    // for x[[i]][[j]][k] <- v, i and j run here; k first runs in the
    // outermost replacement call. The unwind then evaluates j and i once
    // more while k is not repeated.
    for frame in frames.iter().rev().take(frames.len().saturating_sub(1)) {
        update_tmp_binding(
            heap,
            caller_env,
            tmp_sym,
            *partials.last().expect("base partial"),
        )?;
        let getter = getter_call(heap, frame, tmp_sym_obj);
        roots.protect(getter);
        let partial = eval(heap, interner, getter, caller_env)?;
        let partial = force_if_promise(heap, interner, partial)?;
        roots.protect(partial);
        partials.push(partial);
    }

    let vtmp_sym = interner.intern_symbol("*vtmp*");
    let vtmp_obj = symbol_object(heap, vtmp_sym);
    roots.protect(vtmp_obj);
    let mut final_value = ValueId::NIL;

    let assign_call = heap.eval.primitive_call;
    // Unwind outside-in. Before each setter the temporary holds the object
    // snapshot for that level; after it returns, the shared RHS promise is
    // both recached to the intermediate value and re-expressed as `*vtmp*`.
    // Evaluation therefore sees the intermediate exactly once, while
    // substitute(value) in inner setters observes the same marker GNU's
    // contemporary oracle exposes.
    let mut deferred = Vec::new();
    for (depth, frame) in frames.iter().enumerate() {
        let partial_index = partials.len() - 1 - depth;
        update_tmp_binding(heap, caller_env, tmp_sym, partials[partial_index])?;
        let setter = replacement_call(heap, interner, frame, tmp_sym_obj, rhs_promise)?;
        roots.protect(setter);
        let outer_warnings = std::mem::take(&mut heap.conditions.setter_warnings);
        let replaced =
            r_core::eval::eval_replacement_setter(heap, interner, setter, assign_call, caller_env);
        let warnings = std::mem::replace(&mut heap.conditions.setter_warnings, outer_warnings);
        let replaced = replaced?;
        let replaced = force_if_promise(heap, interner, replaced)?;
        roots.protect(replaced);
        if depth + 1 < frames.len() {
            if let Some(RObject::Promise { expr, value, .. }) = heap.object_mut(rhs_promise) {
                *expr = vtmp_obj;
                *value = replaced;
            }
            // GNU keeps the same cached RHS across setters. While unwinding,
            // update only warnings emitted by this setter chain, never
            // immediate warnings, handler calls, or nested assignments.
            deferred.extend(
                warnings
                    .into_iter()
                    .map(|(number, head)| (number, head, depth)),
            );
            for &(number, head, origin) in &deferred {
                let age = heap.conditions.warnings_queued.wrapping_sub(number);
                let len = heap.conditions.pending_warnings.len();
                if age >= len as u64 {
                    continue;
                }
                let display =
                    replacement_call(heap, interner, &frames[origin], tmp_sym_obj, replaced)?;
                let symbol = symbol_object(heap, head);
                if let Some(RObject::Language { car, .. }) = heap.object_mut(display) {
                    *car = symbol;
                }
                let text = super::conditions::warning_deparse1s(heap, interner, display)?;
                let _charge = heap.reserve_diagnostic(text.capacity())?;
                heap.conditions.pending_warnings[len - 1 - age as usize].1 = Some(text);
            }
        }
        final_value = replaced;
    }

    final_complex_assignment(heap, interner, caller_env, base_sym, final_value, outer)?;
    // GNU returns the original right-hand value, never the whole modified
    // object; assignment visibility is cleared by the primitive dispatcher.
    Ok(rhs_value)
}

/// GNU applydefine's complex-lvalue lattice. The right-hand side evaluates
/// once before any part of the left-hand chain; a `*tmp*` binding threads
/// object snapshots through getter and setter calls; and the recursive
/// decomposition bottoms out at the terminal symbol, so arbitrary depth and
/// mixed accessors (`[`, `[[`, `$`, `@`, names/attr/dim and user accessors)
/// all share one implementation.
pub fn assign_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    rhs: ValueId,
    caller_env: ValueId,
    outer: bool,
) -> EvalResult {
    // Right associativity and replacement chaining both depend on this
    // happening before even the first left-hand extraction.
    let rhs_value = eval(heap, interner, rhs, caller_env)?;
    let rhs_value = force_if_promise(heap, interner, rhs_value)?;
    if !outer
        && r_core::eval::jit::write_global_scalar(heap, interner, caller_env, target, rhs_value)
            .is_some()
    {
        return Ok(rhs_value);
    }
    let rhs_promise = heap.alloc(RObject::Promise {
        expr: rhs,
        env: caller_env,
        value: rhs_value,
    });

    let tmp_sym = interner.intern_symbol("*tmp*");
    let prior_tmp = r_core::env::lookup_in_frame(heap, caller_env, tmp_sym);
    if let Some(binding) = prior_tmp {
        if binding.locked {
            return Err(
                EvalError::Condition("existing `*tmp*` binding is locked".to_string()).into(),
            );
        }
        if binding.active {
            return Err(EvalError::Condition(
                "existing `*tmp*` binding is an active binding".to_string(),
            )
            .into());
        }
    }
    if prior_tmp.is_none() {
        r_core::env::define(heap, caller_env, tmp_sym, ValueId::NIL)
            .map_err(|_| RSignal::Error(EvalError::TypeError("cannot replace binding")))?;
    }

    let warning_start = heap.conditions.pending_warnings.len();
    let replacement_object_text = match heap.object(target) {
        Some(RObject::Language { cdr, .. }) => pairlist_parts(heap, *cdr)
            .map(|(object, _, _)| r_core::print::deparse(heap, interner, object)),
        _ => None,
    };
    let candidate = if outer {
        None
    } else {
        array_write_candidate(heap, interner, target, caller_env)
    };
    let outcome = complex_assignment_define(
        heap,
        interner,
        target,
        AssignmentRhs {
            promise: rhs_promise,
            value: rhs_value,
        },
        caller_env,
        outer,
        tmp_sym,
    );
    // GNU keeps *tmp* in substitute() but its assignment context hides the
    // implementation temporary when a replacement body reports a warning.
    // Deferred attributions are already rendered text in this evaluator, so
    // retarget only warnings produced by this assignment extent.
    if let Some(object_text) = replacement_object_text {
        for (_, attribution) in heap
            .conditions
            .pending_warnings
            .iter_mut()
            .skip(warning_start)
        {
            if let Some(text) = attribution {
                *text = text.replace("(`*tmp*`)", &format!("({object_text})"));
            }
        }
    }

    // GNU removes the temporary cell even on error, restoring a pre-existing
    // binding when there was one. Restoration is best-effort here exactly
    // because the original outcome is the condition the user must see.
    match prior_tmp {
        Some(binding) => {
            let _ = r_core::env::define(heap, caller_env, tmp_sym, binding.value);
        }
        None => {
            let _ = r_core::env::remove(heap, caller_env, tmp_sym);
        }
    }
    // The setter has succeeded and *tmp* no longer holds the base.
    // In particular, aliases created by a subscript are visible now.
    if let (Some((sym, old)), Ok(result)) = (candidate, &outcome)
        && let Some(binding) = r_core::env::lookup_in_frame(heap, caller_env, sym)
        && !binding.locked
        && !binding.active
        && heap.reuse_detached_array(old, binding.value, *result)
    {
        write_replacement_binding(heap, interner, caller_env, sym, old)?;
    }
    outcome
}

/// Restrict the extra trace to direct top-level array writes. Keep the
/// ordinary copy-on-write path in loops and closures and whenever a custom
/// replacement method can intervene.
fn array_write_candidate(
    heap: &Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    env: ValueId,
) -> Option<(r_core::intern::SymId, ValueId)> {
    if heap.packages.global_env_id != Some(env) || !heap.eval.loop_frames.is_empty() {
        return None;
    }
    let RObject::Language { car, cdr, .. } = heap.object(target)? else {
        return None;
    };
    let RObject::Symbol { name: op, .. } = heap.object(*car)? else {
        return None;
    };
    let (setter, expected) = match interner.symbol_name(*op) {
        "[" => ("[<-", PrimitiveId::SUBSET_ASSIGN),
        "[[" => ("[[<-", PrimitiveId::SUBSET2_ASSIGN),
        _ => return None,
    };
    let (x, _, _) = pairlist_parts(heap, *cdr)?;
    let RObject::Symbol { name, .. } = heap.object(x)? else {
        return None;
    };
    let binding = r_core::env::lookup_in_frame(heap, env, *name)?;
    let old = binding.value;
    if binding.locked
        || binding.active
        || !matches!(
            heap.object(old),
            Some(RObject::Integer(_) | RObject::Real(_))
        )
        || get_attrib(heap, interner, old, "dim").is_none()
        || get_attrib(heap, interner, old, "class").is_some()
    {
        return None;
    }
    let setter = interner.intern_symbol(setter);
    let (_, method) = r_core::env::lookup(heap, env, setter)?;
    if method.active
        || !matches!(heap.object(method.value), Some(RObject::Primitive(id)) if *id == expected)
    {
        return None;
    }
    Some((*name, old))
}

/// `[<-` as a primitive: positional arguments object, index, value.
/// GNU's replacement-time internal genericity exactly — a classed object
/// whose `[<-.class`/`[[<-.class` method resolves through the caller lattice
/// answers the method's arrangement, the default replacement applying only
/// while no method resolves exactly as do_subassign's dispatch arranges.
pub fn replace_s3_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    raw: &[ValueId],
    caller_env: ValueId,
    prefix: &str,
) -> Result<Option<ValueId>, RSignal> {
    let first = eval(heap, interner, raw[0], caller_env)?;
    let source = force_if_promise(heap, interner, first)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(source);
    let class_attr = match get_attrib(heap, interner, source, "class") {
        Some(v) => v,
        None => return Ok(None),
    };
    let classes = string_vec(heap, interner, class_attr);
    for (index, cls) in classes.iter().enumerate() {
        let name = format!("{prefix}{cls}");
        let sym = interner.intern_symbol(&name);
        if let Some((method, _)) = dispatch::resolve_s3_method(heap, interner, caller_env, sym)? {
            {
                // GNU's replacement-time internal genericity exactly — the
                // method runs with the same dispatch state UseMethod would
                // have pushed, NextMethod walking the remaining class
                // suffixes exactly as the subset lattice arranges.
                let generic = prefix.strip_suffix('.').unwrap_or(prefix).to_string();
                let remaining = classes[index + 1..].to_vec();
                roots.protect(method);
                // STARTSUBASSIGN2_N supplies the object and RHS as cached
                // promises. A selected method sees the index expression
                // from its dispatch call, before the default index load.
                let operands = if prefix == "[[<-."
                    && raw.len() == 3
                    && matches!(heap.object(raw[0]), Some(RObject::Promise { .. }))
                    && matches!(heap.object(raw[2]), Some(RObject::Promise { .. }))
                    && let Some(RObject::Language { cdr, .. }) =
                        heap.object(heap.eval.primitive_call)
                    && let Some((_, rest, _)) = pairlist_parts(heap, *cdr)
                    && let Some((index, _, _)) = pairlist_parts(heap, rest)
                {
                    vec![raw[0], index, raw[2]]
                } else {
                    // Dispatch forced the object once. Cache that value but
                    // preserve its expression (usually *tmp*) for sys.call,
                    // substitute and condition calls. Indices stay lazy and
                    // assignment already supplied a cached RHS promise.
                    let object = heap.alloc(RObject::Promise {
                        expr: raw[0],
                        env: caller_env,
                        value: source,
                    });
                    let mut operands = Vec::with_capacity(raw.len());
                    operands.push(object);
                    for &expr in &raw[1..] {
                        operands.push(if missing_subscript_arg(heap, interner, expr) {
                            ValueId::MISSING
                        } else {
                            expr
                        });
                    }
                    operands
                };
                // Keep the evaluated argument list separate from the call
                // seen by sys.call and conditions. A registered method need
                // not have a binding under its name in the caller's scope.
                let Some(RObject::Closure { formals, body, env }) = heap.object(method).cloned()
                else {
                    return Err(EvalError::NotCallable.into());
                };
                let mut node = ValueId::NIL;
                let mut displayed = ValueId::NIL;
                let cells = pairlist_cells(heap, args);
                for (position, (&operand, &(original, tag))) in
                    operands.iter().zip(&cells).enumerate().rev()
                {
                    node = heap.alloc(RObject::Pairlist {
                        car: operand,
                        cdr: node,
                        tag,
                    });
                    // GNU deparses the already forced replacement promise
                    // by value, while substitute(value) reads its original
                    // expression. An explicit call keeps its unevaluated RHS.
                    let car = if position + 1 == operands.len()
                        && let Some(RObject::Promise { value, .. }) = heap.object(original)
                        && *value != ValueId::UNBOUND
                    {
                        let value = *value;
                        heap.alloc(RObject::Promise {
                            expr: value,
                            env: ValueId::NIL,
                            value,
                        })
                    } else if position == 0 {
                        original
                    } else {
                        operand
                    };
                    displayed = heap.alloc(RObject::Pairlist {
                        car,
                        cdr: displayed,
                        tag,
                    });
                }
                roots.protect(node);
                let head = symbol_object(heap, sym);
                let call = roots.protect(heap.alloc(RObject::Language {
                    car: head,
                    cdr: displayed,
                    tag: ValueId::NIL,
                }));
                heap.eval.s3_dispatch.push((generic, source, remaining));
                let original = heap.eval.replacement_call;
                if let Some((setter, assignment)) = original
                    && setter == heap.eval.primitive_call
                {
                    heap.eval.replacement_call = Some((call, assignment));
                }
                let result = r_core::eval::apply_closure_dispatched(
                    heap, interner, formals, body, env, node, caller_env, method, call,
                );
                heap.eval.replacement_call = original;
                heap.eval.s3_dispatch.pop();
                return Ok(Some(force_if_promise(heap, interner, result?)?));
            }
        }
    }
    Ok(None)
}

fn missing_subscript_arg(heap: &Heap, interner: &SymbolInterner, raw: ValueId) -> bool {
    raw == ValueId::MISSING
        || matches!(heap.object(raw), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
}

fn array_dimensions(heap: &Heap, interner: &SymbolInterner, object: ValueId) -> Option<Vec<usize>> {
    get_attrib(heap, interner, object, "dim").and_then(|id| match heap.object(id) {
        Some(RObject::Integer(d)) if !d.is_empty() => {
            Some(d.iter().map(|v| (*v).max(0) as usize).collect())
        }
        _ => None,
    })
}

/// Evaluate one array margin for `[<-` exactly as the former direct
/// assignment fast path arranged: blank selects the extent, logicals recycle,
/// negative numerics exclude, positive numerics select, and character indices
/// resolve through that margin's dimnames.
const NA_ASSIGNMENT: &str = "NAs are not allowed in subscripted assignments";

fn check_negative_subscripts(indices: &[i32]) -> Result<(), EvalError> {
    if indices
        .iter()
        .any(|&v| v > 0 || v == r_core::object::NA_INTEGER)
    {
        return Err(EvalError::TypeError(
            "only 0's may be mixed with negative subscripts",
        ));
    }
    Ok(())
}

// GNU arraySubscript reports the array, one-based margin, and offending
// index on the condition. Numeric subscripts carry a double maximum.
pub(super) fn array_bounds_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    margin: usize,
    index: RObject,
    caller_env: ValueId,
) -> RSignal {
    const MESSAGE: &str = "subscript out of bounds";
    let error = EvalError::TypeError(MESSAGE);
    if r_core::apply::has_condition_handlers(heap) {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(MESSAGE)]));
        let subscript = heap.alloc(RObject::Integer(vec![margin as i32 + 1]));
        let index = heap.alloc(index);
        let call = heap.eval.primitive_call;
        let condition = heap.alloc(RObject::List(vec![message, call, object, subscript, index]));
        let names = heap.alloc(RObject::String(
            ["message", "call", "object", "subscript", "index"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let classes = heap.alloc(RObject::String(
            ["subscriptOutOfBoundsError", "error", "condition"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let result = copy_with_attrib(heap, interner, condition, "names", names)
            .and_then(|cond| copy_with_attrib(heap, interner, cond, "class", classes))
            .map_err(RSignal::from)
            .and_then(|cond| r_core::apply::signal_condition(heap, interner, cond, caller_env));
        if let Err(signal) = result {
            return signal;
        }
        heap.conditions.error_signaled = true;
    }
    error.into()
}

pub(super) fn signal_missing_subscript_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    caller_env: ValueId,
) -> RSignal {
    const MESSAGE: &str = "missing subscript";
    let error = EvalError::TypeError(MESSAGE);
    if r_core::apply::has_condition_handlers(heap) {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(MESSAGE)]));
        let call = heap.eval.primitive_call;
        let condition = heap.alloc(RObject::List(vec![message, call, object]));
        let names = heap.alloc(RObject::String(
            ["message", "call", "object"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let classes = heap.alloc(RObject::String(
            ["MissingSubscriptError", "error", "condition"]
                .iter()
                .map(|name| interner.intern_string(name))
                .collect(),
        ));
        let result = copy_with_attrib(heap, interner, condition, "names", names)
            .and_then(|cond| copy_with_attrib(heap, interner, cond, "class", classes))
            .map_err(RSignal::from)
            .and_then(|cond| r_core::apply::signal_condition(heap, interner, cond, caller_env));
        if let Err(signal) = result {
            return signal;
        }
        heap.conditions.error_signaled = true;
    }
    error.into()
}

fn resolve_array_margin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: ValueId,
    object: ValueId,
    margin: usize,
    dims: &[usize],
    caller_env: ValueId,
) -> Result<Vec<Option<usize>>, RSignal> {
    let extent = dims[margin];
    if missing_subscript_arg(heap, interner, raw) {
        return Ok((0..extent).map(Some).collect());
    }
    let evaluated = eval(heap, interner, raw, caller_env)?;
    let index = force_if_promise(heap, interner, evaluated)?;
    let index = materialize_operand(heap, index)?;
    match heap.object(index) {
        Some(RObject::Logical(flags)) => {
            if flags.is_empty() {
                return Ok(Vec::new());
            }
            if flags.len() > extent {
                return Err(EvalError::TypeError("(subscript) logical subscript too long").into());
            }
            Ok((0..extent)
                .filter_map(|i| match flags[i % flags.len()] {
                    0 => None,
                    r_core::object::NA_INTEGER => Some(None),
                    _ => Some(Some(i)),
                })
                .collect())
        }
        Some(RObject::Integer(_)) | Some(RObject::Real(_)) => {
            let ints: Vec<i32> = match heap.object(index) {
                Some(RObject::Integer(v)) => v.clone(),
                Some(RObject::Real(v)) => v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            *x as i32
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            if ints
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                check_negative_subscripts(&ints)?;
                let excluded: Vec<usize> = ints
                    .iter()
                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                    .map(|v| (-*v - 1) as usize)
                    .collect();
                Ok((0..extent)
                    .filter(|i| !excluded.contains(i))
                    .map(Some)
                    .collect())
            } else {
                // GNU's arraySubscript: a positive index past the extent is
                // an error for matrix/array replacement, never an extension.
                if let Some(&maximum) = ints.iter().max()
                    && i64::from(maximum) > extent as i64
                {
                    return Err(array_bounds_error(
                        heap,
                        interner,
                        object,
                        margin,
                        RObject::Real(vec![f64::from(maximum)]),
                        caller_env,
                    ));
                }
                Ok(ints
                    .iter()
                    .filter(|v| **v != 0)
                    .map(|&v| (v != r_core::object::NA_INTEGER).then(|| (v - 1) as usize))
                    .collect())
            }
        }
        Some(RObject::String(vals)) => {
            let Some(dimnames) = get_attrib(heap, interner, object, "dimnames") else {
                return Err(EvalError::TypeError("no 'dimnames' attribute for array").into());
            };
            let names = match heap.object(dimnames) {
                Some(RObject::List(parts)) => parts.get(margin).and_then(|&id| heap.object(id)),
                _ => None,
            };
            let names = match names {
                Some(RObject::String(values)) => values.as_slice(),
                _ => &[],
            };
            let mut positions = Vec::with_capacity(vals.len());
            for &target in vals {
                let Some(pos) = names
                    .iter()
                    .position(|&name| interner.string_text(name) == interner.string_text(target))
                else {
                    return Err(array_bounds_error(
                        heap,
                        interner,
                        object,
                        margin,
                        RObject::String(vec![target]),
                        caller_env,
                    ));
                };
                positions.push(Some(pos));
            }
            Ok(positions)
        }
        _ => Err(EvalError::TypeError("unsupported array subscript").into()),
    }
}

/// Multi-margin array replacement shared by the primitive `[<-` and the
/// complex-assignment desugar. The Cartesian target set enumerates with the
/// first margin fastest — column-major storage order — and then flows through
/// the ordinary typed replacement core so coercion, recycling, extension and
/// attribute preservation stay in one place.
fn array_margin_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index_args: &[ValueId],
    value_expr: ValueId,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let Some(dims) = array_dimensions(heap, interner, object) else {
        return Ok(None);
    };
    if dims.len() != index_args.len() {
        return Ok(None);
    }
    let mut margins = Vec::with_capacity(dims.len());
    for (margin, &raw) in index_args.iter().enumerate() {
        margins.push(resolve_array_margin(
            heap, interner, raw, object, margin, &dims, caller_env,
        )?);
    }
    let value = eval(heap, interner, value_expr, caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    let combinations = margins
        .iter()
        .try_fold(1usize, |count, margin| count.checked_mul(margin.len()))
        .ok_or(EvalError::TypeError("too many replacement indices"))?;

    // MatrixAssign rejects NA before checking recycling. ArrayAssign
    // checks the full Cartesian extent first, including NA positions.
    // MatrixAssign and ArrayAssign check the RHS vector extent
    // before type promotion. Non-vectors cannot supply a recycling
    // length, even when length() would report one (e.g. a closure).
    let n = heap.object(value).and_then(r_core::altrep::vector_len);
    let ambiguous = !matches!(n, Some(0 | 1)) && margins.iter().any(|m| m.contains(&None));
    if dims.len() == 2 && ambiguous {
        return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
    }
    if combinations != 0 && n == Some(0) {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    if combinations != 0 && !n.is_some_and(|length| combinations.is_multiple_of(length)) {
        return Err(EvalError::TypeError(
            "number of items to replace is not a multiple of replacement length",
        )
        .into());
    }
    if ambiguous {
        return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
    }
    // SubassignTypeFix permits expressions, but MatrixAssign and
    // ArrayAssign have no expression write loop. An empty selection
    // returns before that loop. List targets take the expression cells.
    let rhs_expression = matches!(heap.object(value), Some(RObject::Expression(_)));
    if combinations != 0
        && (matches!(heap.object(object), Some(RObject::Expression(_)))
            || (rhs_expression && promoted_container(heap, object, value)))
    {
        if matches!(heap.object(value), Some(RObject::Raw(_))) {
            return incompatible_assignment(heap, object, value).map(Some);
        }
        let rhs = if rhs_expression { "expression" } else { "list" };
        let kind = if dims.len() == 2 { "matrix" } else { "array" };
        return Err(EvalError::Condition(format!(
            "incompatible types (from expression to {rhs}) in {kind} subset assignment"
        ))
        .into());
    }
    heap.check_allocation(combinations, size_of::<i32>())?;
    let mut flat: Vec<i32> = Vec::with_capacity(combinations);
    'cartesian: for combination in 0..combinations {
        let mut remainder = combination;
        let mut position = 0usize;
        let mut stride = 1usize;
        for margin in 0..dims.len() {
            let width = margins[margin].len().max(1);
            let choice = remainder % width;
            remainder /= width;
            let Some(index) = margins[margin][choice] else {
                continue 'cartesian;
            };
            position += index * stride;
            stride *= dims[margin];
        }
        flat.push((position + 1) as i32);
    }
    let index_obj = heap.alloc(RObject::Integer(flat));
    let replaced = subset_replace(heap, interner, object, index_obj, value, caller_env)?;
    // Array margins never extend the source. Keep the original attribute
    // order too, including tsp before class on multivariate time series.
    if !promoted_container(heap, object, replaced) {
        copy_shallow_attributes(heap, object, replaced);
    }
    Ok(Some(replaced))
}

pub fn subset_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — the replacement dispatches its
    // `[<-.class` method before the default arrangement applies.
    let raw = raw_args(heap, args);
    if raw.len() >= 3
        && let Some(dispatched) =
            replace_s3_dispatch(heap, interner, args, &raw, caller_env, "[<-.")?
    {
        return Ok(dispatched);
    }
    subset_assign_default(heap, interner, &raw, caller_env)
}

/// Execute the default replacement once the S3 method chain is exhausted.
/// Keep missing indices in place, including trailing matrix margins.
pub(super) fn subset_assign_default(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    raw: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    for &argument in raw {
        roots.protect(argument);
    }
    if raw.len() < 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }

    let object = eval(heap, interner, raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let object = materialize_operand(heap, object)?;
    roots.protect(object);

    if raw.len() > 3 {
        if object == ValueId::NIL || matches!(heap.object(object), Some(RObject::Nil)) {
            let val = eval(heap, interner, raw[raw.len() - 1], caller_env)?;
            let val = force_if_promise(heap, interner, val)?;
            if vector_length(heap, val) == Some(0) {
                return Ok(ValueId::NIL);
            }
        }
        let index_args = &raw[1..raw.len() - 1];
        if let Some(replaced) = array_margin_replacement(
            heap,
            interner,
            object,
            index_args,
            raw[raw.len() - 1],
            caller_env,
        )? {
            return Ok(replaced);
        }
        // GNU's historical wording is matrix-specific exactly for the
        // two-subscript arity mismatch; other dimension mismatches use the
        // unqualified array diagnostic.
        if index_args.len() == 2 {
            return Err(EvalError::TypeError("incorrect number of subscripts on matrix").into());
        }
        return Err(EvalError::TypeError("incorrect number of subscripts").into());
    }

    let index = if missing_subscript_arg(heap, interner, raw[1]) {
        // `x[] <- value` selects every position of x (0 positions when x is
        // zero-length so `numeric()[] <- character()` coerces without
        // erroneously selecting element 1).
        let n = vector_length(heap, object).unwrap_or(0);
        if n == 0 {
            heap.alloc(RObject::Integer(Vec::new()))
        } else {
            heap.alloc(RObject::Logical(vec![1]))
        }
    } else {
        let index = eval(heap, interner, raw[1], caller_env)?;
        let index = force_if_promise(heap, interner, index)?;
        materialize_operand(heap, index)?
    };
    roots.protect(index);
    let value = eval(heap, interner, raw[2], caller_env)?;
    let value = force_if_promise(heap, interner, value)?;
    let value = materialize_operand(heap, value)?;
    subset_replace(heap, interner, object, index, value, caller_env)
}

/// `[[<-(x, index, value)` — GNU's single-element replacement: lists replace,
/// extend or delete by numeric or character index exactly as do_subassign2;
/// atomic vectors replace one element with coercion, extending by at most
/// one position; environments define through reference semantics exactly
/// as `$<-` does. NULL values delete list elements rather than storing
/// the null constant.
pub fn subset2_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal genericity exactly — the single replacement dispatches
    // its `[[<-.class` method before the default arrangement applies.
    let raw = raw_args(heap, args);
    if raw.len() >= 3
        && let Some(dispatched) =
            replace_s3_dispatch(heap, interner, args, &raw, caller_env, "[[<-.")?
    {
        return Ok(dispatched);
    }
    if raw.len() == 3 && raw[1] == ValueId::MISSING {
        let target = eval(heap, interner, raw[0], caller_env)?;
        let object = force_if_promise(heap, interner, target)?;
        return Err(signal_missing_subscript_error(
            heap, interner, object, caller_env,
        ));
    }
    let operands = eval_args_up_to(heap, interner, args, caller_env, raw.len().max(3))?;
    if operands.len() < 3 {
        return Err(EvalError::TypeError("[[<- requires at least 3 arguments").into());
    }
    let object = force_if_promise(heap, interner, operands[0])?;
    let value = force_if_promise(heap, interner, *operands.last().unwrap())?;
    let mut index = force_if_promise(heap, interner, operands[1])?;
    // A symbol selects by its print name for [[<- (PR 17314). Normalize
    // before resolving the slot so atomic replacement uses the same name.
    if operands.len() == 3
        && let Some(RObject::Symbol { name, .. }) = heap.object(index)
    {
        if matches!(heap.object(object), Some(RObject::Environment { .. })) {
            return Err(EvalError::TypeError("wrong args for environment subassignment").into());
        }
        let text = interner.symbol_name(*name).to_owned();
        index = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
    }
    if operands.len() > 3 {
        let dims: Vec<usize> = match get_attrib(heap, interner, object, "dim") {
            Some(dim) => match heap.object(dim) {
                Some(RObject::Integer(v)) => v.iter().map(|d| *d as usize).collect(),
                Some(RObject::Real(v)) => v.iter().map(|d| *d as usize).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let nsubs = operands.len() - 2;
        if nsubs != dims.len() {
            return Err(EvalError::TypeError("incorrect number of subscripts").into());
        }
        let dn_parts: Vec<ValueId> = match get_attrib(heap, interner, object, "dimnames") {
            Some(dn) => match heap.object(dn) {
                Some(RObject::List(parts)) => parts.clone(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let mut linear = 0usize;
        let mut stride = 1usize;
        for (k, &dim_len) in dims.iter().enumerate() {
            let sub = force_if_promise(heap, interner, operands[1 + k])?;
            let pos0 = match heap.object(sub) {
                Some(RObject::Integer(v)) => {
                    if v.is_empty() {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if v.len() > 1 {
                        return Err(EvalError::Condition(
                            "attempt to select more than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    let idx = v[0];
                    if idx == r_core::object::NA_INTEGER {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    if idx == 0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if idx > 0 {
                        (idx - 1) as usize
                    } else {
                        let excluded = idx.unsigned_abs() as usize;
                        let remaining = if excluded <= dim_len {
                            dim_len - 1
                        } else {
                            dim_len
                        };
                        if remaining == 0 {
                            return Err(EvalError::Condition(
                                "attempt to select less than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if remaining > 1 {
                            return Err(EvalError::Condition(
                                "attempt to select more than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        // Exactly one position remains in 0..dim_len.
                        if excluded == 1 { 1 } else { 0 }
                    }
                }
                Some(RObject::Real(v)) => {
                    if v.is_empty() {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if v.len() > 1 {
                        return Err(EvalError::Condition(
                            "attempt to select more than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    let x = v[0];
                    if x.is_nan() {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    let t = x.trunc();
                    if t == 0.0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    if t > 0.0 {
                        if t > dim_len as f64 {
                            return Err(EvalError::Condition(
                                "subscript out of bounds".to_string(),
                            )
                            .into());
                        }
                        (t as usize) - 1
                    } else {
                        let abs_t = -t;
                        let in_range = abs_t <= dim_len as f64;
                        let remaining = if in_range { dim_len - 1 } else { dim_len };
                        if remaining == 0 {
                            return Err(EvalError::Condition(
                                "attempt to select less than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if remaining > 1 {
                            return Err(EvalError::Condition(
                                "attempt to select more than one element in get1index".to_string(),
                            )
                            .into());
                        }
                        if abs_t == 1.0 { 1 } else { 0 }
                    }
                }
                Some(RObject::Logical(v)) => {
                    if v.len() != 1 {
                        return Err(EvalError::Condition(
                            if v.is_empty() {
                                "attempt to select less than one element in get1index"
                            } else {
                                "attempt to select more than one element in get1index"
                            }
                            .to_string(),
                        )
                        .into());
                    }
                    if v[0] == r_core::object::NA_INTEGER {
                        return Err(EvalError::Condition(
                            "[[ ]] subscript out of bounds".to_string(),
                        )
                        .into());
                    }
                    if v[0] == 0 {
                        return Err(EvalError::Condition(
                            "attempt to select less than one element in get1index".to_string(),
                        )
                        .into());
                    }
                    0
                }
                Some(RObject::String(v)) if v.len() == 1 => {
                    let wanted = interner.string_text(v[0]).to_string();
                    let margin_names = dn_parts
                        .get(k)
                        .copied()
                        .map(|id| string_vec(heap, interner, id))
                        .unwrap_or_default();
                    margin_names
                        .iter()
                        .position(|s| s == &wanted)
                        .ok_or(EvalError::Condition("subscript out of bounds".to_string()))?
                }
                _ => return Err(EvalError::TypeError("invalid subscript type").into()),
            };
            if pos0 >= dim_len {
                return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
            }
            linear += pos0 * stride;
            stride *= dim_len;
        }
        index = heap.alloc(RObject::Integer(vec![(linear + 1) as i32]));
    }
    // Walk a recursive [[<- path one level at a time. Keep each parent
    // alive across dispatch, then rebuild in reverse without consuming
    // native stack or copying the remaining subscript at each step.
    let idx_len = vector_length(heap, index).unwrap_or(0);
    if idx_len > 1
        && matches!(
            heap.object(object),
            Some(
                RObject::List(_)
                    | RObject::Expression(_)
                    | RObject::Pairlist { .. }
                    | RObject::Language { .. }
            )
        )
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(index);
        roots.protect(value);
        let mut parent = roots.protect(object);
        heap.check_allocation(idx_len, size_of::<(ValueId, ValueId)>())?;
        let mut path = Vec::new();
        let arguments = |heap: &mut Heap, parent: ValueId, key: ValueId, replacement: ValueId| {
            let mut args = ValueId::NIL;
            for actual in [replacement, key, parent] {
                let car = heap.alloc(RObject::Promise {
                    expr: actual,
                    env: caller_env,
                    value: actual,
                });
                args = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: args,
                    tag: ValueId::NIL,
                });
            }
            args
        };
        for i in 0..idx_len {
            heap.check_numerical_limits()?;
            let key = roots.protect(extract_elements(heap, interner, index, &[i])?);
            path.push((parent, key));
            if i + 1 < idx_len {
                let child =
                    subset::recursive_index_step(heap, interner, parent, index, i, 0, caller_env);
                // GNU vectorIndex reports a missing parent against the
                // replacement call itself. Keep a diagnostic call distinct
                // from the setter rewritten to assignment syntax on unwind.
                if matches!(child, Err(RSignal::Error(EvalError::Condition(_))))
                    && heap.conditions.error_call == ValueId::NIL
                    && let Some((setter, _)) = heap.eval.replacement_call
                    && setter == heap.eval.primitive_call
                    && let Some(call @ RObject::Language { .. }) = heap.object(setter).cloned()
                {
                    let call = heap.alloc(call);
                    r_core::eval::set_error_call(heap, interner, call);
                }
                parent = roots.protect(child?);
            }
        }
        let mut updated = value;
        for (parent, key) in path.into_iter().rev() {
            let step = heap.eval.eval_roots.frame();
            let args = step.protect(arguments(heap, parent, key, updated));
            updated = roots.protect(subset2_assign_primitive(heap, interner, args, caller_env)?);
        }
        return Ok(updated);
    }

    // OneIndex selects exactly one element. Only a two-element
    // target can use a negative index to select its complement.
    let length = vector_length(heap, object).unwrap_or(0);
    if matches!(
        heap.object(object),
        Some(
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
        )
    ) {
        match vector_length(heap, value).unwrap_or(1) {
            0 => return Err(EvalError::TypeError("replacement has length zero").into()),
            1 => {}
            _ => {
                return Err(EvalError::TypeError(
                    "more elements supplied than there are to replace",
                )
                .into());
            }
        }
    }
    if idx_len == 0 {
        return Err(
            EvalError::TypeError("attempt to select less than one element in OneIndex").into(),
        );
    }
    if idx_len > 1 {
        return Err(
            EvalError::TypeError("attempt to select more than one element in vectorIndex").into(),
        );
    }
    enum Slot {
        Num(i64),
        Name(r_core::intern::InternedStr),
    }
    let slot = match heap.object(index) {
        Some(RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_)) => {
            let (number, origin) = match heap.object(index) {
                Some(RObject::Real(values)) => (values[0], "OneIndex <real>"),
                Some(RObject::Integer(values) | RObject::Logical(values)) => {
                    (f64::from(values[0]), "integerOneIndex")
                }
                _ => unreachable!(),
            };
            if number.is_nan() {
                return Err(EvalError::TypeError("[[ ]] subscript out of bounds").into());
            }
            // OneIndex subtracts one in floating point before converting
            // the offset. Preserve this order beyond exact integer precision.
            // NULL deletion outside a list is a no-op, even on Wasm where
            // these offsets cannot be represented as usize.
            if number > (1u64 << 52) as f64
                && !matches!(heap.object(object), Some(RObject::Environment { .. }))
            {
                if value == ValueId::NIL && matches!(heap.object(object), Some(RObject::List(_))) {
                    return Ok(object);
                }
                let offset = (number - 1.0) as i64;
                let requested = offset.checked_add(1).ok_or(EvalError::TypeError(
                    "negative length vectors are not allowed",
                ))?;
                return Err(EvalError::Condition(format!(
                    "cannot allocate vector of length {requested}"
                ))
                .into());
            }
            let selected = if number >= 1.0 {
                number as i64
            } else if number > -1.0 || length < 2 {
                return Err(EvalError::Condition(format!(
                    "attempt to select less than one element in {origin}"
                ))
                .into());
            } else if length == 2 && number > -3.0 {
                3 + number as i64
            } else {
                return Err(EvalError::Condition(format!(
                    "attempt to select more than one element in {origin}"
                ))
                .into());
            };
            if number < 1.0 || matches!(heap.object(index), Some(RObject::Logical(_))) {
                index = heap.alloc(RObject::Integer(vec![selected as i32]));
            }
            Slot::Num(selected)
        }
        Some(RObject::String(values)) => Slot::Name(values[0]),
        _ => return Err(EvalError::TypeError("unsupported [[<- index").into()),
    };

    // Environments define by name through reference semantics — GNU's
    // environment [[<- exactly as its $<-.
    if let Some(RObject::Environment { .. }) = heap.object(object) {
        let name = match slot {
            Slot::Name(id) => interner.string_text(id).to_string(),
            Slot::Num(_) => {
                return Err(EvalError::TypeError("environment [[<- requires a name").into());
            }
        };
        let sym = interner.intern_symbol(&name);
        r_core::env::define(heap, object, sym, value).map_err(|error| {
            RSignal::Error(EvalError::Condition(
                error.message(interner.symbol_name(sym)),
            ))
        })?;
        return Ok(object);
    }

    let is_null_value = value == ValueId::NIL;
    let value = if !is_null_value && let Some((nrow, _)) = data_frame_shape(heap, interner, object)
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        prepare_df_column(heap, interner, value, nrow, caller_env)?
    } else {
        value
    };

    if let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(object) {
        let is_expression = matches!(heap.object(object), Some(RObject::Expression(_)));
        if is_expression && !is_null_value {
            match heap.object(value) {
                Some(RObject::List(_)) => {
                    return Err(EvalError::Condition(
                        "incompatible types (from expression to list) in [[ assignment".to_string(),
                    )
                    .into());
                }
                Some(RObject::Raw(_) | RObject::Closure { .. } | RObject::Environment { .. }) => {
                    let ty = types::type_name(heap, value);
                    return Err(EvalError::Condition(format!(
                        "incompatible types (from expression to {ty}) in subassignment type fix"
                    ))
                    .into());
                }
                _ => {}
            }
        }
        let items = items.clone();
        let empty_id = interner.intern_string("");
        let source_names = get_attrib(heap, interner, object, "names");
        let mut names = match source_names.and_then(|id| heap.object(id)) {
            Some(RObject::String(entries)) => entries.clone(),
            _ => vec![empty_id; items.len()],
        };
        if names.len() < items.len() {
            names.resize(items.len(), empty_id);
        }
        let mut new_items = items;
        match slot {
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let pos = usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                if pos < new_items.len() {
                    if is_null_value {
                        new_items.remove(pos);
                        names.remove(pos);
                    } else {
                        new_items[pos] = value;
                    }
                } else if !is_null_value {
                    let len = pos
                        .checked_add(1)
                        .ok_or(EvalError::TypeError("allocation is too large"))?;
                    grow_replacement(
                        heap,
                        &mut new_items,
                        len,
                        ValueId::NIL,
                        size_of::<r_core::intern::InternedStr>(),
                    )?;
                    grow_replacement(heap, &mut names, len, empty_id, 0)?;
                    new_items[pos] = value;
                }
            }
            Slot::Name(name_id) => {
                let native = heap.io.native_encoding;
                let wanted_key = matching::string_match_key(interner, name_id, native);
                match names.iter().position(|n| {
                    !interner.string_bytes(*n).is_empty()
                        && matching::string_match_key(interner, *n, native) == wanted_key
                }) {
                    Some(pos) => {
                        if is_null_value {
                            new_items.remove(pos);
                            names.remove(pos);
                        } else {
                            new_items[pos] = value;
                        }
                    }
                    None => {
                        if !is_null_value {
                            new_items.push(value);
                            names.push(name_id);
                        }
                    }
                }
            }
        }
        let result = if is_expression {
            heap.alloc(RObject::Expression(new_items))
        } else {
            heap.alloc(RObject::List(new_items))
        };
        // Deleting the final named element retains names=character(0).
        let has_names =
            source_names.is_some() || names.iter().any(|n| !interner.string_bytes(*n).is_empty());
        let names_vec = if has_names {
            Some(heap.alloc(RObject::String(names)))
        } else {
            None
        };
        let mut out = result;
        let source_chain = heap
            .get(object)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        let mut chain_entries: Vec<(String, ValueId)> = Vec::new();
        let mut cursor = source_chain;
        for _ in 0..10_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                        chain_entries.push((interner.symbol_name(*name).to_string(), *car));
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        let mut saw_names = false;
        for (attr_name, av) in chain_entries {
            if attr_name == "names" {
                saw_names = true;
                if let Some(nv) = names_vec {
                    out = copy_with_attrib(heap, interner, out, "names", nv)
                        .map_err(RSignal::from)?;
                }
            } else {
                out =
                    copy_with_attrib(heap, interner, out, &attr_name, av).map_err(RSignal::from)?;
            }
        }
        if !saw_names && let Some(nv) = names_vec {
            out = copy_with_attrib(heap, interner, out, "names", nv).map_err(RSignal::from)?;
        }
        return Ok(out);
    }

    // NULL object: element replacement materializes the minimal list GNU
    // grows from nothing — numeric positions padding with NULL and character
    // positions carrying their name. Assigning NULL deletes nothing and
    // therefore leaves NULL itself exactly as do_subassign2 arranges.
    if object == ValueId::NIL {
        if is_null_value {
            return Ok(ValueId::NIL);
        }
        match slot {
            Slot::Name(name) => {
                let result = heap.alloc(RObject::List(vec![value]));
                let interned = vec![name];
                let names_vec = heap.alloc(RObject::String(interned));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let len = usize::try_from(n)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                let mut items = Vec::new();
                grow_replacement(heap, &mut items, len, ValueId::NIL, 0)?;
                items[len - 1] = value;
                return Ok(heap.alloc(RObject::List(items)));
            }
        }
    }

    // GNU's language lattice exactly — calls decomposing into head and
    // argument elements exactly as the pairlist arrangement arranges, NULL
    // deletion rebuilding the call without the element exactly as the
    // list arrangement arranges, the object's attributes carrying across.
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(object).cloned() {
        let mut elements: Vec<ValueId> = vec![car];
        let mut tags: Vec<ValueId> = Vec::new();
        let mut cursor = cdr;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist {
                    car,
                    cdr: next,
                    tag,
                }) => {
                    elements.push(*car);
                    tags.push(*tag);
                    cursor = *next;
                }
                _ => break,
            }
        }
        let is_null_value = value == ValueId::NIL;
        let (pos, new_tag) = match slot {
            Slot::Num(0) => return Ok(object),
            Slot::Num(n) if n < 0 => return Err(EvalError::TypeError("negative [[<- index").into()),
            Slot::Num(n) => (
                usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?,
                ValueId::NIL,
            ),
            Slot::Name(name) => {
                let text = interner.string_text(name).to_owned();
                let position = tags.iter().position(|tag| matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == text));
                match position {
                    Some(i) => (i + 1, ValueId::NIL),
                    None => {
                        let sym = interner.intern_symbol(&text);
                        (
                            elements.len(),
                            evaluation::name_sym_obj(heap, interner, sym),
                        )
                    }
                }
            }
        };
        if pos < elements.len() {
            if is_null_value {
                elements.remove(pos);
                if pos > 0 && pos - 1 < tags.len() {
                    tags.remove(pos - 1);
                }
            } else {
                elements[pos] = value;
            }
        } else if !is_null_value {
            let count = pos
                .checked_add(1)
                .ok_or(EvalError::TypeError("allocation is too large"))?;
            let bytes = size_of::<RObject>() + 2 * size_of::<ValueId>();
            heap.check_allocation(count, bytes)?;
            if count > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
                return Err(EvalError::TypeError("allocation is too large").into());
            }
            elements.resize(pos, ValueId::NIL);
            tags.resize(pos - 1, ValueId::NIL);
            elements.push(value);
            tags.push(new_tag);
        }
        let Some(&head) = elements.first() else {
            return Ok(ValueId::NIL);
        };
        let mut chain = ValueId::NIL;
        // The pairlist tags are the call's argument names, not a names
        // attribute. Rebuilding without them silently turns weights=
        // into positional data= in model.frame construction, so they
        // ride element replacement exactly as GNU's LANGSXP cells do.
        for (index, item) in elements[1..].iter().enumerate().rev() {
            let tag = tags.get(index).copied().unwrap_or(ValueId::NIL);
            chain = heap.alloc(RObject::Pairlist {
                car: *item,
                cdr: chain,
                tag,
            });
        }
        let result = heap.alloc(RObject::Language {
            car: head,
            cdr: chain,
            tag: ValueId::NIL,
        });
        // The attribute chain copies across exactly as GNU's
        // replacement arranges — the terms lattice riding it.
        let original_chain = heap.get(object).map(|s| s.attrib).unwrap_or(ValueId::NIL);
        if let Some(slot_ref) = heap.get_mut(result) {
            slot_ref.attrib = original_chain;
        }
        return Ok(result);
    }

    // Pairlist [[<- replacement: replace/extend/delete cells while preserving
    // pairlist storage and existing attributes (such as dim/dimnames).
    if matches!(heap.object(object), Some(RObject::Pairlist { .. })) {
        let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
        let mut cursor = object;
        while let Some((car, next, tag)) = pairlist_parts(heap, cursor) {
            cells.push((car, tag));
            if next == ValueId::NIL {
                break;
            }
            cursor = next;
        }
        let has_dim = get_attrib(heap, interner, object, "dim").is_some();
        match slot {
            Slot::Num(n) => {
                if n < 1 {
                    return Err(EvalError::TypeError("negative [[<- index").into());
                }
                let pos = usize::try_from(n - 1)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                if pos < cells.len() {
                    if is_null_value && !has_dim {
                        cells.remove(pos);
                    } else {
                        cells[pos].0 = value;
                    }
                } else if !is_null_value {
                    let len = pos
                        .checked_add(1)
                        .ok_or(EvalError::TypeError("allocation is too large"))?;
                    grow_replacement(
                        heap,
                        &mut cells,
                        len,
                        (ValueId::NIL, ValueId::NIL),
                        size_of::<RObject>(),
                    )?;
                    cells[pos].0 = value;
                }
            }
            Slot::Name(name) => {
                let hit = cells.iter().position(|(_, tag)| {
                    matches!(heap.object(*tag), Some(RObject::Symbol { name: s, .. }) if interner.symbol_name(*s) == interner.string_text(name))
                });
                match hit {
                    Some(pos) => {
                        if is_null_value && !has_dim {
                            cells.remove(pos);
                        } else {
                            cells[pos].0 = value;
                        }
                    }
                    None if !is_null_value => {
                        let name_text = interner.string_text(name).to_string();
                        let sym = interner.intern_symbol(&name_text);
                        let tag = heap.alloc(RObject::Symbol {
                            name: sym,
                            value: ValueId::NIL,
                            internal: ValueId::NIL,
                        });
                        cells.push((value, tag));
                    }
                    None => {}
                }
            }
        }
        let mut result = ValueId::NIL;
        for (car, tag) in cells.into_iter().rev() {
            result = heap.alloc(RObject::Pairlist {
                car,
                cdr: result,
                tag,
            });
        }
        if result != ValueId::NIL
            && let Some(original_chain) = heap.get(object).map(|slot| slot.attrib)
            && original_chain != ValueId::NIL
            && let Some(slot_ref) = heap.get_mut(result)
        {
            slot_ref.attrib = original_chain;
        }
        return Ok(result);
    }

    // Atomic vectors: single-element replacement with coercion — reuse the
    // [<- core, which already implements GNU's rank promotion and recycling
    // for exactly one position.
    let length = vector_length(heap, object);
    if length.is_some() {
        return subset_replace(heap, interner, object, index, value, caller_env);
    }

    Err(EvalError::TypeError("[[<- requires a list, vector or environment").into())
}

/// GNU's single-bracket list coercion atomizes a zero-argument call when
/// it becomes one replacement element: the inserted value is the call head
/// rather than the one-node language object. This applies across list,
/// pairlist and expression targets; double-bracket replacement deliberately
/// preserves the zero-argument call itself.
fn single_bracket_replacement_element(heap: &Heap, value: ValueId) -> ValueId {
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value)
        && *cdr == ValueId::NIL
    {
        return *car;
    }
    value
}

/// GNU converts an atomic vector to a list or expression before writing.
/// Only list conversion retains names. Neither restores dimensions, class
/// or other attributes from the source vector.
fn promoted_container(heap: &Heap, source: ValueId, result: ValueId) -> bool {
    matches!(
        heap.object(result),
        Some(RObject::List(_) | RObject::Expression(_))
    ) && matches!(
        heap.object(source),
        Some(
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
                | RObject::Altrep(_)
        )
    )
}

/// Perform linear replacement and preserve attributes on ordinary vector writes.
pub fn subset_replace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU do_subassign returns before resolving a growth index when
    // both vectors are empty and no atomic promotion can be required.
    // Keep this outside the shared [[<- core, which must select a slot.
    if object == ValueId::NIL && value == ValueId::NIL {
        return Ok(object);
    }
    if vector_length(heap, value) == Some(0)
        && (object == ValueId::NIL || vector_length(heap, object) == Some(0))
        && let (Some(lhs), Some(rhs)) = (heap.object(object), heap.object(value))
        && (object == ValueId::NIL
            || std::mem::discriminant(lhs) == std::mem::discriminant(rhs)
            || matches!(rhs, RObject::List(_) | RObject::Expression(_)))
    {
        return Ok(object);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(object);
    roots.protect(index);
    roots.protect(value);
    let mut out = subset_replace_core(heap, interner, object, index, value, caller_env)?;
    if promoted_container(heap, object, out) {
        return Ok(out);
    }
    // Extending a vector through a linear subscript invalidates both
    // array attributes. Copy dimensions only for shape-preserving writes.
    let same_length = vector_length(heap, out) == vector_length(heap, object);
    for aname in ["dim", "dimnames", "levels", "class", "names"] {
        if !same_length && matches!(aname, "dim" | "dimnames") {
            continue;
        }
        if get_attrib(heap, interner, out, aname).is_none()
            && let Some(avalue) = get_attrib(heap, interner, object, aname)
        {
            out = copy_with_attrib(heap, interner, out, aname, avalue).unwrap_or(out);
        }
    }
    // VectorAssign mutates a duplicate of the object, so custom attributes
    // survive replacement untouched. copyMostAttrib excludes only the
    // shape/name triplet handled above; user attributes such as note are
    // not part of the factor/class fast list and must ride across too.
    let source_chain = heap
        .get(object)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut cursor = source_chain;
    for _ in 0..10_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let step = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        let Some((car, next, tag)) = step else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let attr_name = interner.symbol_name(*name).to_string();
            if !matches!(attr_name.as_str(), "names" | "dim" | "dimnames")
                && get_attrib(heap, interner, out, &attr_name).is_none()
            {
                out = copy_with_attrib(heap, interner, out, &attr_name, car).unwrap_or(out);
            }
        }
        cursor = next;
    }
    Ok(out)
}

/// Convert a call to the generic-vector form replacement uses, exposing
/// LANGSXP node tags as the names attribute exactly as GNU's pairlist
/// coercion arranges.
fn language_to_tagged_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
) -> Result<ValueId, EvalError> {
    let elements = language_elements(heap, object);
    let list_form = heap.alloc(RObject::List(elements));
    let mut tag_texts: Vec<String> = Vec::new();
    if let Some(RObject::Language { cdr, tag, .. }) = heap.object(object).cloned() {
        tag_texts.push(match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        });
        let mut cursor = cdr;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                    tag_texts.push(match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    });
                    cursor = *next;
                }
                _ => break,
            }
        }
    }
    if tag_texts.iter().any(|name| !name.is_empty()) {
        let interned: Vec<_> = tag_texts
            .iter()
            .map(|name| interner.intern_string(name))
            .collect();
        let names_obj = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, list_form, "names", names_obj);
    }
    Ok(list_form)
}

fn subset_replace_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU treats a call as its tagged generic-vector decomposition for
    // replacement. Character indices therefore append genuinely named
    // arguments rather than positional trailing cells.
    if matches!(heap.object(object), Some(RObject::Language { .. })) {
        let tagged = language_to_tagged_list(heap, interner, object)?;
        let replaced = subset_replace_core(heap, interner, tagged, index, value, caller_env)?;
        // Empty extraction can return NULL. Replacement must preserve
        // a head for the resulting call, even when every slot was deleted.
        if matches!(heap.object(replaced), Some(RObject::List(items)) if items.is_empty()) {
            return Err(EvalError::TypeError(
                "result is zero-length and so cannot be a language object",
            )
            .into());
        }
        return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
    }
    // Pairlist replacement uses the same generic-vector decomposition as
    // pairlist subsetting exactly as GNU: tags become names, replacement
    // answers a list rather than reconstructing a dotted-pair spine.
    let object = if matches!(heap.object(object), Some(RObject::Pairlist { .. })) {
        let mut elements = Vec::new();
        let mut tag_texts = Vec::new();
        let mut cursor = object;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
                break;
            };
            elements.push(car);
            tag_texts.push(match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            cursor = cdr;
        }
        let list_form = heap.alloc(RObject::List(elements));
        if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            copy_with_attrib(heap, interner, list_form, "names", names_obj)
                .map_err(|_e| EvalError::TypeError("names attach"))?
        } else {
            list_form
        }
    } else {
        object
    };
    // Coordinate-matrix replacement resolves through the shared matrix
    // index discipline exactly as GNU — the positions then flowing
    // through the ordinary typed machinery.
    if let Some(coords) = coordinate_positions(heap, interner, object, index)? {
        let rewritten: Vec<i32> = coords
            .iter()
            .map(|p| {
                if *p == usize::MAX {
                    r_core::object::NA_INTEGER
                } else {
                    *p as i32 + 1
                }
            })
            .collect();
        let rewritten_id = heap.alloc(RObject::Integer(rewritten));
        return subset_replace_core(heap, interner, object, rewritten_id, value, caller_env);
    }
    // GNU's character replacement exactly: indices resolve against the
    // names attribute progressively — each unmatched name extends the
    // vector once, duplicates within the same call resolving into the
    // slot the first occurrence created. The rewritten integer index
    // then flows through the ordinary machinery, the grown names
    // attaching to the result.
    if let Some(RObject::String(values)) = heap.object(index) {
        let index_ids = values.clone();
        let empty_id = interner.intern_string("");
        let native = heap.io.native_encoding;
        let mut names: Vec<r_core::intern::InternedStr> =
            match get_attrib(heap, interner, object, "names") {
                Some(id) => match heap.object(id) {
                    Some(RObject::String(entries)) => entries.clone(),
                    _ => Vec::new(),
                },
                None => {
                    // For a 1D array without `names`, GNU R resolves character
                    // subscripts against `dimnames[[1]]` (PR#18936).
                    let is_1d = get_attrib(heap, interner, object, "dim").is_some_and(|dim_id| {
                        matches!(
                            heap.object(dim_id),
                            Some(RObject::Integer(d)) if d.len() == 1
                        )
                    });
                    if is_1d {
                        get_attrib(heap, interner, object, "dimnames")
                            .and_then(|dn_id| match heap.object(dn_id) {
                                Some(RObject::List(parts)) => parts.first().copied(),
                                _ => None,
                            })
                            .and_then(|first| match heap.object(first) {
                                Some(RObject::String(entries)) => Some(entries.clone()),
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                }
            };
        let base_length = vector_length(heap, object).unwrap_or(0);
        if names.len() < base_length {
            names.resize(base_length, empty_id);
        }
        let mut positions: Vec<i32> = Vec::new();
        let mut cur_len = base_length;
        let mut grew = false;
        for id in &index_ids {
            // Replacement names are not extraction subscripts: NA and the
            // empty string are both valid new-name payloads in GNU. Empty
            // existing names still never match (so empty appends another
            // empty name), while NA names do match existing NA names.
            let wanted_key = matching::string_match_key(interner, *id, native);
            match names.iter().position(|n| {
                !interner.string_bytes(*n).is_empty()
                    && matching::string_match_key(interner, *n, native) == wanted_key
            }) {
                Some(pos) => positions.push(pos as i32 + 1),
                None => {
                    positions.push(cur_len as i32 + 1);
                    if names.len() <= cur_len {
                        names.resize(cur_len + 1, empty_id);
                    }
                    names[cur_len] = *id;
                    cur_len += 1;
                    grew = true;
                }
            }
        }
        let rewritten = heap.alloc(RObject::Integer(positions));
        let result = subset_replace(heap, interner, object, rewritten, value, caller_env)?;
        if grew {
            let names_vec = heap.alloc(RObject::String(names));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Resolve positions exactly as subsetting does, but out-of-range
    // positive indices extend rather than pad-NA-read.
    // GNU's NULL lattice exactly — assignment into NULL creating a fresh
    // vector of the replacement's type exactly as subscript.c arranges.
    let object =
        if matches!(heap.object(object), Some(RObject::Nil) | None) || object == ValueId::NIL {
            if vector_length(heap, value) == Some(0) {
                return Ok(ValueId::NIL);
            }
            match heap.object(value) {
                Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
                Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
                Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
                Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
                Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(Vec::new())),
                Some(RObject::Raw(_)) => heap.alloc(RObject::Raw(Vec::new())),
                Some(RObject::List(_)) => heap.alloc(RObject::List(Vec::new())),
                _ => object,
            }
        } else {
            object
        };
    let length =
        vector_length(heap, object).ok_or(EvalError::TypeError("replacement requires a vector"))?;
    enum Positions {
        Replace(Vec<usize>, usize),
    }
    let positions = match heap.object(index) {
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let values = values.clone();
            let is_logical = matches!(heap.object(index), Some(RObject::Logical(_)));
            if !is_logical
                && values
                    .iter()
                    .any(|&v| v < 0 && v != r_core::object::NA_INTEGER)
            {
                check_negative_subscripts(&values)?;
            }
            if values.contains(&r_core::object::NA_INTEGER)
                && vector_length(heap, value).is_some_and(|n| n > 1)
            {
                return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
            }
            if is_logical {
                let mut out = Vec::new();
                let extent = if values.is_empty() {
                    0
                } else {
                    length.max(values.len())
                };
                for i in 0..extent {
                    let flag = values[i % values.len()];
                    if flag != 0 && flag != r_core::object::NA_INTEGER {
                        out.push(i);
                    }
                }
                Positions::Replace(out, values.len())
            } else if values
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                let excluded: Vec<usize> = values
                    .iter()
                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                    .map(|v| (-*v - 1) as usize)
                    .collect();
                Positions::Replace((0..length).filter(|i| !excluded.contains(i)).collect(), 0)
            } else {
                Positions::Replace(
                    values
                        .iter()
                        .filter(|v| **v > 0)
                        .map(|v| (*v - 1) as usize)
                        .collect(),
                    0,
                )
            }
        }
        Some(RObject::Real(values)) => {
            // An index beyond the integer range would grow the target past
            // what can be allocated; GNU reports the allocation failure
            // rather than saturating the subscript.
            if let Some(huge) = values.iter().find(|v| **v >= i32::MAX as f64 + 1.0) {
                return Err(EvalError::Condition(format!(
                    "cannot allocate vector of length {}",
                    *huge as i64
                ))
                .into());
            }
            let truncs: Vec<i32> = values
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *v as i32
                    }
                })
                .collect();
            let truncated = heap.alloc(RObject::Integer(truncs));
            return subset_replace(heap, interner, object, truncated, value, caller_env);
        }
        // GNU's NULL index exactly — subscript.c's null subscript selects
        // nothing, the replacement a no-op returning the target unchanged.
        Some(RObject::Nil) | None => Positions::Replace(Vec::new(), 0),
        _ => return Err(EvalError::TypeError("unsupported replacement index").into()),
    };
    let Positions::Replace(positions, minimum_length) = positions;
    if positions.is_empty() && !promoted_container(heap, object, value) {
        // Empty selections skip recycling but still reach SubassignTypeFix.
        // A list coerces the RHS to a list, even when it needs no cells.
        let empty_rank = |id| match heap.object(id) {
            Some(RObject::Altrep(provider)) => match provider.logical_type() {
                r_core::object::AltrepLogicalType::Logical => Some(0),
                r_core::object::AltrepLogicalType::Integer => Some(1),
                r_core::object::AltrepLogicalType::Real => Some(2),
                r_core::object::AltrepLogicalType::Unknown => None,
            },
            _ => rank(heap, id),
        };
        match (heap.object(object), heap.object(value)) {
            (Some(RObject::List(_) | RObject::Expression(_)), Some(RObject::Symbol { .. })) => {
                return Err(EvalError::TypeError(
                    "'symbol' object cannot be coerced to type 'list'",
                )
                .into());
            }
            (
                Some(RObject::List(_)),
                Some(
                    RObject::Closure { .. }
                    | RObject::Primitive(_)
                    | RObject::WeakRef { .. }
                    | RObject::External(_),
                ),
            ) => {
                let source = assignment_type(heap, value);
                return Err(EvalError::Condition(format!(
                    "cannot coerce type '{source}' to vector of type 'list'"
                ))
                .into());
            }
            (Some(RObject::List(_)), _) if types::type_name(heap, value) == "environment" => {
                return Err(
                    EvalError::TypeError("environments cannot be coerced to other types").into(),
                );
            }
            (Some(RObject::List(_)), _)
            | (_, Some(RObject::List(_) | RObject::Expression(_) | RObject::Nil))
            | (Some(RObject::Raw(_)), Some(RObject::Raw(_)))
            | (
                Some(RObject::Expression(_)),
                Some(RObject::Language { .. } | RObject::Pairlist { .. } | RObject::S4Object),
            ) => return Ok(object),
            (Some(RObject::Expression(_)), _) if empty_rank(value).is_some() => return Ok(object),
            _ if value == ValueId::NIL => return Ok(object),
            _ => {}
        }
        let (Some(a), Some(b)) = (empty_rank(object), empty_rank(value)) else {
            return incompatible_assignment(heap, object, value);
        };
        if b > a {
            let coerced = match b {
                1 => coerce_integer(heap, interner, object, caller_env),
                2 => coerce_real(heap, interner, object),
                3 => {
                    let reals = reals_of_value(heap, object).unwrap_or_default();
                    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
                    let out: Vec<r_core::object::RComplex> = reals
                        .iter()
                        .map(|x| {
                            if x.is_nan() {
                                r_core::object::RComplex {
                                    r: na_real,
                                    i: na_real,
                                }
                            } else {
                                r_core::object::RComplex { r: *x, i: 0.0 }
                            }
                        })
                        .collect();
                    Ok(heap.alloc(RObject::Complex(out)))
                }
                4 => coerce_character(heap, interner, object),
                _ => Ok(object),
            }
            .unwrap_or(object);
            let mut result = coerced;
            for attr_name in ["dim", "dimnames", "names"] {
                if let Some(av) = get_attrib(heap, interner, object, attr_name) {
                    result =
                        copy_with_attrib(heap, interner, result, attr_name, av).unwrap_or(result);
                }
            }
            return Ok(result);
        }
        return Ok(object);
    }

    // With actual slots to replace, an empty vector cannot be recycled.
    // NULL has separate deletion semantics for lists and expressions.
    if !positions.is_empty() && value != ValueId::NIL && vector_length(heap, value) == Some(0) {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }

    // GNU coercion discipline: target and replacement normalize to their
    /// common numeric rank before replacement — logical < integer < real.
    /// The vector widens when the replacement ranks higher; the replacement
    /// coerces when the target ranks higher. Strings are outside the slice.
    fn rank(heap: &Heap, value: ValueId) -> Option<u32> {
        match heap.object(value) {
            Some(RObject::Logical(_)) => Some(0),
            Some(RObject::Integer(_)) => Some(1),
            Some(RObject::Real(_)) => Some(2),
            Some(RObject::Complex(_)) => Some(3),
            Some(RObject::String(_)) => Some(4),
            _ => None,
        }
    }
    fn coerce(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId, to: u32) -> ValueId {
        let na_int = r_core::object::NA_INTEGER;
        let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
        match (heap.object(value), to) {
            (Some(RObject::Logical(v)), 1) => {
                let out: Vec<i32> = v.clone();
                heap.alloc(RObject::Integer(out))
            }
            (Some(RObject::Logical(v)), 2) => {
                let out: Vec<f64> = v
                    .iter()
                    .map(|x| if *x == na_int { na_real } else { *x as f64 })
                    .collect();
                heap.alloc(RObject::Real(out))
            }
            (Some(RObject::Integer(v)), 2) => {
                let out: Vec<f64> = v
                    .iter()
                    .map(|x| if *x == na_int { na_real } else { *x as f64 })
                    .collect();
                heap.alloc(RObject::Real(out))
            }
            (Some(RObject::Logical(v)), 3) | (Some(RObject::Integer(v)), 3) => {
                let out: Vec<r_core::object::RComplex> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            }
                        } else {
                            r_core::object::RComplex {
                                r: *x as f64,
                                i: 0.0,
                            }
                        }
                    })
                    .collect();
                heap.alloc(RObject::Complex(out))
            }
            (Some(RObject::Real(v)), 3) => {
                let out: Vec<r_core::object::RComplex> = v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            r_core::object::RComplex {
                                r: na_real,
                                i: na_real,
                            }
                        } else {
                            r_core::object::RComplex { r: *x, i: 0.0 }
                        }
                    })
                    .collect();
                heap.alloc(RObject::Complex(out))
            }
            // Character widening exactly as GNU: logicals use their
            // TRUE/FALSE spellings rather than the integer codes, while NA
            // of either input type reads the NA string sentinel.
            (Some(RObject::Logical(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(if *x != 0 { "TRUE" } else { "FALSE" })
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Integer(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if *x == na_int {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&x.to_string())
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Real(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&r_core::print::format_real(*x))
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            (Some(RObject::Complex(v)), 4) => {
                let out: Vec<r_core::intern::InternedStr> = v
                    .iter()
                    .map(|x| {
                        if x.r.is_nan() {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&format!(
                                "{}{}{}i",
                                r_core::print::format_real(x.r),
                                if x.i >= 0.0 { "+" } else { "" },
                                r_core::print::format_real(x.i)
                            ))
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(out))
            }
            _ => value,
        }
    }
    // VectorAssign coerces a non-vector replacement through as.vector()
    // before the type lattice. This is observable for S4 objects with an
    // as.vector.<class> method: the method's data vector supplies the
    // replacement cells rather than the opaque object host. The primitive
    // lattice is entered with a pre-forced promise exactly as as.vector's
    // internal generic expects; method lookup starts at the global frame
    // for the user-visible implicit-method arrangement.
    let mut value = value;
    if rank(heap, object).is_some()
        && rank(heap, value).is_none()
        && get_attrib(heap, interner, value, "class").is_some()
    {
        let method_env = caller_env;
        let cell = heap.alloc(RObject::Promise {
            expr: value,
            env: method_env,
            value,
        });
        let node = heap.alloc(RObject::Pairlist {
            car: cell,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if let Ok(coerced) =
            crate::primitives::coercion::as_vector_builtin(heap, interner, node, method_env)
        {
            value = coerced;
        }
    }
    let (target_rank, replacement_rank) = match (rank(heap, object), rank(heap, value)) {
        (Some(a), Some(b)) => (a, b),
        _ => (0, 0),
    };
    let (object, value) = if target_rank > 0 || replacement_rank > 0 {
        let common = target_rank.max(replacement_rank);
        (
            coerce(heap, interner, object, common),
            coerce(heap, interner, value, common),
        )
    } else {
        (object, value)
    };

    // VectorAssign warns and recycles. Array margins reject a
    // mismatch before reaching this shared linear replacement path.
    if let Some(n) = vector_length(heap, value)
        && n > 0
        && !positions.len().is_multiple_of(n)
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        roots.protect(value);
        signal_warning(
            heap,
            interner,
            "number of items to replace is not a multiple of replacement length",
            caller_env,
        )?;
    }

    if promoted_container(heap, object, value) {
        let expression = matches!(heap.object(value), Some(RObject::Expression(_)));
        let names = if expression {
            None
        } else {
            get_attrib(heap, interner, object, "names")
        };
        let mut out = coercion::scalar_items(heap, object, names.is_some())?;
        let required = positions
            .iter()
            .max()
            .map_or(0, |m| m + 1)
            .max(minimum_length);
        let name_bytes = if names.is_some() {
            size_of::<r_core::intern::InternedStr>()
        } else {
            0
        };
        grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
        if let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(value) {
            for (pos, item) in positions.iter().zip(items.iter().cycle()) {
                out[*pos] = *item;
            }
        }
        if expression {
            return Ok(heap.alloc(RObject::Expression(out)));
        }
        let result = heap.alloc(RObject::List(out));
        if let Some(mut names) = names {
            if let Some(RObject::String(entries)) = heap.object(names)
                && entries.len() < required
            {
                let mut entries = entries.clone();
                grow_replacement(heap, &mut entries, required, interner.intern_string(""), 0)?;
                names = heap.alloc(RObject::String(entries));
            }
            return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
        }
        return Ok(result);
    }

    // GNU's attribute fidelity exactly: replacement preserves the
    // object's names through the reconstruction the typed path performs.
    let source_name_entries: Option<Vec<r_core::intern::InternedStr>> =
        match get_attrib(heap, interner, object, "names") {
            Some(id) => match heap.object(id) {
                Some(RObject::String(entries)) => Some(entries.clone()),
                _ => None,
            },
            None => None,
        };
    let name_bytes = if source_name_entries.is_some() {
        size_of::<r_core::intern::InternedStr>()
    } else {
        0
    };
    macro_rules! replace_typed {
        ($variant:ident, $na:expr) => {
            match (heap.object(object), heap.object(value)) {
                (Some(RObject::$variant(target)), Some(RObject::$variant(replacements))) => {
                    if replacements.is_empty() {
                        if positions.is_empty() {
                            return Ok(object);
                        }
                        return Err(EvalError::TypeError("replacement has length zero").into());
                    }
                    let mut out = target.clone();
                    let replacements = replacements.clone();
                    let required = positions
                        .iter()
                        .max()
                        .map(|m| m + 1)
                        .unwrap_or(0)
                        .max(minimum_length);
                    grow_replacement(heap, &mut out, required, $na, name_bytes)?;
                    for (n, pos) in positions.iter().enumerate() {
                        out[*pos] = replacements[n % replacements.len()];
                    }
                    let result = heap.alloc(RObject::$variant(out));
                    if let Some(entries) = &source_name_entries {
                        // The names extend alongside the vector exactly
                        // as GNU — growth padding empty entries.
                        let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                        grow_replacement(
                            heap,
                            &mut name_texts,
                            required,
                            interner.intern_string(""),
                            0,
                        )?;
                        let names_vec = heap.alloc(RObject::String(name_texts));
                        return copy_with_attrib(heap, interner, result, "names", names_vec)
                            .map_err(RSignal::from);
                    }
                    return Ok(result);
                }
                _ => {}
            }
        };
    }
    replace_typed!(Logical, r_core::object::NA_INTEGER);
    replace_typed!(Integer, r_core::object::NA_INTEGER);
    replace_typed!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    replace_typed!(Raw, 0u8);
    replace_typed!(
        Complex,
        r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: f64::from_bits(r_core::object::NA_REAL_BITS)
        }
    );
    // String replacement: the NA sentinel interned per position exactly
    // as the object model represents NA_character_.
    if let (Some(RObject::String(target)), Some(RObject::String(replacements))) =
        (heap.object(object), heap.object(value))
    {
        if replacements.is_empty() {
            if positions.is_empty() {
                return Ok(object);
            }
            return Err(EvalError::TypeError("replacement has length zero").into());
        }
        let mut out = target.clone();
        let replacements = replacements.clone();
        let required = positions
            .iter()
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
            .max(minimum_length);
        grow_replacement(
            heap,
            &mut out,
            required,
            interner.intern_string("\0NA"),
            name_bytes,
        )?;
        for (n, pos) in positions.iter().enumerate() {
            out[*pos] = replacements[n % replacements.len()];
        }
        let result = heap.alloc(RObject::String(out));
        if let Some(entries) = &source_name_entries {
            let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
            grow_replacement(
                heap,
                &mut name_texts,
                required,
                interner.intern_string(""),
                0,
            )?;
            let names_vec = heap.alloc(RObject::String(name_texts));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Expression replacement mirrors generic-vector positional semantics
    // while preserving EXPRSXP type. An expression replacement distributes
    // its elements; a language object is itself one expression element.
    if let Some(RObject::Expression(target)) = heap.object(object).cloned() {
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::Expression(items)) => items.clone(),
            Some(RObject::List(items)) => items.clone(),
            Some(RObject::Language { .. }) => vec![value],
            _ => {
                let vlen = vector_length(heap, value).unwrap_or(0);
                if vlen == 0 {
                    Vec::new()
                } else if vlen == 1 {
                    vec![single_bracket_replacement_element(heap, value)]
                } else {
                    let mut parts = Vec::with_capacity(vlen);
                    for i in 0..vlen {
                        parts.push(
                            extract_elements(heap, interner, value, &[i])
                                .map_err(|_e| EvalError::TypeError("element extract"))?,
                        );
                    }
                    parts
                }
            }
        };
        if elements.is_empty() {
            if positions.is_empty() {
                return Ok(object);
            }
            return Err(EvalError::TypeError("replacement has length zero").into());
        }
        let mut out = target.clone();
        let required = positions
            .iter()
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
            .max(minimum_length);
        grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
        for (n, pos) in positions.iter().enumerate() {
            out[*pos] = elements[n % elements.len()];
        }
        let result = heap.alloc(RObject::Expression(out));
        if let Some(entries) = &source_name_entries {
            let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
            grow_replacement(
                heap,
                &mut name_texts,
                required,
                interner.intern_string(""),
                0,
            )?;
            let names_vec = heap.alloc(RObject::String(name_texts));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Language replacement exactly as GNU's pairlist writing arranges —
    // the object decomposes, the replacement flows through the list
    // machinery, and the result rebuilds into the call shape.
    if matches!(heap.object(object), Some(RObject::Language { .. })) {
        let elements = language_elements(heap, object);
        let list_form = heap.alloc(RObject::List(elements.clone()));
        // Calls carry argument names as pairlist tags rather than a names
        // attribute. Expose those tags to the list replacement machinery so
        // character indexing both finds existing entries and records newly
        // appended argument names; then translate the resulting names back
        // into LANGSXP node tags exactly as GNU's call lattice arranges.
        let mut tag_texts: Vec<String> = Vec::with_capacity(elements.len());
        if let Some(RObject::Language { cdr, tag, .. }) = heap.object(object).cloned() {
            tag_texts.push(match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            let mut cursor = cdr;
            for _ in 0..100_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                match heap.object(cursor) {
                    Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                        tag_texts.push(match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_string()
                            }
                            _ => String::new(),
                        });
                        cursor = *next;
                    }
                    _ => break,
                }
            }
        }
        if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            let named = copy_with_attrib(heap, interner, list_form, "names", names_obj)?;
            let integer_positions: Vec<i32> = positions.iter().map(|p| *p as i32 + 1).collect();
            let rewritten = heap.alloc(RObject::Integer(integer_positions));
            let replaced = subset_replace(heap, interner, named, rewritten, value, caller_env)?;
            return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
        }
        let integer_positions: Vec<i32> = positions.iter().map(|p| *p as i32 + 1).collect();
        let rewritten = heap.alloc(RObject::Integer(integer_positions));
        let replaced = subset_replace(heap, interner, list_form, rewritten, value, caller_env)?;
        return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
    }
    // List replacement exactly as GNU: positions replace or extend
    // elements, NULL padding the gaps, the value coercing through
    // as.list semantics — atomic vectors distributing their elements,
    // length-one values recycling across the positions.
    if let Some(RObject::List(target)) = heap.object(object).cloned() {
        // GNU's deletion lattice exactly — a NULL replacement removes the
        // positions outright, the names vector shrinking alongside.
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::List(items) | RObject::Expression(items)) => items.clone(),
            _ => {
                let vlen = vector_length(heap, value).unwrap_or(0);
                if vlen == 0 {
                    Vec::new()
                } else if vlen == 1 {
                    vec![single_bracket_replacement_element(heap, value)]
                } else {
                    let mut parts = Vec::with_capacity(vlen);
                    for i in 0..vlen {
                        parts.push(
                            extract_elements(heap, interner, value, &[i])
                                .map_err(|_e| EvalError::TypeError("element extract"))?,
                        );
                    }
                    parts
                }
            }
        };
        if !elements.is_empty() {
            let mut out = target.clone();
            let required = positions
                .iter()
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
                .max(minimum_length);
            grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
                let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                grow_replacement(
                    heap,
                    &mut name_texts,
                    required,
                    interner.intern_string(""),
                    0,
                )?;
                let names_vec = heap.alloc(RObject::String(name_texts));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
    }
    // Expression replacement: mirrors list replacement while preserving
    // Expression storage (e.g. `e[2] <- expression(e)`).
    if let Some(RObject::Expression(target)) = heap.object(object).cloned() {
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::Expression(items)) | Some(RObject::List(items)) => items.clone(),
            _ => {
                let vlen = vector_length(heap, value).unwrap_or(0);
                if vlen == 0 {
                    Vec::new()
                } else if vlen == 1 {
                    vec![single_bracket_replacement_element(heap, value)]
                } else {
                    let mut parts = Vec::with_capacity(vlen);
                    for i in 0..vlen {
                        parts.push(
                            extract_elements(heap, interner, value, &[i])
                                .map_err(|_e| EvalError::TypeError("element extract"))?,
                        );
                    }
                    parts
                }
            }
        };
        if !elements.is_empty() {
            let mut out = target.clone();
            let required = positions
                .iter()
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
                .max(minimum_length);
            grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
                let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                grow_replacement(
                    heap,
                    &mut name_texts,
                    required,
                    interner.intern_string(""),
                    0,
                )?;
                let names_vec = heap.alloc(RObject::String(name_texts));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
    }
    // Atomic vectors cannot store a NULL element. Once a genuine position
    // was selected, GNU reports the zero-length replacement rather than
    // the type-promotion fallback.
    if value == ValueId::NIL && !positions.is_empty() {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    incompatible_assignment(heap, object, value)
}

fn assignment_type(heap: &Heap, id: ValueId) -> &'static str {
    match heap.object(id) {
        Some(RObject::Primitive(op)) if op.is_special() => "special",
        _ => types::type_name(heap, id),
    }
}

fn incompatible_assignment(heap: &Heap, object: ValueId, value: ValueId) -> EvalResult {
    Err(EvalError::Condition(format!(
        "incompatible types (from {} to {}) in subassignment type fix",
        assignment_type(heap, object),
        assignment_type(heap, value)
    ))
    .into())
}
