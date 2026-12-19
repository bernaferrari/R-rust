use super::super::*;

/// Report current Ncells/Vcells and request collection. The next rooted
/// evaluator safepoint may run it inside a loop or block. Opaque primitives
/// defer it until a safe point after they unwind or a statement boundary.
pub fn gc_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    // A primitive can hold unrooted evaluator temporaries. Report occupancy
    // now and let the next safe point service the collection request.
    heap.arena.gc_requested = true;
    if logical_scalar(heap, operands[1]) {
        heap.reset_peak_live_count();
        heap.reset_peak_payload_bytes();
    }
    // GNU's wrapper reshapes seven pairs, dropping the limit column when
    // both limits are NA. Use actual slot sizes and eight-byte vector cells.
    let node_bytes = std::mem::size_of::<r_core::heap::SlotState>();
    let mb = |bytes: usize| (10.0 * bytes as f64 / 1_048_576.0).ceil() / 10.0;
    let node_mb = |n: usize| mb(n.saturating_mul(node_bytes));
    let cells = |bytes: usize| bytes.div_ceil(8) as f64;
    let nodes = heap.live_count();
    let bytes = heap.payload_bytes();
    let trigger = heap.gc_allocation_threshold();
    let byte_trigger = heap.gc_byte_threshold();
    let peak = heap.peak_live_count();
    let peak_bytes = heap.peak_payload_bytes();
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let stats = vec![
        nodes as f64,
        cells(bytes),
        node_mb(nodes),
        mb(bytes),
        trigger as f64,
        cells(byte_trigger),
        node_mb(trigger),
        mb(byte_trigger),
        heap.limits.node_cap.map_or(na, node_mb),
        heap.limits.memory_cap_bytes.map_or(na, mb),
        peak as f64,
        cells(peak_bytes),
        node_mb(peak),
        mb(peak_bytes),
    ];
    Ok(heap.alloc(RObject::Real(stats)))
}

/// A promise can be forced by a deeper helper. Only closure frames
/// through the environment evaluating the expression are visible to sys.*.
fn visible_contexts(heap: &Heap, caller_env: ValueId) -> Vec<r_core::heap::ContextFrame> {
    let mut contexts: Vec<_> = heap
        .eval
        .contexts
        .iter()
        .copied()
        .filter(|ctx| ctx.closure != ValueId::NIL)
        .collect();
    let depth = contexts
        .iter()
        .rposition(|ctx| ctx.frame == caller_env)
        .map(|i| i + 1)
        .unwrap_or_else(|| {
            if Some(caller_env) == heap.packages.global_env_id {
                0
            } else {
                contexts.len()
            }
        });
    contexts.truncate(depth);
    contexts
}

pub(in crate::primitives) fn sys_stack(heap: &mut Heap, wrapper: ValueId, frames: bool) -> ValueId {
    let caller = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == wrapper && ctx.closure != ValueId::NIL)
        .map_or(wrapper, |ctx| ctx.callenv);
    let mut stack = ValueId::NIL;
    for ctx in visible_contexts(heap, caller).into_iter().rev() {
        let entry = if frames { ctx.frame } else { ctx.call };
        if entry != ValueId::NIL {
            stack = heap.alloc(RObject::Pairlist {
                car: entry,
                cdr: stack,
                tag: ValueId::NIL,
            });
        }
    }
    stack
}

pub(in crate::primitives) fn sys_parents(heap: &mut Heap, wrapper: ValueId) -> ValueId {
    let caller = heap
        .eval
        .contexts
        .iter()
        .rev()
        .find(|ctx| ctx.frame == wrapper && ctx.closure != ValueId::NIL)
        .map_or(wrapper, |ctx| ctx.callenv);
    let contexts = visible_contexts(heap, caller);
    let mut parents = Vec::with_capacity(contexts.len());
    for (idx, ctx) in contexts.iter().enumerate() {
        let parent_pos = contexts[..idx]
            .iter()
            .rposition(|cand| cand.frame == ctx.callenv)
            .map_or(0, |j| (j + 1) as i32);
        parents.push(parent_pos);
    }
    heap.alloc(RObject::Integer(parents))
}

pub(in crate::primitives) fn sys_context_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let which = if let Some(expr) = raw_args(heap, args).first() {
        let value = eval(heap, interner, *expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let n = first_real(heap, value)?;
        if !n.is_finite() {
            return Err(EvalError::TypeError("invalid frame number").into());
        }
        n as i64
    } else {
        i64::from(id == SYS_PARENT)
    };
    let contexts = visible_contexts(heap, caller_env);
    let depth = contexts.len();
    if id == SYS_NFRAME {
        return Ok(heap.alloc(RObject::Integer(vec![depth as i32])));
    }
    if id == SYS_PARENT {
        let mut position = depth;
        for _ in 0..which {
            if position == 0 {
                break;
            }
            let parent = contexts[position - 1].callenv;
            position = contexts[..position - 1]
                .iter()
                .rposition(|ctx| ctx.frame == parent)
                .map_or(0, |i| i + 1);
        }
        return Ok(heap.alloc(RObject::Integer(vec![position as i32])));
    }
    let n = if which < 0 || (which == 0 && id != SYS_FRAME) {
        depth as i64 + which
    } else {
        which
    };
    if n < 0 || n > depth as i64 {
        return Err(EvalError::TypeError("not that many frames on the stack").into());
    }
    if n == 0 {
        return Ok(if id == SYS_FRAME {
            heap.packages.global_env_id.unwrap_or(caller_env)
        } else {
            ValueId::NIL
        });
    }
    let ctx = &contexts[n as usize - 1];
    let (frame, call, srcref, closure) = (ctx.frame, ctx.call, ctx.srcref, ctx.closure);
    match id {
        SYS_FRAME => Ok(frame),
        SYS_CALL => {
            if srcref != ValueId::NIL && call != ValueId::NIL {
                Ok(r_core::prim::copy_with_attrib(
                    heap, interner, call, "srcref", srcref,
                )?)
            } else {
                Ok(call)
            }
        }
        _ => Ok(closure),
    }
}

pub(in crate::primitives) fn parent_frame_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let mut n = match operands.first() {
        None => 1,
        Some(&value) => {
            let integer = coerce_integer(heap, interner, value, caller_env)?;
            match heap.object(integer) {
                Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0),
                _ => 0,
            }
        }
    };
    if n < 1 {
        return Err(EvalError::TypeError("invalid 'n' value").into());
    }
    // A promise may be forced inside a later function. Start at the environment
    // evaluating parent.frame(), then follow each activation's recorded caller.
    let mut env = caller_env;
    for frame in heap.eval.contexts.iter().rev() {
        // GNU's CTXT_FUNCTION discipline exactly — non-closure contexts
        // (eval's CCODE frame) carry no frame identity and never answer
        // the walk exactly as the oracle's callflag scan arranges.
        if frame.closure == ValueId::NIL {
            continue;
        }
        if frame.frame == env {
            env = frame.callenv;
            n -= 1;
            if n == 0 {
                return Ok(env);
            }
        }
    }
    Ok(heap.packages.global_env_id.unwrap_or(caller_env))
}

pub(in crate::primitives) fn cstack_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The public closure rejects unused arguments before evaluation. Direct
    // .Internal calls evaluate their arguments before the GNU arity check.
    if args != ValueId::NIL {
        let count = super::forms::eval_internal_args(heap, interner, args, caller_env)?.len();
        let suffix = if count == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{count} argument{suffix} passed to .Internal(Cstack_info) which requires 0"
        ))
        .into());
    }
    // A named integer vector exactly as GNU — not a list. rport measures
    // native evaluation consumption against the outermost statement's
    // watermark; that measured high-water mark, rather than a constant,
    // is what makes deeper recursive calls report larger current usage.
    let configured = heap
        .limits
        .eval_stack_budget
        .unwrap_or(r_core::eval::DEFAULT_EVAL_STACK_BUDGET);
    let size = match heap.limits.eval_stack_thread_remaining {
        0 => configured,
        remaining => {
            configured.min(remaining.saturating_sub(r_core::eval::EVAL_STACK_THREAD_MARGIN))
        }
    };
    let clamp = |value: usize| i32::try_from(value).unwrap_or(i32::MAX);
    let entries: [(&str, i32); 4] = [
        ("size", clamp(size)),
        ("current", clamp(heap.limits.eval_stack_high_water)),
        ("direction", 1),
        ("eval_depth", clamp(heap.limits.eval_depth)),
    ];
    let result = heap.alloc(RObject::Integer(entries.iter().map(|(_, v)| *v).collect()));
    let names: Vec<_> = entries
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// Wrapper stored inside `RObject::External` by `.Internal(address(x))` so
/// `identical()` compares object identities accurately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::primitives) struct ValueAddress(pub ValueId);

/// Keep metadata-only operations independent of the vector's dense size.
pub(in crate::primitives) fn identity_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    name: &str,
) -> EvalResult {
    let (count, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
    let (1, Some(value)) = (count, first) else {
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to .Internal({name}) which requires 1"
        ))
        .into());
    };
    if name == "address" {
        Ok(heap.alloc(RObject::External(std::rc::Rc::new(ValueAddress(value)))))
    } else {
        // The tracing collector does not maintain GNU's reference counts.
        Ok(heap.alloc(RObject::Integer(vec![1])))
    }
}

pub(in crate::primitives) fn inspect_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (_, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
    let obj = first.unwrap_or(ValueId::NIL);
    let len = vectors::storage_length(heap, obj)?;
    let kind = types::type_name(heap, obj);
    let line = format!("rport <{kind}> (len={len})\n");
    heap.io.emit(&line);
    Ok(obj)
}

pub(in crate::primitives) fn add_task_callback_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 4, &roots)?;
    let func = operands[0];
    let data = operands[1];
    let use_data = logical_scalar(heap, operands[2]);
    let name_arg = operands[3];
    let supplied_name = match heap.object(name_arg) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            Some(interner.string_text(vals[0]).to_string())
        }
        _ => None,
    };
    heap.eval.next_task_callback_id += 1;
    let id = heap.eval.next_task_callback_id;
    // GNU names anonymous handlers by their current one-based position.
    // The session ID remains unique for removing a handler after execution.
    let zero_based_pos = heap.eval.task_callbacks.len() as i32;
    let name = supplied_name.unwrap_or_else(|| (zero_based_pos + 1).to_string());
    heap.eval
        .task_callbacks
        .push(r_core::heap::TaskCallbackEntry {
            id,
            name: name.clone(),
            func,
            data: if use_data { Some(data) } else { None },
        });
    let idx = heap.alloc(RObject::Integer(vec![zero_based_pos]));
    let names = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
    Ok(r_core::prim::copy_with_attrib(
        heap, interner, idx, "names", names,
    )?)
}

pub(in crate::primitives) fn remove_task_callback_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let which = operands[0];
    let removed = match heap.object(which) {
        Some(RObject::String(vals)) => {
            if let Some(&first) = vals.first() {
                let target = interner.string_text(first).to_string();
                if let Some(pos) = heap
                    .eval
                    .task_callbacks
                    .iter()
                    .position(|cb| cb.name == target)
                {
                    heap.eval.task_callbacks.remove(pos);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        }
        _ => {
            let id = match heap.object(which) {
                Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(i32::MIN),
                Some(RObject::Real(vals)) => vals
                    .first()
                    .copied()
                    .filter(|v| v.is_finite())
                    .map(|v| v as i32)
                    .unwrap_or(i32::MIN),
                _ => i32::MIN,
            };
            if id == i32::MIN {
                false
            } else if id < 1 {
                return Err(EvalError::Condition(
                    "negative index passed to R_removeTaskCallbackByIndex".to_string(),
                )
                .into());
            } else {
                let idx = (id - 1) as usize;
                if idx < heap.eval.task_callbacks.len() {
                    heap.eval.task_callbacks.remove(idx);
                    true
                } else {
                    false
                }
            }
        }
    };
    Ok(heap.alloc(RObject::Logical(vec![i32::from(removed)])))
}

pub(in crate::primitives) fn get_task_callback_names_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 0)?;
    let names: Vec<_> = heap
        .eval
        .task_callbacks
        .iter()
        .map(|cb| interner.intern_string(&cb.name))
        .collect();
    Ok(heap.alloc(RObject::String(names)))
}
