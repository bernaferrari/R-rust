//! GNU v12 bytecode VM (`bcEval`) for blocks, switches, control flow,
//! nested loops, short-circuit operators, guarded builtins, and closures.
//! Every control-flow graph is verified to a fixed point for both operand
//! stack depth and `for`-loop frame depth before a single instruction runs.
use super::super::{
    EvalError, EvalResult, MAX_BLOCK, SymId, SymbolInterner, call, eval_symbol, ids,
};
use super::{
    BytecodeChunk, Decode, GETFUN, GETVAR, Heap, Instruction, LDCONST, Op, RETURN, RObject,
    VERSION, ValueId, Word, constant, instructions,
};
use crate::object::NA_INTEGER;

const MAX_VM_WORDS: usize = 512;
const MAX_FOR_DEPTH: u8 = 16;

const GOTO: Word = 2_i32.to_le_bytes();
const BRIFNOT: Word = 3_i32.to_le_bytes();
const POP: Word = 4_i32.to_le_bytes();
const DUP: Word = 5_i32.to_le_bytes();
const STARTFOR: Word = 11_i32.to_le_bytes();
const STEPFOR: Word = 12_i32.to_le_bytes();
const ENDFOR: Word = 13_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();
const LDTRUE: Word = 18_i32.to_le_bytes();
const LDFALSE: Word = 19_i32.to_le_bytes();
const SETVAR: Word = 22_i32.to_le_bytes();
const MAKECLOSURE: Word = 41_i32.to_le_bytes();
const AND1ST: Word = 88_i32.to_le_bytes();
const AND2ND: Word = 89_i32.to_le_bytes();
const OR1ST: Word = 90_i32.to_le_bytes();
const OR2ND: Word = 91_i32.to_le_bytes();
const VISIBLE: Word = 94_i32.to_le_bytes();
const SETVAR2: Word = 95_i32.to_le_bytes();
const SWAP: Word = 100_i32.to_le_bytes();
const DUP2ND: Word = 101_i32.to_le_bytes();
const SWITCH: Word = 102_i32.to_le_bytes();
const RETURNJMP: Word = 103_i32.to_le_bytes();
const BASEGUARD: Word = 123_i32.to_le_bytes();

#[derive(Debug, Clone, Copy)]
struct ClosureSpec {
    formals: ValueId,
    code: ValueId,
    body: ValueId,
    srcref: ValueId,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Get(SymId),
    Load(ValueId),
    Logical(bool),
    Unary(ids::PrimitiveId, ValueId, ValueId),
    Predicate(ids::PrimitiveId),
    Binary(ids::PrimitiveId, ValueId, [ValueId; 2]),
    Call(usize),
    MakeClosure(usize),
    Set(ValueId),
    SetSuper(ValueId),
    Pop,
    Dup,
    Swap,
    Dup2nd,
    Invisible,
    Visible,
    Jump(usize),
    Branch(ValueId, usize),
    And1st(ValueId, usize),
    And2nd(ValueId),
    Or1st(ValueId, usize),
    Or2nd(ValueId),
    BaseGuard(ValueId, SymId, usize),
    StartFor(ValueId, ValueId, usize),
    AdvanceFor(usize),
    EndFor,
    Next,
    Break,
    LoopReturn,
    Return,
    ReturnJmp,
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Switch {
    selector: SymId,
    source: ValueId,
    offsets: Box<[usize]>,
    block: Block,
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Block {
    steps: Box<[Option<(Step, usize)>]>,
    calls: Box<[Instruction]>,
    closures: Box<[ClosureSpec]>,
}

fn symbol(heap: &Heap, id: ValueId) -> Result<SymId, Decode> {
    match heap.object(id) {
        Some(RObject::Symbol { name, .. }) => Ok(*name),
        _ => Err(Decode::Invalid),
    }
}

fn decode_closure_spec(
    heap: &Heap,
    chunk: &BytecodeChunk,
    index: Word,
) -> Result<ClosureSpec, Decode> {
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
    Ok(ClosureSpec {
        formals,
        code,
        body,
        srcref,
    })
}

pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<Option<Instruction>, Decode> {
    let [
        VERSION,
        GETVAR,
        index,
        SWITCH,
        call,
        names,
        chars,
        table,
        ..,
    ] = words
    else {
        // Leave single constants and variables to the leaf decoder so
        // Op::PoolConstant / Op::Variable stay zero-overhead.
        if words.len() > MAX_VM_WORDS
            || words.len() < 3
            || matches!(words, [VERSION, LDCONST | GETVAR, _, RETURN])
            || !matches!(
                words,
                [
                    VERSION,
                    GETVAR | LDCONST | LDNULL | LDTRUE | LDFALSE | GETFUN | MAKECLOSURE | BASEGUARD,
                    ..,
                    RETURN | RETURNJMP
                ]
            )
        {
            return Ok(None);
        }
        let source = *chunk.constants.first().ok_or(Decode::Invalid)?;
        let mut incoming = vec![0u64; words.len()];
        incoming[1] = 1; // one entry, empty stack
        let block = validate(heap, chunk, words, 1, incoming, Layout::Program)?;
        return Ok(Some(Instruction {
            source,
            op: Op::Block(block),
        }));
    };
    if words.len() > MAX_VM_WORDS
        || constant(chunk, *names)? != ValueId::NIL
        || constant(chunk, *chars)? != ValueId::NIL
    {
        return Err(Decode::Unsupported);
    }
    let selector = symbol(heap, constant(chunk, *index)?)?;
    let source = constant(chunk, *call)?;
    if !matches!(heap.object(source), Some(RObject::Language { .. })) {
        return Err(Decode::Invalid);
    }
    let Some(RObject::Integer(targets)) = heap.object(constant(chunk, *table)?) else {
        return Err(Decode::Invalid);
    };
    if !(2..=MAX_VM_WORDS).contains(&targets.len()) {
        return Err(Decode::Unsupported);
    }
    let mut incoming = vec![0u64; words.len()];
    let mut offsets = Vec::with_capacity(targets.len());
    let pc = 8;
    for &target in targets {
        let dest = usize::try_from(target).map_err(|_| Decode::Invalid)?;
        if !(pc..words.len()).contains(&dest) {
            return Err(Decode::Invalid);
        }
        offsets.push(dest);
        incoming[dest] = 1;
    }
    let plan = Switch {
        selector,
        source,
        offsets: offsets.into_boxed_slice(),
        block: validate(heap, chunk, words, pc, incoming, Layout::Switch)?,
    };
    Ok(Some(Instruction {
        source,
        op: Op::Switch(Box::new(plan)),
    }))
}

pub(super) fn assign(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
) -> Result<(), crate::eval::RSignal> {
    assign_inner(heap, names, env, name, value, false)
}

fn assign_inner(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
    inherits: bool,
) -> Result<(), crate::eval::RSignal> {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let promise = heap.alloc(RObject::Promise {
        expr: value,
        env,
        value,
    });
    let tail = heap.alloc(RObject::Pairlist {
        car: promise,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: name,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let visible = heap.eval.visible;
    crate::apply::assign_form(heap, names, args, env, inherits)?;
    heap.eval.visible = visible;
    Ok(())
}

pub(super) fn binary(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        44 => ids::ADD,
        45 => ids::SUB,
        46 => ids::MUL,
        47 => ids::DIV,
        48 => ids::POW,
        51 => ids::EQ,
        52 => ids::NE,
        53 => ids::LT,
        54 => ids::LE,
        55 => ids::GE,
        56 => ids::GT,
        57 => ids::AND,
        58 => ids::OR,
        120 => ids::COLON,
        _ => return None,
    })
}

fn unary(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        42 => ids::SUB,
        43 => ids::ADD,
        49 => ids::SQRT,
        50 => ids::EXP,
        59 => ids::NOT,
        121 => ids::SEQ_ALONG,
        122 => ids::SEQ_LEN,
        _ => return None,
    })
}

fn predicate(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        75 => ids::IS_NULL,
        76 => ids::IS_LOGICAL_FN,
        77 => ids::IS_INTEGER_FN,
        78 => ids::IS_DOUBLE_FN,
        79 => ids::IS_COMPLEX,
        80 => ids::IS_CHARACTER_FN,
        81 => ids::IS_SYMBOL,
        82 => ids::IS_OBJECT,
        83 => ids::IS_NUMERIC_FN,
        _ => return None,
    })
}

// GNU targets are absolute word offsets. Only the structured loop decoder
// can designate the two external destinations that re-enter its controller.
// Full programs (`Layout::Program` / `Layout::Switch`) verify arbitrary
// structured CFGs including nested loops to a fixed point.
#[derive(Clone, Copy)]
pub(super) enum Layout {
    Program,
    Switch,
    Fragment,
    Body {
        start: usize,
        next: usize,
        exit: usize,
    },
}

impl Layout {
    fn local(self, word: Word) -> Result<usize, Decode> {
        let absolute = usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)?;
        match self {
            Self::Body { start, .. } => {
                // Word zero in the synthetic fragment holds the version.
                Ok(absolute.checked_sub(start).ok_or(Decode::Invalid)? + 1)
            }
            Self::Fragment => Err(Decode::Unsupported),
            _ => Ok(absolute),
        }
    }

    fn jump(self, word: Word) -> Result<Step, Decode> {
        if let Self::Body { next, exit, .. } = self {
            let dest = usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)?;
            if dest == next {
                return Ok(Step::Next);
            }
            if dest == exit {
                return Ok(Step::Break);
            }
        }
        Ok(Step::Jump(self.local(word)?))
    }

    fn allows_back_edges(self) -> bool {
        matches!(self, Self::Program | Self::Switch)
    }
}

// Loop fragments return a single value unless a control transfer leaves
// the body. The artificial RETURN corresponds to the original trailing POP.
pub(super) fn fragment(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
    source: ValueId,
    layout: Layout,
) -> Result<Instruction, Decode> {
    if words.is_empty() || words.len() > MAX_VM_WORDS - 2 {
        return Err(Decode::Invalid);
    }
    let mut code = Vec::with_capacity(words.len() + 2);
    code.push(VERSION);
    code.extend_from_slice(words);
    code.push(RETURN);
    let mut incoming = vec![0u64; code.len()];
    incoming[1] = 1;
    let block = validate(heap, chunk, &code, 1, incoming, layout)?;
    Ok(Instruction {
        source,
        op: Op::Block(block),
    })
}

fn validate(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
    start_pc: usize,
    mut incoming: Vec<u64>,
    layout: Layout,
) -> Result<Block, Decode> {
    let mut steps = vec![None; words.len()];
    let mut calls = Vec::new();
    let mut closures = Vec::new();

    // Phase 1: Decode instruction stream linearly and check instruction boundaries.
    let mut pc = start_pc;
    while pc < words.len() {
        let (op, width) = match &words[pc..] {
            [GETVAR, i, ..] => (Step::Get(symbol(heap, constant(chunk, *i)?)?), 2),
            [LDCONST, i, ..] => (Step::Load(constant(chunk, *i)?), 2),
            [LDNULL, ..] => (Step::Load(ValueId::NIL), 1),
            [LDTRUE, ..] => (Step::Logical(true), 1),
            [LDFALSE, ..] => (Step::Logical(false), 1),
            [GETFUN, ..] => {
                let (instruction, width) = super::calls::decode(heap, chunk, &words[pc..])?;
                let index = calls.len();
                calls.push(instruction);
                (Step::Call(index), width)
            }
            [MAKECLOSURE, i, ..] => {
                let spec = decode_closure_spec(heap, chunk, *i)?;
                let index = closures.len();
                closures.push(spec);
                (Step::MakeClosure(index), 2)
            }
            [opcode, index, ..] if binary(*opcode).is_some() => {
                let primitive = binary(*opcode).ok_or(Decode::Unsupported)?;
                let source = constant(chunk, *index)?;
                let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
                    return Err(Decode::Invalid);
                };
                let (left, tail) =
                    crate::prim::pairlist_car_cdr(heap, *cdr).ok_or(Decode::Unsupported)?;
                let Some((right, ValueId::NIL)) = crate::prim::pairlist_car_cdr(heap, tail) else {
                    return Err(Decode::Unsupported);
                };
                (Step::Binary(primitive, source, [left, right]), 2)
            }
            [opcode, index, ..] if unary(*opcode).is_some() => {
                let primitive = unary(*opcode).ok_or(Decode::Unsupported)?;
                let source = constant(chunk, *index)?;
                let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
                    return Err(Decode::Invalid);
                };
                let Some((arg, ValueId::NIL)) = crate::prim::pairlist_car_cdr(heap, *cdr) else {
                    return Err(Decode::Unsupported);
                };
                (Step::Unary(primitive, source, arg), 2)
            }
            [opcode, ..] if predicate(*opcode).is_some() => {
                let primitive = predicate(*opcode).ok_or(Decode::Unsupported)?;
                (Step::Predicate(primitive), 1)
            }
            [SETVAR, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::Set(name), 2)
            }
            [SETVAR2, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::SetSuper(name), 2)
            }
            [POP, ..] => (Step::Pop, 1),
            [DUP, ..] => (Step::Dup, 1),
            [SWAP, ..] => (Step::Swap, 1),
            [DUP2ND, ..] => (Step::Dup2nd, 1),
            [INVISIBLE, ..] => (Step::Invisible, 1),
            [VISIBLE, ..] => (Step::Visible, 1),
            [GOTO, i, ..] => (layout.jump(*i)?, 2),
            [BRIFNOT, call, target, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::Branch(source, layout.local(*target)?), 3)
            }
            [AND1ST, call, target, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::And1st(source, layout.local(*target)?), 3)
            }
            [AND2ND, call, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::And2nd(source), 2)
            }
            [OR1ST, call, target, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::Or1st(source, layout.local(*target)?), 3)
            }
            [OR2ND, call, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::Or2nd(source), 2)
            }
            [BASEGUARD, call, target, ..] => {
                let source = constant(chunk, *call)?;
                let Some(RObject::Language { car, .. }) = heap.object(source) else {
                    return Err(Decode::Invalid);
                };
                let head = symbol(heap, *car)?;
                let dest = layout.local(*target)?;
                (Step::BaseGuard(source, head, dest), 3)
            }
            [STARTFOR, call, var, step, ..] if layout.allows_back_edges() => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                let var_sym = constant(chunk, *var)?;
                symbol(heap, var_sym)?;
                let step_pc = layout.local(*step)?;
                (Step::StartFor(source, var_sym, step_pc), 4)
            }
            [STEPFOR, body, ..] if layout.allows_back_edges() => {
                let body_pc = layout.local(*body)?;
                (Step::AdvanceFor(body_pc), 2)
            }
            [ENDFOR, ..] if layout.allows_back_edges() => (Step::EndFor, 1),
            [RETURN, _, ..] if matches!(layout, Layout::Body { .. }) => (Step::LoopReturn, 1),
            [RETURN, _, ..] if matches!(layout, Layout::Fragment) => {
                return Err(Decode::Unsupported);
            }
            [RETURN, ..] => (Step::Return, 1),
            [RETURNJMP, ..] => (Step::ReturnJmp, 1),
            _ => return Err(Decode::Unsupported),
        };
        let next = pc + width;
        if next > words.len() {
            return Err(Decode::Invalid);
        }
        steps[pc] = Some((op, next));
        pc = next;
    }

    // Verify every jump target lands on a decoded instruction boundary and
    // respect fragment/body acyclicity even for dead jumps.
    for (pc, entry) in steps.iter().enumerate() {
        let Some(&(op, next)) = entry.as_ref() else {
            continue;
        };
        let target = match op {
            Step::Jump(dest)
            | Step::Branch(_, dest)
            | Step::And1st(_, dest)
            | Step::Or1st(_, dest)
            | Step::BaseGuard(_, _, dest)
            | Step::StartFor(_, _, dest)
            | Step::AdvanceFor(dest) => Some(dest),
            _ => None,
        };
        if let Some(dest) = target {
            if !layout.allows_back_edges() && dest < next {
                return Err(Decode::Unsupported);
            }
            if dest < start_pc || dest >= words.len() || steps[dest].is_none() {
                return Err(Decode::Invalid);
            }
            if matches!(
                op,
                Step::And1st(_, _) | Step::Or1st(_, _) | Step::BaseGuard(_, _, _)
            ) && dest < next
            {
                return Err(Decode::Invalid);
            }
        }
        // Entry points must also land on instruction boundaries.
        if incoming[pc] != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }

    // Phase 2: Fixed-point stack-depth and for-frame-depth verification.
    let mut for_depths: Vec<Option<u8>> = vec![None; words.len()];
    let mut worklist = Vec::new();
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 {
            for_depths[pc] = Some(0);
            worklist.push(pc);
        }
    }

    let push_bits = |depths: u64| -> Result<u64, Decode> {
        if depths & (1u64 << 63) != 0 {
            return Err(Decode::Unsupported);
        }
        Ok(depths << 1)
    };

    let propagate = |dest: usize,
                     new_depths: u64,
                     new_for: u8,
                     steps: &[Option<(Step, usize)>],
                     incoming: &mut [u64],
                     for_depths: &mut [Option<u8>],
                     worklist: &mut Vec<usize>|
     -> Result<(), Decode> {
        if dest >= steps.len() || steps[dest].is_none() {
            return Err(Decode::Invalid);
        }
        if let Some(existing) = for_depths[dest] {
            if existing != new_for {
                return Err(Decode::Invalid);
            }
        } else {
            for_depths[dest] = Some(new_for);
        }
        let merged = incoming[dest] | new_depths;
        if merged != incoming[dest] {
            incoming[dest] = merged;
            worklist.push(dest);
        }
        Ok(())
    };

    while let Some(pc) = worklist.pop() {
        let Some((op, next)) = steps[pc] else {
            return Err(Decode::Invalid);
        };
        let depths = incoming[pc];
        let fdepth = for_depths[pc].unwrap_or(0);

        match op {
            Step::Get(_)
            | Step::Load(_)
            | Step::Logical(_)
            | Step::Call(_)
            | Step::MakeClosure(_) => {
                let after = push_bits(depths)?;
                propagate(
                    next,
                    after,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Dup => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths)?;
                propagate(
                    next,
                    after,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Dup2nd => {
                if depths & 3 != 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths)?;
                propagate(
                    next,
                    after,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Swap => {
                if depths & 3 != 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Set(_) | Step::SetSuper(_) | Step::Unary(..) | Step::Predicate(_) => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Invisible | Step::Visible => {
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Pop => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths >> 1,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Binary(..) | Step::And2nd(_) | Step::Or2nd(_) => {
                if depths & 3 != 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths >> 1,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Jump(dest) => {
                propagate(
                    dest,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Branch(_, dest) => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                let after = depths >> 1;
                propagate(
                    dest,
                    after,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    after,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::And1st(_, dest) | Step::Or1st(_, dest) => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    dest,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::BaseGuard(_, _, dest) => {
                let skip_depths = push_bits(depths)?;
                propagate(
                    dest,
                    skip_depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::StartFor(_, _, step_pc) => {
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
                if fdepth >= MAX_FOR_DEPTH {
                    return Err(Decode::Unsupported);
                }
                propagate(
                    step_pc,
                    depths >> 1,
                    fdepth + 1,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::AdvanceFor(body_pc) => {
                if fdepth == 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    body_pc,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fdepth,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::EndFor => {
                if fdepth == 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths)?;
                propagate(
                    next,
                    after,
                    fdepth - 1,
                    &steps,
                    &mut incoming,
                    &mut for_depths,
                    &mut worklist,
                )?;
            }
            Step::Next | Step::Break => {
                if depths != 1 {
                    return Err(Decode::Invalid);
                }
            }
            Step::Return | Step::ReturnJmp | Step::LoopReturn => {
                if !matches!(layout, Layout::Switch) && fdepth == 0 && depths != 2 {
                    return Err(Decode::Invalid);
                }
                if depths & 1 != 0 {
                    return Err(Decode::Invalid);
                }
            }
        }
    }

    Ok(Block {
        steps: steps.into_boxed_slice(),
        calls: calls.into_boxed_slice(),
        closures: closures.into_boxed_slice(),
    })
}

fn base_guard_holds(heap: &Heap, env: ValueId, sym: SymId) -> bool {
    let base_env = heap.packages.base_env_id;
    let base_ns = heap.packages.base_namespace_id;
    let mut cur = env;
    for _ in 0..256 {
        if cur == ValueId::NIL || cur == ValueId::EMPTY_ENV {
            return false;
        }
        if Some(cur) == base_env || Some(cur) == base_ns {
            return crate::env::lookup_in_frame(heap, cur, sym).is_some();
        }
        if let Some(binding) = crate::env::lookup_in_frame(heap, cur, sym) {
            if binding.active {
                return false;
            }
            if matches!(
                heap.object(binding.value),
                Some(RObject::Closure { .. } | RObject::Primitive(_) | RObject::Promise { .. })
            ) {
                return false;
            }
        }
        cur = match heap.object(cur) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => return false,
        };
    }
    false
}

fn is_factor(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, names, value, "class")
        .and_then(|id| heap.object(id))
        .is_some_and(|obj| {
            matches!(obj, RObject::String(classes) if classes.iter().any(|&s| names.string_text(s) == "factor"))
        })
}

fn short_circuit_scalar(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    value: ValueId,
    side: char,
    operator: &str,
    source: ValueId,
) -> Result<i32, crate::eval::RSignal> {
    let value = crate::eval::force_if_promise(heap, names, value)?;
    let valid = match heap.object(value) {
        Some(RObject::Logical(_) | RObject::Real(_) | RObject::Complex(_)) => true,
        Some(RObject::Integer(_)) => !is_factor(heap, names, value),
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            crate::object::AltrepLogicalType::Unknown => false,
            crate::object::AltrepLogicalType::Integer => !is_factor(heap, names, value),
            _ => true,
        },
        _ => false,
    };
    if !valid {
        crate::eval::set_error_call(heap, names, source);
        return Err(
            EvalError::Condition(format!("invalid '{side}' type in 'x {operator} y'")).into(),
        );
    }
    let obj = heap.object(value);
    let len = obj.and_then(crate::altrep::vector_len).unwrap_or(0);
    match len {
        0 => Ok(NA_INTEGER),
        1 => {
            let res = match obj {
                Some(RObject::Logical(v)) => v[0],
                Some(RObject::Integer(v)) => {
                    if v[0] == NA_INTEGER {
                        NA_INTEGER
                    } else {
                        i32::from(v[0] != 0)
                    }
                }
                Some(RObject::Real(v)) => {
                    if v[0].is_nan() {
                        NA_INTEGER
                    } else {
                        i32::from(v[0] != 0.0)
                    }
                }
                Some(RObject::Complex(v)) => {
                    if v[0].r.is_nan() || v[0].i.is_nan() {
                        NA_INTEGER
                    } else {
                        i32::from(v[0].r != 0.0 || v[0].i != 0.0)
                    }
                }
                Some(RObject::Altrep(provider)) => match provider.logical_type() {
                    crate::object::AltrepLogicalType::Logical => obj
                        .and_then(|o| crate::altrep::int_elt(o, 0))
                        .unwrap_or(NA_INTEGER),
                    crate::object::AltrepLogicalType::Integer => {
                        match obj
                            .and_then(|o| crate::altrep::int_elt(o, 0))
                            .unwrap_or(NA_INTEGER)
                        {
                            NA_INTEGER => NA_INTEGER,
                            v => i32::from(v != 0),
                        }
                    }
                    crate::object::AltrepLogicalType::Real => {
                        let v = obj
                            .and_then(|o| crate::altrep::real_elt(o, 0))
                            .unwrap_or(f64::NAN);
                        if v.is_nan() {
                            NA_INTEGER
                        } else {
                            i32::from(v != 0.0)
                        }
                    }
                    _ => NA_INTEGER,
                },
                _ => NA_INTEGER,
            };
            Ok(res)
        }
        n => {
            crate::eval::set_error_call(heap, names, source);
            Err(EvalError::Condition(format!("'length = {n}' in coercion to 'logical(1)'")).into())
        }
    }
}

enum ForElements {
    Integers(Vec<i32>),
    References(Vec<ValueId>),
}

impl ForElements {
    fn len(&self) -> usize {
        match self {
            Self::Integers(v) => v.len(),
            Self::References(v) => v.len(),
        }
    }
}

struct ForFrame {
    symbol: ValueId,
    elements: ForElements,
    index: usize,
}

fn sync_for_roots(frame: &crate::roots::RootFrame, for_stack: &[ForFrame]) {
    let mut live = Vec::new();
    for entry in for_stack {
        if let ForElements::References(values) = &entry.elements
            && entry.index < values.len()
        {
            live.extend_from_slice(&values[entry.index..]);
        }
    }
    frame.replace_all(&live);
}

impl Switch {
    fn unary(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
        id: crate::primitive_ids::PrimitiveId,
        value: ValueId,
    ) -> EvalResult {
        let roots = heap.eval.eval_roots.frame();
        let args = roots.protect(heap.alloc(RObject::Pairlist {
            car: value,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        }));
        let primitive = roots.protect(heap.alloc(RObject::Primitive(id)));
        call(heap, names, primitive, args, env, self.source)
    }

    pub(in crate::eval::jit) fn execute(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        env: ValueId,
    ) -> EvalResult {
        let roots = heap.eval.eval_roots.frame();
        let selector = roots.protect(eval_symbol(heap, names, self.selector, env)?);
        let object = heap
            .object(selector)
            .filter(|obj| crate::altrep::vector_len(obj) == Some(1))
            .ok_or(EvalError::TypeError("EXPR must be a length 1 vector"))?;
        if matches!(object, RObject::String(_)) {
            return Err(EvalError::TypeError(
                "numeric EXPR required for 'switch' without named alternatives",
            )
            .into());
        }
        // asInteger is not generic here. Coerce a bare scalar so class
        // methods cannot intercept the switch or suppress coercion warnings.
        let n = if let Some(i) = crate::altrep::int_elt(object, 0) {
            let class = crate::attrib::get_attrib(heap, names, selector, "class")
                .and_then(|id| heap.object(id));
            if let Some(RObject::String(classes)) = class
                && classes.iter().any(|&s| names.string_text(s) == "factor")
            {
                let msg = concat!(
                    "EXPR is a \"factor\", treated as integer.\n",
                    " Consider using 'switch(as.character( * ), ...)' instead."
                );
                let warning = crate::apply::make_condition(
                    heap,
                    names,
                    msg,
                    self.source,
                    &["simpleWarning", "warning", "condition"],
                    None,
                )?;
                self.unary(heap, names, env, ids::WARNING, warning)?;
            }
            i
        } else if let RObject::Raw(raw) = object {
            i32::from(raw[0])
        } else if matches!(object, RObject::List(_) | RObject::Expression(_)) {
            0
        } else {
            let bare = heap.alloc(object.clone());
            let value = self.unary(heap, names, env, ids::AS_INTEGER, bare)?;
            heap.object(value)
                .and_then(|obj| crate::altrep::int_elt(obj, 0))
                .unwrap_or(0)
        };
        let index = if n > 0 {
            n as usize - 1
        } else {
            self.offsets.len()
        };
        let pc = self
            .offsets
            .get(index)
            .copied()
            .unwrap_or(self.offsets[self.offsets.len() - 1]);
        self.block.execute(heap, names, env, pc)
    }
}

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
        let stack_roots = heap.eval.eval_roots.frame();
        let mut stack: Vec<ValueId> = Vec::new();
        let mut for_stack: Vec<ForFrame> = Vec::new();
        let invalid = || EvalError::Condition("invalid byte code constant".into());
        loop {
            let current_pc = pc;
            let (step, next) = self.steps.get(pc).copied().flatten().ok_or_else(invalid)?;
            pc = next;
            match step {
                Step::Jump(dest) => {
                    if dest <= current_pc {
                        stack_roots.replace_all(&stack);
                        crate::eval::eval_entry_guard(heap)?;
                        crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
                    }
                    pc = dest;
                }
                Step::Branch(source, dest) => {
                    let test = stack.pop().ok_or_else(invalid)?;
                    let test = crate::eval::force_if_promise(heap, names, test)?;
                    if !crate::eval::condition_truth(heap, Some(names), test).inspect_err(|_| {
                        crate::eval::set_error_call(heap, names, source);
                    })? {
                        if dest <= current_pc {
                            stack_roots.replace_all(&stack);
                            crate::eval::eval_entry_guard(heap)?;
                            crate::eval::maybe_collect_at_iteration_boundary(
                                heap,
                                &Ok(ValueId::NIL),
                            );
                        }
                        pc = dest;
                    }
                }
                Step::And1st(source, dest) => {
                    let lhs = stack.pop().ok_or_else(invalid)?;
                    let val = short_circuit_scalar(heap, names, lhs, 'x', "&&", source)?;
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
                    let rhs_val = short_circuit_scalar(heap, names, rhs, 'y', "&&", source)?;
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
                    let val = short_circuit_scalar(heap, names, lhs, 'x', "||", source)?;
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
                    let rhs_val = short_circuit_scalar(heap, names, rhs, 'y', "||", source)?;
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
                        let value = crate::eval::eval(heap, names, source, env)?;
                        stack.push(stack_roots.protect(value));
                        pc = skip;
                    }
                }
                Step::StartFor(source, var_sym, step_pc) => {
                    let seq = stack.pop().ok_or_else(invalid)?;
                    let seq = crate::eval::force_if_promise(heap, names, seq)?;
                    let seq = crate::eval::factor_as_character(heap, names, seq);
                    let elements = if let Some(RObject::Integer(values)) = heap.object(seq) {
                        ForElements::Integers(values.clone())
                    } else {
                        let values =
                            crate::eval::sequence_elements(heap, seq).inspect_err(|_| {
                                crate::eval::set_error_call(heap, names, source);
                            })?;
                        ForElements::References(values)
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
                    crate::eval::eval_entry_guard(heap)?;
                    crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
                    let next_item = {
                        let frame = for_stack.last_mut().ok_or_else(invalid)?;
                        if frame.index < frame.elements.len() {
                            let idx = frame.index;
                            frame.index += 1;
                            let sym = frame.symbol;
                            let item = match &frame.elements {
                                ForElements::Integers(v) => Err(v[idx]),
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
                Step::Next => return Err(crate::eval::RSignal::Next(env)),
                Step::Break => return Err(crate::eval::RSignal::Break(env)),
                Step::LoopReturn => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    return Err(crate::eval::RSignal::Return(value, Some(env)));
                }
                Step::Get(name) => {
                    stack.push(stack_roots.protect(eval_symbol(heap, names, name, env)?))
                }
                Step::Call(index) => {
                    let instruction = self.calls.get(index).ok_or_else(invalid)?;
                    stack.push(stack_roots.protect(super::super::execute(
                        instruction,
                        heap,
                        names,
                        env,
                    )?));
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
                    let result = call(heap, names, primitive, args, env, source)?;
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
                    let result = call(heap, names, primitive, args, env, ValueId::NIL)?;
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
                    let result = call(heap, names, primitive, args, env, source)?;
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
                    return Err(crate::eval::RSignal::Return(value, Some(env)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::jit::eval_bytecode;
    use std::rc::Rc;

    #[test]
    fn block_validates_all_stores_before_execution_and_keeps_source_as_metadata() {
        let mut heap = Heap::new();
        heap.eval.jit.disable_bytecode = false;
        let mut names = SymbolInterner::new();
        let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let x = names.intern_symbol("x");
        let target = heap.install_symbol_object(x, ValueId::UNBOUND, ValueId::NIL);
        let value = heap.alloc(RObject::Integer(vec![42]));
        let code = |heap: &mut Heap, words: &[i32]| {
            heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
                code: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
                constants: vec![ValueId::NIL, value, target],
            })))
        };
        // A late underflow and an invalid final index must both precede any write.
        for suffix in [[4, 17], [20, 9], [20, 1]] {
            let mut words = vec![12, 16, 1, 22, 2, 4];
            words.extend(suffix);
            words.push(1);
            let bad = code(&mut heap, &words);
            assert!(eval_bytecode(&mut heap, &mut names, bad, env).is_err());
            assert!(crate::env::lookup_in_frame(&heap, env, x).is_none());
        }
        // { x <- 42L; x }, deliberately replacing the source with NULL.
        let valid = code(&mut heap, &[12, 16, 1, 22, 2, 4, 20, 2, 1]);
        let result = eval_bytecode(&mut heap, &mut names, valid, env).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v == &[42]));
        assert!(heap.eval.visible);
        let hidden = code(&mut heap, &[12, 18, 4, 19, 22, 2, 15, 1]);
        let result = eval_bytecode(&mut heap, &mut names, hidden, env).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Logical(v)) if v == &[0]));
        assert!(!heap.eval.visible);
        heap.eval.jit.disable_bytecode = true;
        assert_eq!(
            eval_bytecode(&mut heap, &mut names, valid, env).unwrap(),
            ValueId::NIL
        );
        assert!(
            matches!(heap.object(crate::env::lookup_in_frame(&heap, env, x).unwrap().value), Some(RObject::Logical(v)) if v == &[0])
        );
    }
}
