//! Lower GNU bytecode v12 through specialized decoders (`closure`,
//! `subassign2`, `calls`, `loops`, and `load`) and the full v12 bytecode VM
//! (`bcEval`) in `switch` (see `docs/compatibility-review.md`). Constant zero
//! is source metadata; in particular, LDCONST on a symbol returns the symbol
//! itself, while GETVAR looks it up when the promise is forced.
use super::{Action, Heap, Instruction, Op, RObject, ValueId};
use crate::object::BytecodeChunk;

pub(super) mod calls;
pub(super) mod closure;
pub(super) mod loops;
pub(super) mod subassign2;
pub(super) mod switch;

// gnuser stores each decoded opcode or operand as a little-endian i32.
type Word = [u8; 4];
const VERSION: Word = 12_i32.to_le_bytes();
const RETURN: Word = 1_i32.to_le_bytes();
const LDCONST: Word = 16_i32.to_le_bytes();
const GETVAR: Word = 20_i32.to_le_bytes();
const GETFUN: Word = 23_i32.to_le_bytes();
const CALL: Word = 38_i32.to_le_bytes();

#[derive(Debug)]
pub(super) enum Argument {
    Variable(ValueId),
    Literal { source: ValueId, value: ValueId },
}

enum Decode {
    Unsupported,
    Invalid,
}

fn constant(chunk: &BytecodeChunk, word: Word) -> Result<ValueId, Decode> {
    let index = usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)?;
    chunk.constants.get(index).copied().ok_or(Decode::Invalid)
}

fn instructions(chunk: &BytecodeChunk) -> Result<&[Word], Decode> {
    let (words, tail) = chunk.code.as_chunks::<4>();
    if !tail.is_empty() {
        return Err(Decode::Invalid);
    }
    Ok(words)
}

fn load(heap: &Heap, chunk: &BytecodeChunk) -> Result<Argument, Decode> {
    match instructions(chunk)? {
        [VERSION, LDCONST, index, RETURN] => Ok(Argument::Literal {
            source: *chunk.constants.first().ok_or(Decode::Invalid)?,
            value: constant(chunk, *index)?,
        }),
        [VERSION, GETVAR, index, RETURN] => {
            let symbol = constant(chunk, *index)?;
            if !matches!(heap.object(symbol), Some(RObject::Symbol { .. })) {
                return Err(Decode::Invalid);
            }
            Ok(Argument::Variable(symbol))
        }
        _ => Err(Decode::Unsupported),
    }
}

fn decode(heap: &Heap, chunk: &BytecodeChunk) -> Result<Instruction, Decode> {
    let words = instructions(chunk)?;
    if let Some(instruction) = closure::decode(heap, chunk, words)? {
        return Ok(instruction);
    }
    if let Some(instruction) = subassign2::decode(heap, chunk, words)? {
        return Ok(instruction);
    }
    if let [VERSION, GETFUN, .., CALL, _, RETURN] = words {
        match calls::decode(heap, chunk, &words[1..]) {
            Ok((frame, width)) if width + 2 == words.len() => return Ok(frame),
            Ok(_) | Err(Decode::Unsupported) => {}
            Err(Decode::Invalid) => return Err(Decode::Invalid),
        }
    }
    match loops::decode(heap, chunk, words) {
        Ok(Some(instruction)) => return Ok(instruction),
        Ok(None) | Err(Decode::Unsupported) => {}
        Err(Decode::Invalid) => return Err(Decode::Invalid),
    }
    if let Some(instruction) = switch::decode(heap, chunk, words)? {
        return Ok(instruction);
    }
    match load(heap, chunk)? {
        Argument::Literal { value, .. } => Ok(Instruction {
            source: value,
            op: Op::PoolConstant,
        }),
        Argument::Variable(symbol) => {
            let Some(RObject::Symbol { name, .. }) = heap.object(symbol) else {
                return Err(Decode::Invalid);
            };
            Ok(Instruction {
                source: symbol,
                op: Op::Variable(*name),
            })
        }
    }
}

pub(super) fn lower(heap: &Heap, bytecode: ValueId, body: ValueId) -> Option<Instruction> {
    let RObject::Bytecode(chunk) = heap.object(bytecode)? else {
        return None;
    };
    match decode(heap, chunk) {
        Ok(code) => Some(code),
        Err(Decode::Unsupported) => None,
        Err(Decode::Invalid) => Some(Instruction {
            source: body,
            op: Op::InvalidBytecode,
        }),
    }
}
