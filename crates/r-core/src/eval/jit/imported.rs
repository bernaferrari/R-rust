//! Lower a bounded subset of GNU bytecode v12. Constant zero is source
//! metadata. In particular, LDCONST on a symbol returns the symbol itself,
//! while GETVAR looks it up when the promise is forced.
use super::{Action, Heap, Instruction, Op, RObject, ValueId};
use crate::object::BytecodeChunk;

// gnuser stores each decoded opcode or operand as a little-endian i32.
type Word = [u8; 4];
const VERSION: Word = 12_i32.to_le_bytes();
const RETURN: Word = 1_i32.to_le_bytes();
const LDCONST: Word = 16_i32.to_le_bytes();
const GETVAR: Word = 20_i32.to_le_bytes();
const GETFUN: Word = 23_i32.to_le_bytes();
const MAKEPROM: Word = 29_i32.to_le_bytes();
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
    let [VERSION, GETFUN, fun, params @ .., CALL, call, RETURN] = words else {
        return match load(heap, chunk)? {
            Argument::Literal { value, .. } => Ok(Instruction {
                source: value,
                op: Op::Constant,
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
        };
    };
    // Accept the whole call or none of it. Other argument instructions
    // (tags, missing arguments, dots) keep their existing source path.
    let (pairs, tail) = params.as_chunks::<2>();
    if !tail.is_empty()
        || pairs.is_empty()
        || pairs.len() > super::MAX_BLOCK
        || pairs.iter().any(|pair| pair[0] != MAKEPROM)
    {
        return Err(Decode::Unsupported);
    }
    let Some(RObject::Symbol { name, .. }) = heap.object(constant(chunk, *fun)?) else {
        return Err(Decode::Invalid);
    };
    let source = constant(chunk, *call)?;
    let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
        return Err(Decode::Invalid);
    };
    let mut args = Vec::with_capacity(pairs.len());
    for &[_, index] in pairs {
        let Some(RObject::Bytecode(nested)) = heap.object(constant(chunk, index)?) else {
            return Err(Decode::Invalid);
        };
        args.push(load(heap, nested)?);
    }
    Ok(Instruction {
        source,
        op: Op::Call {
            name: *name,
            args: *cdr,
            action: Action::Promises(args.into_boxed_slice()),
        },
    })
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

// GNU eval.c MAKEPROM skips evaluation for SPECIALSXP. CALL then passes
// CDR(call) to the special form. Use the resolved primitive identity, not
// the source name: a package or user may have rebound it between calls.
// The list is the primitive SPECIALSXP set of the pinned GNU base namespace.
pub(super) fn is_special(id: crate::primitive_ids::PrimitiveId) -> bool {
    use crate::primitive_ids as ids;
    matches!(
        id,
        ids::NS_GET
            | ids::NS_GET3
            | ids::INTERNAL
            | ids::SUBSET
            | ids::EXTRACT
            | ids::SUBSET2_ASSIGN
            | ids::SUBSET_ASSIGN
            | ids::BRACE
            | ids::AT_OP
            | ids::AT_ASSIGN
            | ids::SHORT_AND
            | ids::ASSIGN
            | ids::SUPERASSIGN
            | ids::SHORT_OR
            | ids::TILDE
            | ids::DOLLAR
            | ids::DOLLAR_ASSIGN
            | ids::BREAK
            | ids::CALL_FN
            | ids::DECLARE
            | ids::EXEC
            | ids::EXPRESSION_FN
            | ids::FOR
            | ids::FORCEANDCALL
            | ids::FUNCTION
            | ids::IF
            | ids::LOG
            | ids::MISSING_FN
            | ids::NEXT
            | ids::ON_EXIT
            | ids::QUOTE
            | ids::REP
            | ids::REPEAT
            | ids::RETURN
            | ids::ROUND
            | ids::SIGNIF
            | ids::SUBSTITUTE_FN
            | ids::SWITCH
            | ids::TAILCALL
            | ids::USEMETHOD
            | ids::WHILE
    )
}

pub(super) fn arguments(
    heap: &mut Heap,
    names: &mut super::SymbolInterner,
    env: ValueId,
    args: &[Argument],
    eager: bool,
) -> super::EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut actuals = Vec::with_capacity(args.len());
    for arg in args {
        let (expr, value) = match *arg {
            Argument::Variable(symbol) => (symbol, ValueId::UNBOUND),
            // Keep the expression for substitute() and the literal as
            // its cached value. NULL is distinct from an unforced promise.
            Argument::Literal { source, value } => (source, value),
        };
        let promise = heap.alloc(RObject::Promise { expr, env, value });
        roots.protect(promise);
        // GNU BUILTINSXP evaluates in source order before dispatch.
        // The cached value keeps symbols and calls from evaluating twice
        // when the runtime's primitive argument helpers consume them.
        if eager {
            crate::eval::force_if_promise(heap, names, promise)?;
        }
        actuals.push(promise);
    }
    let mut tail = ValueId::NIL;
    for car in actuals.into_iter().rev() {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag: ValueId::NIL,
        });
    }
    Ok(tail)
}
