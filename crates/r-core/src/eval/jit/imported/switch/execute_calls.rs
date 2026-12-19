//! Call-frame, subsetting, subassignment, and dollar-operator execution helpers.
use super::super::super::{SymbolInterner, call, ids};
use super::super::{Heap, RObject, ValueId};
use super::ir::Step;
use super::runtime::{
    ArgBuild, CallArg, CallArgKind, CallFrame, CallFrameKind, build_call_args,
    dispatch_object_subassign, dispatch_object_subset, invalid_bytecode, value_is_object,
};
use crate::eval::{RSignal, force_if_promise};

pub(super) struct CallExecCtx<'a> {
    pub(super) stack: &'a mut Vec<ValueId>,
    pub(super) call_stack: &'a mut Vec<CallFrame>,
    pub(super) stack_roots: &'a crate::roots::RootFrame,
}

/// Executes a call, subsetting, subassignment, or `$` step.
/// Returns `Ok(Some(dest))` when control jumps directly to `dest`, or
/// `Ok(None)` to continue at the next instruction.
pub(super) fn execute_call_or_subset(
    step: Step,
    ctx: CallExecCtx<'_>,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
) -> Result<Option<usize>, RSignal> {
    let stack = ctx.stack;
    let call_stack = ctx.call_stack;
    let stack_roots = ctx.stack_roots;
    let invalid = invalid_bytecode;

    match step {
        Step::Call(source, source_cdr) => {
            let frame = call_stack.pop().ok_or_else(invalid)?;
            let CallFrameKind::General(fun) = frame.kind else {
                return Err(invalid().into());
            };
            let result = if let Some(RObject::Primitive(id)) = heap.object(fun) {
                if id.is_special() {
                    call(heap, names, fun, source_cdr, env, source)?
                } else {
                    let arglist = build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager: false,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source,
                    )?;
                    call(heap, names, fun, arglist, env, source)?
                }
            } else {
                let arglist = build_call_args(
                    heap,
                    names,
                    env,
                    &frame.args,
                    ArgBuild {
                        eager: false,
                        allow_missing: false,
                        raw_const: false,
                    },
                    source,
                )?;
                call(heap, names, fun, arglist, env, source)?
            };
            stack.push(stack_roots.protect(result));
        }
        Step::CallBuiltin(source) => {
            let frame = call_stack.pop().ok_or_else(invalid)?;
            let result = match frame.kind {
                CallFrameKind::General(fun) => {
                    let arglist = build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source,
                    )?;
                    call(heap, names, fun, arglist, env, source)?
                }
                CallFrameKind::Internal(sym_val) => {
                    let arglist = build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source,
                    )?;
                    let inner_call = stack_roots.protect(heap.alloc(RObject::Language {
                        car: sym_val,
                        cdr: arglist,
                        tag: ValueId::NIL,
                    }));
                    let outer_args = stack_roots.protect(heap.alloc(RObject::Pairlist {
                        car: inner_call,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    }));
                    let internal_prim =
                        stack_roots.protect(heap.alloc(RObject::Primitive(ids::INTERNAL)));
                    call(heap, names, internal_prim, outer_args, env, source)?
                }
                _ => return Err(invalid().into()),
            };
            stack.push(stack_roots.protect(result));
        }
        Step::CallSpecial(source) => {
            let result = crate::eval::eval(heap, names, source, env)?;
            stack.push(stack_roots.protect(result));
        }
        Step::SetterCall(source) => {
            let rhs = stack.pop().ok_or_else(invalid)?;
            let lhs = stack.pop().ok_or_else(invalid)?;
            let mut frame = call_stack.pop().ok_or_else(invalid)?;
            let CallFrameKind::General(fun) = frame.kind else {
                return Err(invalid().into());
            };
            if let Some(first) = frame.args.first_mut() {
                first.kind = CallArgKind::Data(lhs);
            } else {
                frame.args.insert(
                    0,
                    CallArg {
                        kind: CallArgKind::Data(lhs),
                        tag: ValueId::NIL,
                    },
                );
            }
            let value_sym = {
                let sym = names.intern_symbol("value");
                heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
            };
            frame.args.push(CallArg {
                kind: CallArgKind::Data(rhs),
                tag: value_sym,
            });
            let is_special =
                matches!(heap.object(fun), Some(RObject::Primitive(id)) if id.is_special());
            let eager =
                matches!(heap.object(fun), Some(RObject::Primitive(id)) if !id.is_special());
            let arglist = build_call_args(
                heap,
                names,
                env,
                &frame.args,
                ArgBuild {
                    eager,
                    allow_missing: true,
                    raw_const: is_special,
                },
                source,
            )?;
            let updated = call(heap, names, fun, arglist, env, source)?;
            stack.push(stack_roots.protect(updated));
        }
        Step::GetterCall(source) => {
            let len = stack.len();
            if len < 2 {
                return Err(invalid().into());
            }
            let lhs = stack[len - 2];
            let mut frame = call_stack.pop().ok_or_else(invalid)?;
            let CallFrameKind::General(fun) = frame.kind else {
                return Err(invalid().into());
            };
            if let Some(first) = frame.args.first_mut() {
                first.kind = CallArgKind::Data(lhs);
            } else {
                frame.args.insert(
                    0,
                    CallArg {
                        kind: CallArgKind::Data(lhs),
                        tag: ValueId::NIL,
                    },
                );
            }
            let is_special =
                matches!(heap.object(fun), Some(RObject::Primitive(id)) if id.is_special());
            let eager =
                matches!(heap.object(fun), Some(RObject::Primitive(id)) if !id.is_special());
            let arglist = build_call_args(
                heap,
                names,
                env,
                &frame.args,
                ArgBuild {
                    eager,
                    allow_missing: true,
                    raw_const: is_special,
                },
                source,
            )?;
            let val = call(heap, names, fun, arglist, env, source)?;
            stack.push(stack_roots.protect(val));
        }
        Step::DotCall(source, nargs) => {
            let total = nargs + 1;
            let len = stack.len();
            if len < total {
                return Err(invalid().into());
            }
            let arg_vals: Vec<CallArg> = stack
                .drain(len - total..)
                .map(|v| CallArg {
                    kind: CallArgKind::Value(v),
                    tag: ValueId::NIL,
                })
                .collect();
            let arglist = build_call_args(
                heap,
                names,
                env,
                &arg_vals,
                ArgBuild {
                    eager: true,
                    allow_missing: false,
                    raw_const: false,
                },
                source,
            )?;
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOT_CALL)));
            let result = call(heap, names, primitive, arglist, env, source)?;
            stack.push(stack_roots.protect(result));
        }
        Step::StartSubset(prim, source, end_pc) => {
            let lhs = *stack.last().ok_or_else(invalid)?;
            let lhs = force_if_promise(heap, names, lhs)?;
            if value_is_object(heap, names, lhs) {
                stack.pop();
                let res = dispatch_object_subset(heap, names, env, prim, source, lhs)?;
                stack.push(stack_roots.protect(res));
                return Ok(Some(end_pc));
            }
            call_stack.push(CallFrame {
                kind: CallFrameKind::Subset(prim, source),
                args: Vec::new(),
            });
        }
        Step::DfltSubset => {
            let mut frame = call_stack.pop().ok_or_else(invalid)?;
            let CallFrameKind::Subset(prim, source) = frame.kind else {
                return Err(invalid().into());
            };
            let lhs = stack.pop().ok_or_else(invalid)?;
            frame.args.insert(
                0,
                CallArg {
                    kind: CallArgKind::Data(lhs),
                    tag: ValueId::NIL,
                },
            );
            let arglist = build_call_args(
                heap,
                names,
                env,
                &frame.args,
                ArgBuild {
                    eager: true,
                    allow_missing: true,
                    raw_const: false,
                },
                source,
            )?;
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
            let res = call(heap, names, primitive, arglist, env, source)?;
            stack.push(stack_roots.protect(res));
        }
        Step::StartSubassign(prim, source, end_pc) => {
            let len = stack.len();
            if len < 2 {
                return Err(invalid().into());
            }
            let lhs = force_if_promise(heap, names, stack[len - 2])?;
            if value_is_object(heap, names, lhs) {
                let rhs = stack.pop().ok_or_else(invalid)?;
                let _ = stack.pop().ok_or_else(invalid)?;
                let updated = dispatch_object_subassign(heap, names, env, prim, source, lhs, rhs)?;
                stack.push(stack_roots.protect(updated));
                return Ok(Some(end_pc));
            }
            call_stack.push(CallFrame {
                kind: CallFrameKind::Subassign(prim, source),
                args: Vec::new(),
            });
        }
        Step::DfltSubassign => {
            let mut frame = call_stack.pop().ok_or_else(invalid)?;
            let CallFrameKind::Subassign(prim, source) = frame.kind else {
                return Err(invalid().into());
            };
            let rhs = stack.pop().ok_or_else(invalid)?;
            let lhs = stack.pop().ok_or_else(invalid)?;
            frame.args.insert(
                0,
                CallArg {
                    kind: CallArgKind::Data(lhs),
                    tag: ValueId::NIL,
                },
            );
            let value_sym = {
                let sym = names.intern_symbol("value");
                heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
            };
            frame.args.push(CallArg {
                kind: CallArgKind::Data(rhs),
                tag: value_sym,
            });
            let arglist = build_call_args(
                heap,
                names,
                env,
                &frame.args,
                ArgBuild {
                    eager: true,
                    allow_missing: true,
                    raw_const: false,
                },
                source,
            )?;
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
            let updated = call(heap, names, primitive, arglist, env, source)?;
            stack.push(stack_roots.protect(updated));
        }
        Step::StartSubsetN(prim, source, end_pc) => {
            let lhs = *stack.last().ok_or_else(invalid)?;
            let lhs = force_if_promise(heap, names, lhs)?;
            if value_is_object(heap, names, lhs) {
                stack.pop();
                let res = dispatch_object_subset(heap, names, env, prim, source, lhs)?;
                stack.push(stack_roots.protect(res));
                return Ok(Some(end_pc));
            }
        }
        Step::SubsetN(prim, source, nargs) => {
            let len = stack.len();
            if len < nargs + 1 {
                return Err(invalid().into());
            }
            let mut all_args: Vec<CallArg> = Vec::with_capacity(nargs + 1);
            for (idx, v) in stack.drain(len - nargs - 1..).enumerate() {
                all_args.push(CallArg {
                    kind: if idx == 0 {
                        CallArgKind::Data(v)
                    } else {
                        CallArgKind::Value(v)
                    },
                    tag: ValueId::NIL,
                });
            }
            let arglist = build_call_args(
                heap,
                names,
                env,
                &all_args,
                ArgBuild {
                    eager: true,
                    allow_missing: true,
                    raw_const: false,
                },
                source,
            )?;
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
            let res = call(heap, names, primitive, arglist, env, source)?;
            stack.push(stack_roots.protect(res));
        }
        Step::StartSubassignN(prim, source, end_pc) => {
            let len = stack.len();
            if len < 2 {
                return Err(invalid().into());
            }
            let lhs = force_if_promise(heap, names, stack[len - 2])?;
            if value_is_object(heap, names, lhs) {
                let rhs = stack.pop().ok_or_else(invalid)?;
                let _ = stack.pop().ok_or_else(invalid)?;
                let updated = dispatch_object_subassign(heap, names, env, prim, source, lhs, rhs)?;
                stack.push(stack_roots.protect(updated));
                return Ok(Some(end_pc));
            }
        }
        Step::SubassignN(prim, source, nargs) => {
            let len = stack.len();
            if len < nargs + 2 {
                return Err(invalid().into());
            }
            let indices: Vec<ValueId> = stack.drain(len - nargs..).collect();
            let rhs = stack.pop().ok_or_else(invalid)?;
            let lhs = stack.pop().ok_or_else(invalid)?;
            let mut all_args: Vec<CallArg> = Vec::with_capacity(nargs + 2);
            all_args.push(CallArg {
                kind: CallArgKind::Data(lhs),
                tag: ValueId::NIL,
            });
            for idx_val in indices {
                all_args.push(CallArg {
                    kind: CallArgKind::Value(idx_val),
                    tag: ValueId::NIL,
                });
            }
            let value_sym = {
                let sym = names.intern_symbol("value");
                heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
            };
            all_args.push(CallArg {
                kind: CallArgKind::Data(rhs),
                tag: value_sym,
            });
            let arglist = build_call_args(
                heap,
                names,
                env,
                &all_args,
                ArgBuild {
                    eager: true,
                    allow_missing: true,
                    raw_const: false,
                },
                source,
            )?;
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
            let updated = call(heap, names, primitive, arglist, env, source)?;
            stack.push(stack_roots.protect(updated));
        }
        Step::Dollar(source, sym_val) => {
            let lhs = stack.pop().ok_or_else(invalid)?;
            let lhs_prom = heap.alloc(RObject::Promise {
                expr: lhs,
                env,
                value: lhs,
            });
            let tail = heap.alloc(RObject::Pairlist {
                car: sym_val,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let args = stack_roots.protect(heap.alloc(RObject::Pairlist {
                car: lhs_prom,
                cdr: tail,
                tag: ValueId::NIL,
            }));
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOLLAR)));
            let res = call(heap, names, primitive, args, env, source)?;
            stack.push(stack_roots.protect(res));
        }
        Step::DollarGets(source, sym_val) => {
            let rhs = stack.pop().ok_or_else(invalid)?;
            let lhs = stack.pop().ok_or_else(invalid)?;
            let lhs_prom = heap.alloc(RObject::Promise {
                expr: lhs,
                env,
                value: lhs,
            });
            let rhs_prom = heap.alloc(RObject::Promise {
                expr: rhs,
                env,
                value: rhs,
            });
            let value_sym = {
                let sym = names.intern_symbol("value");
                heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
            };
            let tail2 = heap.alloc(RObject::Pairlist {
                car: rhs_prom,
                cdr: ValueId::NIL,
                tag: value_sym,
            });
            let tail1 = heap.alloc(RObject::Pairlist {
                car: sym_val,
                cdr: tail2,
                tag: ValueId::NIL,
            });
            let args = stack_roots.protect(heap.alloc(RObject::Pairlist {
                car: lhs_prom,
                cdr: tail1,
                tag: ValueId::NIL,
            }));
            let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOLLAR_ASSIGN)));
            let updated = call(heap, names, primitive, args, env, source)?;
            stack.push(stack_roots.protect(updated));
        }
        _ => return Err(invalid().into()),
    }

    Ok(None)
}
