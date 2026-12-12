//! GNU eval.c STARTSUBASSIGN2_N / VECSUBASSIGN2. Recognize a complete
//! assignment, including its success branch, before forcing any promises.
use super::super::{
    EvalResult, Heap, RObject, SymId, SymbolInterner, ValueId, call, eval_symbol, ids,
};
use super::{Decode, GETVAR, Instruction, LDCONST, Op, RETURN, VERSION, Word, constant};
use crate::object::BytecodeChunk;
use crate::prim::pairlist_parts;

const POP: Word = 4_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();
const STARTASSIGN: Word = 61_i32.to_le_bytes();
const ENDASSIGN: Word = 62_i32.to_le_bytes();
const GETVAR_MISSOK: Word = 92_i32.to_le_bytes();
const VECSUBASSIGN2: Word = 108_i32.to_le_bytes();
const STARTSUBASSIGN2_N: Word = 111_i32.to_le_bytes();

#[derive(Debug, Clone, Copy)]
enum Load {
    Variable(ValueId, SymId),
    Literal(ValueId),
}

fn variable(heap: &Heap, chunk: &BytecodeChunk, index: Word) -> Result<(ValueId, SymId), Decode> {
    let id = constant(chunk, index)?;
    match heap.object(id) {
        Some(RObject::Symbol { name, .. }) => Ok((id, *name)),
        _ => Err(Decode::Invalid),
    }
}

fn operand(heap: &Heap, chunk: &BytecodeChunk, opcode: Word, index: Word) -> Result<Load, Decode> {
    match opcode {
        GETVAR | GETVAR_MISSOK => {
            let (expr, name) = variable(heap, chunk, index)?;
            Ok(Load::Variable(expr, name))
        }
        LDCONST => Ok(Load::Literal(constant(chunk, index)?)),
        _ => Err(Decode::Unsupported),
    }
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Assignment {
    rhs: Load,
    lhs: SymId,
    index: Load,
    target: ValueId,
    result: Option<SymId>,
    object_expr: ValueId,
    rhs_expr: ValueId,
    value_tag: ValueId,
}

pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<Option<Instruction>, Decode> {
    let [VERSION, op, rest @ ..] = words else {
        return Ok(None);
    };
    // Neither assignment entry may run on an empty evaluation stack.
    let (rhs, rest) = match *op {
        STARTSUBASSIGN2_N | VECSUBASSIGN2 | STARTASSIGN | ENDASSIGN => return Err(Decode::Invalid),
        LDNULL => (Load::Literal(ValueId::NIL), rest),
        GETVAR | LDCONST if matches!(rest, [_, STARTASSIGN, _, STARTSUBASSIGN2_N, ..]) => {
            (operand(heap, chunk, *op, rest[0])?, &rest[1..])
        }
        _ => return Ok(None),
    };
    let [
        STARTASSIGN,
        object,
        STARTSUBASSIGN2_N,
        dispatch,
        label,
        tail @ ..,
    ] = rest
    else {
        return Ok(None);
    };
    let [
        load,
        index,
        VECSUBASSIGN2,
        default,
        ENDASSIGN,
        target,
        after @ ..,
    ] = tail
    else {
        // Matrix and higher rank setters share this prefix.
        return Err(Decode::Unsupported);
    };
    // STARTASSIGN leaves [rhs, cell, object, rhs]. A successful method
    // dispatch replaces the last pair with its result and jumps directly
    // to ENDASSIGN. Otherwise the index load pushes one more value and
    // VECSUBASSIGN2 consumes three. Both paths must join at that opcode.
    let join = words.len() - after.len() - 2;
    if i32::from_le_bytes(*label) != join as i32 {
        return Err(Decode::Invalid);
    }
    let result = match after {
        [INVISIBLE, RETURN] => None,
        [POP, GETVAR, name, RETURN] => Some(variable(heap, chunk, *name)?.1),
        _ => return Err(Decode::Unsupported),
    };
    let (_, lhs) = variable(heap, chunk, *object)?;
    let (target, _) = variable(heap, chunk, *target)?;
    let index = operand(heap, chunk, *load, *index)?;
    let source = constant(chunk, *dispatch)?;
    let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
        return Err(Decode::Invalid);
    };
    if !matches!(
        heap.object(constant(chunk, *default)?),
        Some(RObject::Language { .. })
    ) {
        return Err(Decode::Invalid);
    }
    let (object_expr, tail, _) = pairlist_parts(heap, *cdr).ok_or(Decode::Invalid)?;
    let (_, tail, _) = pairlist_parts(heap, tail).ok_or(Decode::Invalid)?;
    let (rhs_expr, end, value_tag) = pairlist_parts(heap, tail).ok_or(Decode::Invalid)?;
    if end != ValueId::NIL {
        return Err(Decode::Invalid);
    }
    let code = Assignment {
        rhs,
        lhs,
        index,
        target,
        result,
        object_expr,
        rhs_expr,
        value_tag,
    };
    Ok(Some(Instruction {
        source,
        op: Op::Subassign2(Box::new(code)),
    }))
}

fn pair(heap: &mut Heap, car: ValueId, cdr: ValueId, tag: ValueId) -> ValueId {
    heap.alloc(RObject::Pairlist { car, cdr, tag })
}

impl Assignment {
    pub(in crate::eval::jit) fn execute(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
        source: ValueId,
    ) -> EvalResult {
        let roots = heap.eval.eval_roots.frame();
        let rhs = roots.protect(match self.rhs {
            Load::Variable(_, name) => eval_symbol(heap, names, name, env)?,
            Load::Literal(value) => heap.load_constant(names, value)?,
        });
        let lhs = roots.protect(eval_symbol(heap, names, self.lhs, env)?);
        // Keep the compiler's expressions for substitute(), but do not
        // evaluate a language object or symbolic value a second time.
        let object = heap.alloc(RObject::Promise {
            expr: self.object_expr,
            env,
            value: lhs,
        });
        let value = heap.alloc(RObject::Promise {
            expr: self.rhs_expr,
            env,
            value: rhs,
        });
        let index = match self.index {
            Load::Variable(_, name)
                if crate::env::lookup(heap, env, name)
                    .is_some_and(|(_, b)| !b.active && b.value == ValueId::MISSING) =>
            {
                ValueId::MISSING
            }
            Load::Variable(expr, _) => expr,
            Load::Literal(expr) => {
                let value = heap.load_constant(names, expr)?;
                heap.alloc(RObject::Promise { expr, env, value })
            }
        };
        let args = pair(heap, value, ValueId::NIL, self.value_tag);
        let args = pair(heap, index, args, ValueId::NIL);
        let args = roots.protect(pair(heap, object, args, ValueId::NIL));
        let setter = roots.protect(heap.alloc(RObject::Primitive(ids::SUBSET2_ASSIGN)));
        let updated = roots.protect(call(heap, names, setter, args, env, source)?);

        // ENDASSIGN uses the normal local binding write path, including
        // active bindings and locks. The stack retains the original rhs.
        let result = heap.alloc(RObject::Promise {
            expr: source,
            env,
            value: updated,
        });
        let args = pair(heap, result, ValueId::NIL, ValueId::NIL);
        let args = roots.protect(pair(heap, self.target, args, ValueId::NIL));
        crate::apply::assign_form(heap, names, args, env, false)?;
        if let Some(name) = self.result {
            eval_symbol(heap, names, name, env)
        } else {
            heap.eval.visible = false;
            Ok(rhs)
        }
    }
}
