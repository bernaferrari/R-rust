//! GNU v12 MAKECLOSURE alone or followed by a local assignment. Retain
//! the nested bytecode with the new closure, before any active binding
//! can inspect or retain it. Longer and guarded programs use source.
use super::super::{EvalResult, MAX_BLOCK, SymbolInterner};
use super::{
    BytecodeChunk, Decode, Heap, Instruction, Op, RETURN, RObject, VERSION, ValueId, Word,
    constant, instructions,
};

const MAKECLOSURE: Word = 41_i32.to_le_bytes();
const SETVAR: Word = 22_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();

#[derive(Debug)]
pub(in crate::eval::jit) struct Closure {
    formals: ValueId,
    code: ValueId,
    body: ValueId,
    srcref: ValueId,
    target: Option<ValueId>,
}

pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<Option<Instruction>, Decode> {
    let (index, target) = match words {
        [VERSION, MAKECLOSURE, i, RETURN] => (*i, None),
        [VERSION, MAKECLOSURE, i, SETVAR, j, INVISIBLE, RETURN] => {
            let target = constant(chunk, *j)?;
            if !matches!(heap.object(target), Some(RObject::Symbol { .. })) {
                return Err(Decode::Invalid);
            }
            (*i, Some(target))
        }
        _ => return Ok(None),
    };
    let Some(RObject::List(parts)) = heap.object(constant(chunk, index)?) else {
        return Err(Decode::Invalid);
    };
    let &[formals, code, srcref] = parts.as_slice() else {
        return Err(Decode::Unsupported);
    };
    let mut cursor = formals;
    for _ in 0..MAX_BLOCK {
        if cursor == ValueId::NIL {
            break;
        }
        let Some(RObject::Pairlist { cdr, tag, .. }) = heap.object(cursor) else {
            return Err(Decode::Invalid);
        };
        if !matches!(heap.object(*tag), Some(RObject::Symbol { .. })) {
            return Err(Decode::Invalid);
        }
        cursor = *cdr;
    }
    if cursor != ValueId::NIL {
        return Err(Decode::Unsupported);
    }
    let Some(RObject::Bytecode(nested)) = heap.object(code) else {
        return Err(Decode::Unsupported);
    };
    if !matches!(instructions(nested)?, [VERSION, _, ..]) {
        return Err(Decode::Unsupported);
    }
    let body = *nested.constants.first().ok_or(Decode::Invalid)?;
    let source = *chunk.constants.first().ok_or(Decode::Invalid)?;
    let plan = Closure {
        formals,
        code,
        body,
        srcref,
        target,
    };
    Ok(Some(Instruction {
        source,
        op: Op::MakeClosure(Box::new(plan)),
    }))
}

impl Closure {
    pub(in crate::eval::jit) fn execute(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
    ) -> EvalResult {
        let roots = heap.eval.eval_roots.frame();
        let mut fun = roots.protect(heap.alloc(RObject::Closure {
            formals: self.formals,
            body: self.body,
            env,
        }));
        if self.srcref != ValueId::NIL {
            fun = roots.protect(crate::prim::copy_with_attrib(
                heap,
                names,
                fun,
                "srcref",
                self.srcref,
            )?);
        }
        heap.register_compiled_body(fun, self.code);
        heap.eval.visible = true;
        if let Some(target) = self.target {
            // A closure is self-evaluating. Route the write through the
            // regular assignment path so locks and active bindings apply.
            let tail = heap.alloc(RObject::Pairlist {
                car: fun,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let args = heap.alloc(RObject::Pairlist {
                car: target,
                cdr: tail,
                tag: ValueId::NIL,
            });
            return crate::apply::assign_form(heap, names, args, env, false);
        }
        Ok(fun)
    }
}
