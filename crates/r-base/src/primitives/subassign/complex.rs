use super::super::*;
use super::helpers::{pairlist_cells, symbol_object};

/// One link in a complex assignment target. The frame keeps the original
/// call head and the pairlist tail following the object argument; getter and
/// replacement calls are rebuilt with GNU's `*tmp*` marker in the object
/// position while every additional argument keeps its original expression
/// and tag.
struct TargetFrame {
    head: ValueId,
    rest: ValueId,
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
    // call handling, so the designator rides unchanged here exactly as GNU's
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
pub(in crate::primitives) fn setter_diagnostic(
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
        .map_err(|_| RSignal::error(EvalError::TypeError("cannot replace binding")))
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
            None => heap.packages.global_env_id.unwrap_or_else(|| {
                let mut cursor = caller_env;
                let mut tortoise = cursor;
                let mut power = 1usize;
                let mut steps = 0usize;
                while let Some(next) = r_core::env::enclosure_of(heap, cursor) {
                    if next == cursor || next.is_sentinel() || next == tortoise {
                        break;
                    }
                    steps += 1;
                    if steps == power {
                        tortoise = next;
                        power = power.saturating_mul(2);
                        steps = 0;
                    }
                    cursor = next;
                }
                cursor
            }),
        }
    };
    write_replacement_binding(heap, interner, global, caller_env, sym, value)
}

/// Check the lock and active-binding state at writeback. Indexes and
/// user-defined replacement functions run first and can change either while
/// they evaluate. Low-level env::define itself permits replacing a locked
/// or active cell.
fn write_replacement_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    caller_env: ValueId,
    sym: r_core::intern::SymId,
    value: ValueId,
) -> Result<(), RSignal> {
    if let Some(existing) = r_core::env::lookup_in_frame(heap, target, sym) {
        if existing.locked {
            return Err(EvalError::Condition(
                r_core::env::EnvError::LockedBinding.message(interner.symbol_name(sym)),
            )
            .into());
        }
        if existing.active {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(target);
            roots.protect(existing.value);
            roots.protect(value);
            r_core::apply::invoke_active_write(heap, interner, existing.value, value, caller_env)?;
            return Ok(());
        }
    }
    r_core::env::define(heap, target, sym, value)
        .map_err(|error| EvalError::Condition(error.message(interner.symbol_name(sym))).into())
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
        if let Some((_, binding)) = r_core::env::lookup(heap, search_start, sym) {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            if binding.active {
                r_core::apply::invoke_active_write(
                    heap,
                    interner,
                    binding.value,
                    value,
                    caller_env,
                )?;
                return Ok(());
            }
        }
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
        write_replacement_binding(heap, interner, caller_env, caller_env, sym, value)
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
        r_core::env::define(heap, caller_env, base_sym, base_value).map_err(|error| {
            RSignal::error(EvalError::Condition(
                error.message(interner.symbol_name(base_sym)),
            ))
        })?;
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
        let Some(&last_partial) = partials.last() else {
            return Err(EvalError::TypeError("missing base partial").into());
        };
        update_tmp_binding(heap, caller_env, tmp_sym, last_partial)?;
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
                let text = super::super::conditions::warning_deparse1s(heap, interner, display)?;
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

/// GNU applydefine's complex-lvalue rules. The right-hand side evaluates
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
            .map_err(|_| RSignal::error(EvalError::TypeError("cannot replace binding")))?;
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
        write_replacement_binding(heap, interner, caller_env, caller_env, sym, old)?;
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
