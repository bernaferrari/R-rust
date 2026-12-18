//! Recognize one structured GNU for or while loop, not arbitrary backwards
//! jumps. Validate the complete entry, body, exit and optional surrounding
//! statements before any operand can force a promise or write a binding.
use super::super::{EvalResult, MAX_BLOCK, SymbolInterner, eval_checked};
use super::switch::Layout;
use super::{
    BytecodeChunk, Decode, Heap, Instruction, Op, RETURN, RObject, VERSION, ValueId, Word,
    constant, switch,
};
use crate::eval::{RSignal, condition_truth, force_if_promise, run_for, run_while};
use crate::intern::SymId;

const BRIFNOT: Word = 3_i32.to_le_bytes();
const GOTO: Word = 2_i32.to_le_bytes();
const POP: Word = 4_i32.to_le_bytes();
const STARTFOR: Word = 11_i32.to_le_bytes();
const STEPFOR: Word = 12_i32.to_le_bytes();
const ENDFOR: Word = 13_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();

#[derive(Debug)]
enum Header {
    For { symbol: ValueId, name: SymId },
    While { init: Option<Instruction> },
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Loop {
    header: Header,
    input: Instruction,
    body: Instruction,
    after: Option<Instruction>,
}

fn target(word: Word) -> Result<usize, Decode> {
    usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)
}

pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<Option<Instruction>, Decode> {
    if words.len() > MAX_BLOCK || !matches!(words, [VERSION, .., RETURN]) {
        return Ok(None);
    }
    // Walk opcode boundaries. An index equal to BRIFNOT or STARTFOR is
    // just a pool index. Never search raw words for a branch marker.
    let mut pc = 1;
    while let Some(&word) = words.get(pc) {
        match i32::from_le_bytes(word) {
            3 | 11 => break,
            4 | 17..=19 => pc += 1,
            16 | 20 | 22 => pc += 2,
            _ if switch::binary(word).is_some() => pc += 2,
            _ => return Ok(None),
        }
    }
    let Some(op) = words.get(pc..) else {
        return Ok(None);
    };
    let [_, call, ..] = op else { return Ok(None) };
    let source = constant(chunk, *call)?;
    if !matches!(heap.object(source), Some(RObject::Language { .. })) {
        return Err(Decode::Invalid);
    }
    let part = |slice: &[Word]| switch::fragment(heap, chunk, slice, source, Layout::Fragment);
    let body = |start, end, next, exit| {
        switch::fragment(
            heap,
            chunk,
            &words[start..end],
            source,
            Layout::Body { start, next, exit },
        )
    };
    let (header, input, body, tail) = match op {
        [STARTFOR, _, var, step, ..] => {
            let symbol = constant(chunk, *var)?;
            let Some(RObject::Symbol { name, .. }) = heap.object(symbol) else {
                return Err(Decode::Invalid);
            };
            let start = pc + 4;
            let step = target(*step)?;
            if step == start {
                // GNU R emits `STARTFOR ... start` followed by `STARTLOOPCNTXT`
                // for loops containing `try(...)`; delegate to the general VM.
                return Err(Decode::Unsupported);
            }
            if step < start || step >= words.len() {
                return Err(Decode::Invalid);
            }
            let [POP, STEPFOR, back, ENDFOR, tail @ ..] = &words[step - 1..] else {
                return Err(Decode::Unsupported);
            };
            if target(*back)? != start {
                return Err(Decode::Invalid);
            }
            (
                Header::For {
                    symbol,
                    name: *name,
                },
                part(&words[1..pc])?,
                body(start, step - 1, step, step + 2)?,
                tail,
            )
        }
        [BRIFNOT, _, exit, ..] => {
            let start = pc + 3;
            let exit = target(*exit)?;
            // A forward if without a matching back edge belongs to the
            // ordinary block decoder.
            if exit < start + 3 || exit >= words.len() {
                return Ok(None);
            }
            let [POP, GOTO, back, LDNULL, tail @ ..] = &words[exit - 3..] else {
                return Ok(None);
            };
            let test = target(*back)?;
            // Forward jumps (including an `if (cond) var <- expr` whose
            // `SETVAR` operand happens to equal pool index 4 == `POP` right
            // before `GOTO after_null; LDNULL`) are not while-loop back edges.
            if test >= pc {
                return Ok(None);
            }
            if test == 0 {
                return Err(Decode::Invalid);
            }
            let init = match &words[1..test] {
                [] => None,
                [initial @ .., POP] => Some(part(initial)?),
                _ => return Err(Decode::Unsupported),
            };
            (
                Header::While { init },
                part(&words[test..pc])?,
                body(start, exit - 3, test, exit)?,
                tail,
            )
        }
        _ => return Ok(None),
    };
    let after = match tail {
        [INVISIBLE, RETURN] => None,
        [POP, rest @ .., RETURN] => Some(part(rest)?),
        _ => return Err(Decode::Unsupported),
    };
    let plan = Loop {
        header,
        input,
        body,
        after,
    };
    Ok(Some(Instruction {
        source,
        op: Op::Loop(Box::new(plan)),
    }))
}

impl Loop {
    pub(in crate::eval::jit) fn execute(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
    ) -> EvalResult {
        let run = |heap: &mut Heap, names: &mut SymbolInterner, step: &Instruction| {
            eval_checked(heap, names, step.source, env, Some(step))
        };
        let input = |heap: &mut Heap, names: &mut SymbolInterner| {
            let value = run(heap, names, &self.input)?;
            force_if_promise(heap, names, value)
        };
        let value = match &self.header {
            Header::For { symbol, name } => {
                let seq = input(heap, names)?;
                run_for(
                    heap,
                    names,
                    env,
                    *name,
                    seq,
                    (self.body.source, Some(&self.body)),
                    |heap, names, item| switch::assign(heap, names, env, *symbol, item),
                )
            }
            Header::While { init } => {
                if let Some(first) = init {
                    run(heap, names, first)?;
                }
                run_while(
                    heap,
                    names,
                    env,
                    self.body.source,
                    Some(&self.body),
                    |heap, names| {
                        let value = input(heap, names)?;
                        condition_truth(heap, Some(names), value).inspect_err(|_| {
                            crate::eval::set_error_call(heap, names, self.input.source);
                        })
                    },
                )
            }
        };
        // The body uses the evaluator's signal path, so a return payload
        // survives the iteration GC boundary and bypasses the loop trailer.
        let value = match value {
            Err(RSignal::Return(value, Some(target))) if target == env => return Ok(value),
            other => other?,
        };
        match &self.after {
            Some(after) => run(heap, names, after),
            None => Ok(value),
        }
    }
}
