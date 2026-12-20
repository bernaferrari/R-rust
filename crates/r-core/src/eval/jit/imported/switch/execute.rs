//! Execution loop for verified GNU v12 bytecode blocks.
use super::super::super::{
    EvalError, EvalResult, SymId, SymbolInterner, call, eval_symbol, ids, resolve_call_head,
};
use super::super::{Heap, RObject, ValueId};
use super::execute_calls::{CallExecCtx, execute_call_or_subset};
use super::ir::{Block, FunLookup, Step};
use super::runtime::{
    CallArg, CallArgKind, CallFrame, CallFrameKind, ForElements, ForFrame, LoopCntxt, assign_inner,
    base_guard_holds, call_unary_prim, eval_symbol_missok, invalid_bytecode, lookup_builtin,
    resolve_switch_target, short_circuit_scalar, sync_call_roots, sync_for_roots,
};
use crate::eval::{RSignal, eval_entry_guard, force_if_promise};
use crate::object::NA_INTEGER;

impl Block {
    pub(in crate::eval::jit) fn execute(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
        pc: usize,
    ) -> EvalResult {
        let saved_loop_frames = heap.eval.loop_frames.len();
        let result = self.execute_inner(heap, names, env, pc, saved_loop_frames);
        heap.eval.loop_frames.truncate(saved_loop_frames);
        result
    }

    fn execute_inner(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
        mut pc: usize,
        saved_loop_frames: usize,
    ) -> EvalResult {
        let for_roots = heap.eval.eval_roots.frame();
        let call_roots = heap.eval.eval_roots.frame();
        let stack_roots = heap.eval.eval_roots.frame();
        let mut stack: Vec<ValueId> = Vec::new();
        let mut for_stack: Vec<ForFrame> = Vec::new();
        let mut call_stack: Vec<CallFrame> = Vec::new();
        let mut loop_cntxts: Vec<LoopCntxt> = Vec::new();
        let mut assign_candidates: Vec<Option<(SymId, ValueId)>> = Vec::new();
        let invalid = invalid_bytecode;

        // Helper macro to route `RSignal::Break(env)` / `RSignal::Next(env)` to
        // an enclosing `STARTLOOPCNTXT` when active.
        macro_rules! try_with_loop_cntxt {
            ($expr:expr) => {
                match $expr {
                    Ok(v) => v,
                    Err(RSignal::Break(target)) if target == env && !loop_cntxts.is_empty() => {
                        let ctx = loop_cntxts.last().unwrap();
                        stack.truncate(ctx.stack_depth);
                        for_stack.truncate(ctx.for_depth);
                        call_stack.truncate(ctx.call_depth);
                        assign_candidates.truncate(ctx.assign_depth);
                        stack_roots.replace_all(&stack);
                        sync_for_roots(&for_roots, &for_stack);
                        sync_call_roots(&call_roots, &call_stack);
                        pc = ctx.end_pc;
                        continue;
                    }
                    Err(RSignal::Next(target)) if target == env && !loop_cntxts.is_empty() => {
                        let ctx = loop_cntxts.last().unwrap();
                        stack.truncate(ctx.stack_depth);
                        for_stack.truncate(ctx.for_depth);
                        call_stack.truncate(ctx.call_depth);
                        assign_candidates.truncate(ctx.assign_depth);
                        stack_roots.replace_all(&stack);
                        sync_for_roots(&for_roots, &for_stack);
                        sync_call_roots(&call_roots, &call_stack);
                        pc = ctx.next_pc;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            };
        }

        loop {
            let current_pc = pc;
            let (step, next) = self.steps.get(pc).copied().flatten().ok_or_else(invalid)?;
            pc = next;
            match step {
                Step::Nop => {}
                Step::Jump(dest) => {
                    if dest <= current_pc {
                        stack_roots.replace_all(&stack);
                        sync_call_roots(&call_roots, &call_stack);
                        eval_entry_guard(heap)?;
                        crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
                    }
                    pc = dest;
                }
                Step::Branch(source, dest) => {
                    let test = stack.pop().ok_or_else(invalid)?;
                    let test = try_with_loop_cntxt!(force_if_promise(heap, names, test));
                    if !crate::eval::condition_truth(heap, Some(names), test).inspect_err(|_| {
                        crate::eval::set_error_call(heap, names, source);
                    })? {
                        if dest <= current_pc {
                            stack_roots.replace_all(&stack);
                            sync_call_roots(&call_roots, &call_stack);
                            eval_entry_guard(heap)?;
                            crate::eval::maybe_collect_at_iteration_boundary(
                                heap,
                                &Ok(ValueId::NIL),
                            );
                        }
                        pc = dest;
                    }
                }
                Step::Switch(idx) => {
                    let selector = stack.pop().ok_or_else(invalid)?;
                    let spec = self.switches.get(idx).ok_or_else(invalid)?;
                    let dest = try_with_loop_cntxt!(resolve_switch_target(
                        spec, heap, names, env, selector
                    ));
                    pc = dest;
                }
                Step::And1st(source, dest) => {
                    let lhs = stack.pop().ok_or_else(invalid)?;
                    let val = try_with_loop_cntxt!(short_circuit_scalar(
                        heap, names, lhs, 'x', "&&", source
                    ));
                    heap.eval.visible = true;
                    let boxed = stack_roots.protect(heap.alloc(RObject::Logical(vec![val])));
                    stack.push(boxed);
                    if val == 0 {
                        pc = dest;
                    }
                }
                Step::And2nd(source) => {
                    let rhs = stack.pop().ok_or_else(invalid)?;
                    let lhs_boxed = stack.pop().ok_or_else(invalid)?;
                    let lhs_val = match heap.object(lhs_boxed) {
                        Some(RObject::Logical(v)) if !v.is_empty() => v[0],
                        _ => NA_INTEGER,
                    };
                    let rhs_val = try_with_loop_cntxt!(short_circuit_scalar(
                        heap, names, rhs, 'y', "&&", source
                    ));
                    let res = if rhs_val == 0 {
                        0
                    } else if lhs_val == NA_INTEGER || rhs_val == NA_INTEGER {
                        NA_INTEGER
                    } else {
                        1
                    };
                    heap.eval.visible = true;
                    stack.push(stack_roots.protect(heap.alloc(RObject::Logical(vec![res]))));
                }
                Step::Or1st(source, dest) => {
                    let lhs = stack.pop().ok_or_else(invalid)?;
                    let val = try_with_loop_cntxt!(short_circuit_scalar(
                        heap, names, lhs, 'x', "||", source
                    ));
                    heap.eval.visible = true;
                    let boxed = stack_roots.protect(heap.alloc(RObject::Logical(vec![val])));
                    stack.push(boxed);
                    if val != 0 && val != NA_INTEGER {
                        pc = dest;
                    }
                }
                Step::Or2nd(source) => {
                    let rhs = stack.pop().ok_or_else(invalid)?;
                    let lhs_boxed = stack.pop().ok_or_else(invalid)?;
                    let lhs_val = match heap.object(lhs_boxed) {
                        Some(RObject::Logical(v)) if !v.is_empty() => v[0],
                        _ => NA_INTEGER,
                    };
                    let rhs_val = try_with_loop_cntxt!(short_circuit_scalar(
                        heap, names, rhs, 'y', "||", source
                    ));
                    let res = if rhs_val != 0 && rhs_val != NA_INTEGER {
                        1
                    } else if lhs_val == NA_INTEGER || rhs_val == NA_INTEGER {
                        NA_INTEGER
                    } else {
                        0
                    };
                    heap.eval.visible = true;
                    stack.push(stack_roots.protect(heap.alloc(RObject::Logical(vec![res]))));
                }
                Step::BaseGuard(source, head, skip) => {
                    if !base_guard_holds(heap, env, head) {
                        let value =
                            try_with_loop_cntxt!(crate::eval::eval(heap, names, source, env));
                        stack.push(stack_roots.protect(value));
                        pc = skip;
                    }
                }
                Step::StartLoopCntxt(is_for, end_pc) => {
                    if !is_for {
                        heap.eval.loop_frames.push(env);
                    }
                    loop_cntxts.push(LoopCntxt {
                        next_pc: next,
                        end_pc,
                        stack_depth: stack.len(),
                        for_depth: for_stack.len(),
                        call_depth: call_stack.len(),
                        assign_depth: assign_candidates.len(),
                    });
                }
                Step::EndLoopCntxt(is_for) => {
                    loop_cntxts.pop().ok_or_else(invalid)?;
                    if !is_for && heap.eval.loop_frames.len() > saved_loop_frames {
                        heap.eval.loop_frames.pop();
                    }
                }
                Step::DoLoopNext => {
                    if let Some(ctx) = loop_cntxts.last() {
                        stack.truncate(ctx.stack_depth);
                        for_stack.truncate(ctx.for_depth);
                        call_stack.truncate(ctx.call_depth);
                        assign_candidates.truncate(ctx.assign_depth);
                        stack_roots.replace_all(&stack);
                        sync_for_roots(&for_roots, &for_stack);
                        sync_call_roots(&call_roots, &call_stack);
                        pc = ctx.next_pc;
                    } else {
                        return Err(RSignal::Next(env));
                    }
                }
                Step::DoLoopBreak => {
                    if let Some(ctx) = loop_cntxts.last() {
                        stack.truncate(ctx.stack_depth);
                        for_stack.truncate(ctx.for_depth);
                        call_stack.truncate(ctx.call_depth);
                        assign_candidates.truncate(ctx.assign_depth);
                        stack_roots.replace_all(&stack);
                        sync_for_roots(&for_roots, &for_stack);
                        sync_call_roots(&call_roots, &call_stack);
                        pc = ctx.end_pc;
                    } else {
                        return Err(RSignal::Break(env));
                    }
                }
                Step::StartFor(source, var_sym, step_pc) => {
                    let seq = stack.pop().ok_or_else(invalid)?;
                    let seq = try_with_loop_cntxt!(force_if_promise(heap, names, seq));
                    let seq = crate::eval::factor_as_character(heap, names, seq);
                    let elements = match heap.object(seq) {
                        Some(RObject::Integer(values)) => ForElements::Integers(values.clone()),
                        Some(RObject::Altrep(provider)) => {
                            if let Some(compact) = provider.compact_integer_sequence() {
                                ForElements::Compact {
                                    first: compact.first(),
                                    increment: compact.increment(),
                                    len: compact.length(),
                                }
                            } else {
                                let values = crate::eval::sequence_elements(heap, seq)
                                    .inspect_err(|_| {
                                        crate::eval::set_error_call(heap, names, source);
                                    })?;
                                ForElements::References(values)
                            }
                        }
                        _ => {
                            let values =
                                crate::eval::sequence_elements(heap, seq).inspect_err(|_| {
                                    crate::eval::set_error_call(heap, names, source);
                                })?;
                            ForElements::References(values)
                        }
                    };
                    assign_inner(heap, names, env, var_sym, ValueId::NIL, false)?;
                    for_stack.push(ForFrame {
                        symbol: var_sym,
                        elements,
                        index: 0,
                    });
                    sync_for_roots(&for_roots, &for_stack);
                    heap.eval.loop_frames.push(env);
                    pc = step_pc;
                }
                Step::AdvanceFor(body_pc) => {
                    stack_roots.replace_all(&stack);
                    sync_call_roots(&call_roots, &call_stack);
                    eval_entry_guard(heap)?;
                    crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
                    let next_item = {
                        let frame = for_stack.last_mut().ok_or_else(invalid)?;
                        if frame.index < frame.elements.len() {
                            let idx = frame.index;
                            frame.index += 1;
                            let sym = frame.symbol;
                            let item = match &frame.elements {
                                ForElements::Integers(v) => Err(v[idx]),
                                ForElements::Compact {
                                    first, increment, ..
                                } => {
                                    Err((i64::from(*first) + (idx as i64) * i64::from(*increment))
                                        as i32)
                                }
                                ForElements::References(v) => Ok(v[idx]),
                            };
                            Some((sym, item))
                        } else {
                            None
                        }
                    };
                    if let Some((sym, item)) = next_item {
                        let element = match item {
                            Ok(id) => id,
                            Err(int_val) => heap.alloc(RObject::Integer(vec![int_val])),
                        };
                        assign_inner(heap, names, env, sym, element, false)?;
                        pc = body_pc;
                    }
                }
                Step::EndFor => {
                    for_stack.pop().ok_or_else(invalid)?;
                    sync_for_roots(&for_roots, &for_stack);
                    if heap.eval.loop_frames.len() > saved_loop_frames {
                        heap.eval.loop_frames.pop();
                    }
                    heap.eval.visible = true;
                    stack.push(ValueId::NIL);
                }
                Step::SetLoopVal => {
                    let val = stack.pop().ok_or_else(invalid)?;
                    if let Some(frame) = for_stack.last() {
                        let sym = frame.symbol;
                        assign_inner(heap, names, env, sym, val, false)?;
                    }
                }
                Step::Next => return Err(RSignal::Next(env)),
                Step::Break => return Err(RSignal::Break(env)),
                Step::LoopReturn => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    return Err(RSignal::Return(value, Some(env)));
                }
                Step::Get(name) => {
                    let val = try_with_loop_cntxt!(eval_symbol(heap, names, name, env));
                    stack.push(stack_roots.protect(val));
                }
                Step::GetMissOk(name) => {
                    let val = try_with_loop_cntxt!(eval_symbol_missok(heap, names, name, env));
                    stack.push(stack_roots.protect(val));
                }
                Step::PrintValue => {
                    let val = stack.pop().ok_or_else(invalid)?;
                    if heap.eval.visible {
                        let _ = try_with_loop_cntxt!(call_unary_prim(
                            heap,
                            names,
                            env,
                            ids::PRINT,
                            val,
                            ValueId::NIL
                        ));
                    }
                }
                Step::DotsErr => {
                    return Err(EvalError::TypeError("'...' used in an incorrect context").into());
                }
                Step::PushFun(lookup) => {
                    let kind = match lookup {
                        FunLookup::Lexical(sym) => {
                            let fun = try_with_loop_cntxt!(resolve_call_head(
                                heap,
                                names,
                                env,
                                sym,
                                ValueId::NIL
                            ));
                            call_roots.protect(fun);
                            CallFrameKind::General(fun)
                        }
                        FunLookup::Global(sym) => {
                            let fun = try_with_loop_cntxt!(resolve_call_head(
                                heap,
                                names,
                                ValueId::GLOBAL_ENV,
                                sym,
                                ValueId::NIL
                            ));
                            call_roots.protect(fun);
                            CallFrameKind::General(fun)
                        }
                        FunLookup::Builtin(sym) => {
                            let fun = try_with_loop_cntxt!(lookup_builtin(heap, names, sym, env));
                            call_roots.protect(fun);
                            CallFrameKind::General(fun)
                        }
                        FunLookup::Internal(sym_val) => CallFrameKind::Internal(sym_val),
                    };
                    call_stack.push(CallFrame {
                        kind,
                        args: Vec::new(),
                    });
                }
                Step::CheckFun => {
                    let val = stack.pop().ok_or_else(invalid)?;
                    let val = try_with_loop_cntxt!(force_if_promise(heap, names, val));
                    if !matches!(
                        heap.object(val),
                        Some(RObject::Closure { .. } | RObject::Primitive(_))
                    ) {
                        return Err(EvalError::TypeError("attempt to apply non-function").into());
                    }
                    call_roots.protect(val);
                    call_stack.push(CallFrame {
                        kind: CallFrameKind::General(val),
                        args: Vec::new(),
                    });
                }
                Step::MakeProm(spec) => {
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Prom(spec),
                        tag: ValueId::NIL,
                    });
                }
                Step::DoMissing => {
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Missing,
                        tag: ValueId::NIL,
                    });
                }
                Step::SetTag(tag) => {
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    if let Some(last) = frame.args.last_mut() {
                        last.tag = tag;
                    }
                }
                Step::DoDots => {
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Dots,
                        tag: ValueId::NIL,
                    });
                }
                Step::PushArg => {
                    let val = stack.pop().ok_or_else(invalid)?;
                    call_roots.protect(val);
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Value(val),
                        tag: ValueId::NIL,
                    });
                }
                Step::PushConstArg(val) => {
                    let loaded = heap.load_constant(names, val)?;
                    call_roots.protect(loaded);
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Const(loaded),
                        tag: ValueId::NIL,
                    });
                }
                Step::PushNullArg => {
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Value(ValueId::NIL),
                        tag: ValueId::NIL,
                    });
                }
                Step::PushBoolArg(flag) => {
                    let val =
                        call_roots.protect(heap.alloc(RObject::Logical(vec![i32::from(flag)])));
                    let frame = call_stack.last_mut().ok_or_else(invalid)?;
                    frame.args.push(CallArg {
                        kind: CallArgKind::Value(val),
                        tag: ValueId::NIL,
                    });
                }
                step @ (Step::Call(..)
                | Step::CallBuiltin(_)
                | Step::CallSpecial(_)
                | Step::SetterCall(_)
                | Step::GetterCall(_)
                | Step::DotCall(..)
                | Step::StartSubset(..)
                | Step::DfltSubset
                | Step::StartSubassign(..)
                | Step::DfltSubassign
                | Step::StartSubsetN(..)
                | Step::SubsetN(..)
                | Step::StartSubassignN(..)
                | Step::SubassignN(..)
                | Step::Dollar(..)
                | Step::DollarGets(..)) => {
                    if let Some(dest) = try_with_loop_cntxt!(execute_call_or_subset(
                        step,
                        CallExecCtx {
                            stack: &mut stack,
                            call_stack: &mut call_stack,
                            stack_roots: &stack_roots,
                        },
                        heap,
                        names,
                        env,
                    )) {
                        pc = dest;
                    }
                }
                Step::StartAssign(sym, is_super) => {
                    let rhs = *stack.last().ok_or_else(invalid)?;
                    let lookup_env = if is_super {
                        match heap.object(env) {
                            Some(RObject::Environment { enclos, .. }) => *enclos,
                            _ => env,
                        }
                    } else {
                        env
                    };
                    let candidate = if !is_super
                        && heap.packages.global_env_id == Some(env)
                        && heap.eval.loop_frames.is_empty()
                    {
                        crate::env::lookup_in_frame(heap, env, sym).and_then(|binding| {
                            let old = binding.value;
                            if !binding.locked
                                && !binding.active
                                && matches!(
                                    heap.object(old),
                                    Some(RObject::Integer(_) | RObject::Real(_))
                                )
                                && crate::attrib::get_attrib(heap, names, old, "dim").is_some()
                                && crate::attrib::get_attrib(heap, names, old, "class").is_none()
                            {
                                Some((sym, old))
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    assign_candidates.push(candidate);
                    let lhs = try_with_loop_cntxt!(eval_symbol(heap, names, sym, lookup_env));
                    stack.push(stack_roots.protect(lhs));
                    stack.push(rhs);
                }
                Step::EndAssign(sym_val, is_super) => {
                    let updated = stack.pop().ok_or_else(invalid)?;
                    let candidate = assign_candidates.pop().flatten();
                    assign_inner(heap, names, env, sym_val, updated, is_super)?;
                    if let Some((sym, old)) = candidate
                        && !is_super
                        && !heap.opaque_primitive_active()
                        && let Some(&rhs) = stack.last()
                        && let Some(binding) = crate::env::lookup_in_frame(heap, env, sym)
                        && !binding.locked
                        && !binding.active
                    {
                        stack_roots.replace_all(&stack);
                        sync_call_roots(&call_roots, &call_stack);
                        let reused = {
                            let _guard = heap.enter_opaque_primitive();
                            heap.reuse_detached_array(old, binding.value, rhs)
                        };
                        if reused {
                            assign_inner(heap, names, env, sym_val, old, false)?;
                        }
                    }
                }
                Step::MakeClosure(index) => {
                    let spec = *self.closures.get(index).ok_or_else(invalid)?;
                    let mut fun = stack_roots.protect(heap.alloc(RObject::Closure {
                        formals: spec.formals,
                        body: spec.body,
                        env,
                    }));
                    if spec.srcref != ValueId::NIL {
                        fun = stack_roots.protect(crate::prim::copy_with_attrib(
                            heap,
                            names,
                            fun,
                            "srcref",
                            spec.srcref,
                        )?);
                    }
                    heap.register_compiled_body(fun, spec.code);
                    heap.eval.visible = true;
                    stack.push(fun);
                }
                Step::Logical(value) => {
                    heap.eval.visible = true;
                    stack.push(
                        stack_roots.protect(heap.alloc(RObject::Logical(vec![i32::from(value)]))),
                    );
                }
                Step::Load(value) => {
                    heap.eval.visible = true;
                    stack.push(stack_roots.protect(heap.load_constant(names, value)?));
                }
                Step::Set(name) => {
                    let value = *stack.last().ok_or_else(invalid)?;
                    assign_inner(heap, names, env, name, value, false)?;
                }
                Step::SetSuper(name) => {
                    let value = *stack.last().ok_or_else(invalid)?;
                    assign_inner(heap, names, env, name, value, true)?;
                }
                Step::Unary(id, source, arg_expr) => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    let car = heap.alloc(RObject::Promise {
                        expr: arg_expr,
                        env,
                        value,
                    });
                    let args = stack_roots.protect(heap.alloc(RObject::Pairlist {
                        car,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    }));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(id)));
                    let result =
                        try_with_loop_cntxt!(call(heap, names, primitive, args, env, source));
                    stack.push(stack_roots.protect(result));
                }
                Step::Predicate(id) => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    let car = heap.alloc(RObject::Promise {
                        expr: value,
                        env,
                        value,
                    });
                    let args = stack_roots.protect(heap.alloc(RObject::Pairlist {
                        car,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    }));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(id)));
                    let result =
                        try_with_loop_cntxt!(call(heap, names, primitive, args, env, ValueId::NIL));
                    stack.push(stack_roots.protect(result));
                }
                Step::Binary(id, source, [lhs, rhs]) => {
                    let right = stack.pop().ok_or_else(invalid)?;
                    let left = stack.pop().ok_or_else(invalid)?;
                    // Use forced promises so symbols and calls on the operand
                    // stack remain data. Primitive dispatch still sees the
                    // actual GNU source call for methods and diagnostics.
                    let mut args = ValueId::NIL;
                    for (value, expr) in [(right, rhs), (left, lhs)] {
                        let car = heap.alloc(RObject::Promise { expr, env, value });
                        args = heap.alloc(RObject::Pairlist {
                            car,
                            cdr: args,
                            tag: ValueId::NIL,
                        });
                    }
                    stack_roots.protect(args);
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(id)));
                    let result =
                        try_with_loop_cntxt!(call(heap, names, primitive, args, env, source));
                    stack.push(stack_roots.protect(result));
                }
                Step::Pop => {
                    stack.pop().ok_or_else(invalid)?;
                }
                Step::Dup => {
                    let top = *stack.last().ok_or_else(invalid)?;
                    stack.push(top);
                }
                Step::Swap => {
                    let len = stack.len();
                    if len < 2 {
                        return Err(invalid().into());
                    }
                    stack.swap(len - 1, len - 2);
                }
                Step::Dup2nd => {
                    let len = stack.len();
                    if len < 2 {
                        return Err(invalid().into());
                    }
                    let second = stack[len - 2];
                    stack.push(second);
                }
                Step::Invisible => heap.eval.visible = false,
                Step::Visible => heap.eval.visible = true,
                Step::Return => return Ok(stack.pop().ok_or_else(invalid)?),
                Step::ReturnJmp => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    return Err(RSignal::Return(value, Some(env)));
                }
            }
        }
    }
}
