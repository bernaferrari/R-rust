//! GNU v12 bytecode VM (`bcEval`) covering the complete GNU R v12 instruction
//! set: blocks, named & numeric switches, control flow, loop contexts, nested
//! `for` loops, short-circuit operators, guarded builtins, general call frames,
//! subsetting, subassignment, complex assignments, math ops, and closures.
//! Every control-flow graph is verified to a fixed point for operand stack
//! depth, `for`-loop frame depth, call-frame depth, and loop-context depth
//! before a single instruction runs.
use super::super::{
    EvalError, EvalResult, MAX_BLOCK, SymId, SymbolInterner, call, eval_symbol, ids,
    resolve_call_head,
};
use super::{
    BytecodeChunk, Decode, GETFUN, GETVAR, Heap, Instruction, LDCONST, Op, RETURN, RObject,
    VERSION, ValueId, Word, constant, instructions,
};
use crate::eval::{RSignal, eval_entry_guard, force_if_promise};
use crate::object::NA_INTEGER;

const MAX_VM_WORDS: usize = 4096;
const MAX_FOR_DEPTH: u8 = 16;
const MAX_CALL_DEPTH: u8 = 16;
const MAX_LOOP_CNTXT_DEPTH: u8 = 16;

// GNU R v12 opcodes (exact indices from `compiler:::Opcodes.argc`).
const GOTO: Word = 2_i32.to_le_bytes();
const BRIFNOT: Word = 3_i32.to_le_bytes();
const POP: Word = 4_i32.to_le_bytes();
const DUP: Word = 5_i32.to_le_bytes();
const PRINTVALUE: Word = 6_i32.to_le_bytes();
const STARTLOOPCNTXT: Word = 7_i32.to_le_bytes();
const ENDLOOPCNTXT: Word = 8_i32.to_le_bytes();
const DOLOOPNEXT: Word = 9_i32.to_le_bytes();
const DOLOOPBREAK: Word = 10_i32.to_le_bytes();
const STARTFOR: Word = 11_i32.to_le_bytes();
const STEPFOR: Word = 12_i32.to_le_bytes();
const ENDFOR: Word = 13_i32.to_le_bytes();
const SETLOOPVAL: Word = 14_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();
const LDTRUE: Word = 18_i32.to_le_bytes();
const LDFALSE: Word = 19_i32.to_le_bytes();
const DDVAL: Word = 21_i32.to_le_bytes();
const SETVAR: Word = 22_i32.to_le_bytes();
const GETGLOBFUN: Word = 24_i32.to_le_bytes();
const GETSYMFUN: Word = 25_i32.to_le_bytes();
const GETBUILTIN: Word = 26_i32.to_le_bytes();
const GETINTLBUILTIN: Word = 27_i32.to_le_bytes();
const CHECKFUN: Word = 28_i32.to_le_bytes();
const MAKEPROM: Word = 29_i32.to_le_bytes();
const DOMISSING: Word = 30_i32.to_le_bytes();
const SETTAG: Word = 31_i32.to_le_bytes();
const DODOTS: Word = 32_i32.to_le_bytes();
const PUSHARG: Word = 33_i32.to_le_bytes();
const PUSHCONSTARG: Word = 34_i32.to_le_bytes();
const PUSHNULLARG: Word = 35_i32.to_le_bytes();
const PUSHTRUEARG: Word = 36_i32.to_le_bytes();
const PUSHFALSEARG: Word = 37_i32.to_le_bytes();
const CALL: Word = 38_i32.to_le_bytes();
const CALLBUILTIN: Word = 39_i32.to_le_bytes();
const CALLSPECIAL: Word = 40_i32.to_le_bytes();
const MAKECLOSURE: Word = 41_i32.to_le_bytes();
const DOTSERR: Word = 60_i32.to_le_bytes();
const STARTASSIGN: Word = 61_i32.to_le_bytes();
const ENDASSIGN: Word = 62_i32.to_le_bytes();
const STARTSUBSET: Word = 63_i32.to_le_bytes();
const DFLTSUBSET: Word = 64_i32.to_le_bytes();
const STARTSUBASSIGN: Word = 65_i32.to_le_bytes();
const DFLTSUBASSIGN: Word = 66_i32.to_le_bytes();
const STARTC: Word = 67_i32.to_le_bytes();
const DFLTC: Word = 68_i32.to_le_bytes();
const STARTSUBSET2: Word = 69_i32.to_le_bytes();
const DFLTSUBSET2: Word = 70_i32.to_le_bytes();
const STARTSUBASSIGN2: Word = 71_i32.to_le_bytes();
const DFLTSUBASSIGN2: Word = 72_i32.to_le_bytes();
const DOLLAR: Word = 73_i32.to_le_bytes();
const DOLLARGETS: Word = 74_i32.to_le_bytes();
const VECSUBSET: Word = 84_i32.to_le_bytes();
const MATSUBSET: Word = 85_i32.to_le_bytes();
const VECSUBASSIGN: Word = 86_i32.to_le_bytes();
const MATSUBASSIGN: Word = 87_i32.to_le_bytes();
const AND1ST: Word = 88_i32.to_le_bytes();
const AND2ND: Word = 89_i32.to_le_bytes();
const OR1ST: Word = 90_i32.to_le_bytes();
const OR2ND: Word = 91_i32.to_le_bytes();
const GETVAR_MISSOK: Word = 92_i32.to_le_bytes();
const DDVAL_MISSOK: Word = 93_i32.to_le_bytes();
const VISIBLE: Word = 94_i32.to_le_bytes();
const SETVAR2: Word = 95_i32.to_le_bytes();
const STARTASSIGN2: Word = 96_i32.to_le_bytes();
const ENDASSIGN2: Word = 97_i32.to_le_bytes();
const SETTER_CALL: Word = 98_i32.to_le_bytes();
const GETTER_CALL: Word = 99_i32.to_le_bytes();
const SWAP: Word = 100_i32.to_le_bytes();
const DUP2ND: Word = 101_i32.to_le_bytes();
const SWITCH: Word = 102_i32.to_le_bytes();
const RETURNJMP: Word = 103_i32.to_le_bytes();
const STARTSUBSET_N: Word = 104_i32.to_le_bytes();
const STARTSUBASSIGN_N: Word = 105_i32.to_le_bytes();
const VECSUBSET2: Word = 106_i32.to_le_bytes();
const MATSUBSET2: Word = 107_i32.to_le_bytes();
const VECSUBASSIGN2: Word = 108_i32.to_le_bytes();
const MATSUBASSIGN2: Word = 109_i32.to_le_bytes();
const STARTSUBSET2_N: Word = 110_i32.to_le_bytes();
const STARTSUBASSIGN2_N: Word = 111_i32.to_le_bytes();
const SUBSET_N: Word = 112_i32.to_le_bytes();
const SUBSET2_N: Word = 113_i32.to_le_bytes();
const SUBASSIGN_N: Word = 114_i32.to_le_bytes();
const SUBASSIGN2_N: Word = 115_i32.to_le_bytes();
const MATH1: Word = 118_i32.to_le_bytes();
const DOTCALL: Word = 119_i32.to_le_bytes();
const BASEGUARD: Word = 123_i32.to_le_bytes();
const INCLNK: Word = 124_i32.to_le_bytes();
const DECLNK: Word = 125_i32.to_le_bytes();
const DECLNK_N: Word = 126_i32.to_le_bytes();
const INCLNKSTK: Word = 127_i32.to_le_bytes();
const DECLNKSTK: Word = 128_i32.to_le_bytes();

/// GNU R v12 `math1funs` table (`src/main/eval.c` `MATH1_OP`, indices `0..=23`).
const MATH1_TABLE: [ids::PrimitiveId; 24] = [
    ids::FLOOR,    // 0
    ids::CEILING,  // 1
    ids::SIGN,     // 2
    ids::EXPM1,    // 3
    ids::LOG1P,    // 4
    ids::COS,      // 5
    ids::SIN,      // 6
    ids::TAN,      // 7
    ids::ACOS,     // 8
    ids::ASIN,     // 9
    ids::ATAN,     // 10
    ids::COSH,     // 11
    ids::SINH,     // 12
    ids::TANH_F,   // 13
    ids::ACOSH,    // 14
    ids::ASINH,    // 15
    ids::ATANH,    // 16
    ids::LGAMMAFN, // 17
    ids::GAMMAFN,  // 18
    ids::DIGAMMA,  // 19
    ids::TRIGAMMA, // 20
    ids::COSPI,    // 21
    ids::SINPI,    // 22
    ids::TANPI,    // 23
];

#[derive(Debug, Clone, Copy)]
struct ClosureSpec {
    formals: ValueId,
    code: ValueId,
    body: ValueId,
    srcref: ValueId,
}

#[derive(Debug)]
struct SwitchSpec {
    source: ValueId,
    names: ValueId,
    char_offsets: Option<Box<[usize]>>,
    num_offsets: Box<[usize]>,
}

#[derive(Debug, Clone, Copy)]
enum FunLookup {
    Lexical(SymId),
    Global(SymId),
    Builtin(SymId),
    Internal(ValueId),
}

#[derive(Debug, Clone, Copy)]
enum PromSpec {
    Variable(ValueId),
    Literal { source: ValueId, value: ValueId },
    Bytecode(ValueId),
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Nop,
    Get(SymId),
    GetMissOk(SymId),
    Load(ValueId),
    Logical(bool),
    PrintValue,
    DotsErr,
    Unary(ids::PrimitiveId, ValueId, ValueId),
    Predicate(ids::PrimitiveId),
    Binary(ids::PrimitiveId, ValueId, [ValueId; 2]),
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
    Switch(usize),
    And1st(ValueId, usize),
    And2nd(ValueId),
    Or1st(ValueId, usize),
    Or2nd(ValueId),
    BaseGuard(ValueId, SymId, usize),
    StartLoopCntxt(bool, usize),
    EndLoopCntxt(bool),
    DoLoopNext,
    DoLoopBreak,
    StartFor(ValueId, ValueId, usize),
    AdvanceFor(usize),
    EndFor,
    SetLoopVal,
    // Call-frame instructions
    PushFun(FunLookup),
    CheckFun,
    MakeProm(PromSpec),
    DoMissing,
    SetTag(ValueId),
    DoDots,
    PushArg,
    PushConstArg(ValueId),
    PushNullArg,
    PushBoolArg(bool),
    Call(ValueId, ValueId), // (source, source_cdr)
    CallBuiltin(ValueId),
    CallSpecial(ValueId),
    SetterCall(ValueId),
    GetterCall(ValueId),
    DotCall(ValueId, usize),
    // Subsetting, subassignment, dollar, and complex assignment
    StartAssign(SymId, bool), // (sym, is_super)
    EndAssign(ValueId, bool), // (sym_value, is_super)
    StartSubset(ids::PrimitiveId, ValueId, usize),
    DfltSubset,
    StartSubassign(ids::PrimitiveId, ValueId, usize),
    DfltSubassign,
    StartSubsetN(ids::PrimitiveId, ValueId, usize),
    SubsetN(ids::PrimitiveId, ValueId, usize),
    StartSubassignN(ids::PrimitiveId, ValueId, usize),
    SubassignN(ids::PrimitiveId, ValueId, usize),
    Dollar(ValueId, ValueId),
    DollarGets(ValueId, ValueId),
    // Loop fragment exits and returns
    Next,
    Break,
    LoopReturn,
    Return,
    ReturnJmp,
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Block {
    steps: Box<[Option<(Step, usize)>]>,
    closures: Box<[ClosureSpec]>,
    switches: Box<[SwitchSpec]>,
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

fn decode_prom_spec(heap: &Heap, chunk: &BytecodeChunk, index: Word) -> Result<PromSpec, Decode> {
    let code_id = constant(chunk, index)?;
    let Some(RObject::Bytecode(nested)) = heap.object(code_id) else {
        return Err(Decode::Invalid);
    };
    match super::load(heap, nested) {
        Ok(super::Argument::Variable(sym)) => Ok(PromSpec::Variable(sym)),
        Ok(super::Argument::Literal { source, value }) => Ok(PromSpec::Literal { source, value }),
        Err(Decode::Unsupported) => {
            if !matches!(instructions(nested)?, [VERSION, _, ..]) {
                return Err(Decode::Invalid);
            }
            Ok(PromSpec::Bytecode(code_id))
        }
        Err(Decode::Invalid) => Err(Decode::Invalid),
    }
}

fn decode_switch_spec(
    heap: &Heap,
    chunk: &BytecodeChunk,
    call_w: Word,
    names_w: Word,
    chars_w: Word,
    nums_w: Word,
    layout: Layout,
) -> Result<SwitchSpec, Decode> {
    let source = constant(chunk, call_w)?;
    if !matches!(heap.object(source), Some(RObject::Language { .. })) {
        return Err(Decode::Invalid);
    }
    let names = constant(chunk, names_w)?;
    let chars_val = constant(chunk, chars_w)?;
    let nums_val = constant(chunk, nums_w)?;

    let decode_table = |val: ValueId| -> Result<Box<[usize]>, Decode> {
        let Some(RObject::Integer(targets)) = heap.object(val) else {
            return Err(Decode::Invalid);
        };
        if targets.is_empty() || targets.len() > MAX_VM_WORDS {
            return Err(Decode::Unsupported);
        }
        let mut out = Vec::with_capacity(targets.len());
        for &t in targets {
            let dest = layout.local(t.to_le_bytes())?;
            out.push(dest);
        }
        Ok(out.into_boxed_slice())
    };

    let char_offsets = if names == ValueId::NIL {
        if chars_val != ValueId::NIL {
            return Err(Decode::Invalid);
        }
        None
    } else {
        let Some(RObject::String(name_vec)) = heap.object(names) else {
            return Err(Decode::Invalid);
        };
        let table = decode_table(chars_val)?;
        if table.len() != name_vec.len() {
            return Err(Decode::Invalid);
        }
        Some(table)
    };

    let num_offsets = decode_table(nums_val)?;
    Ok(SwitchSpec {
        source,
        names,
        char_offsets,
        num_offsets,
    })
}

pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<Option<Instruction>, Decode> {
    // Leave single constants and variables to the leaf decoder so
    // Op::PoolConstant / Op::Variable stay zero-overhead.
    if words.len() > MAX_VM_WORDS
        || words.len() < 3
        || words[0] != VERSION
        || matches!(words, [VERSION, LDCONST | GETVAR, _, RETURN])
    {
        return Ok(None);
    }
    let source = *chunk.constants.first().ok_or(Decode::Invalid)?;
    let mut incoming = vec![0u64; words.len()];
    incoming[1] = 1; // one entry, empty stack
    let block = validate(heap, chunk, words, 1, incoming, Layout::Program)?;
    Ok(Some(Instruction {
        source,
        op: Op::Block(block),
    }))
}

pub(super) fn assign(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
) -> Result<(), RSignal> {
    assign_inner(heap, names, env, name, value, false)
}

fn assign_inner(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    name: ValueId,
    value: ValueId,
    inherits: bool,
) -> Result<(), RSignal> {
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
        117 => ids::LOG,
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
        116 => ids::LOG,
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
// Full programs (`Layout::Program`) verify arbitrary structured CFGs
// including nested loops, switches, and call frames to a fixed point.
#[derive(Clone, Copy)]
pub(super) enum Layout {
    Program,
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
            Self::Program => Ok(absolute),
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
        matches!(self, Self::Program)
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

fn decode_unary_arg(heap: &Heap, source: ValueId) -> Result<ValueId, Decode> {
    let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
        return Err(Decode::Invalid);
    };
    let Some((arg, _)) = crate::prim::pairlist_car_cdr(heap, *cdr) else {
        return Err(Decode::Unsupported);
    };
    Ok(arg)
}

fn decode_binary_args(heap: &Heap, source: ValueId) -> Result<[ValueId; 2], Decode> {
    let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
        return Err(Decode::Invalid);
    };
    let (left, tail) = crate::prim::pairlist_car_cdr(heap, *cdr).ok_or(Decode::Unsupported)?;
    let Some((right, _)) = crate::prim::pairlist_car_cdr(heap, tail) else {
        return Err(Decode::Unsupported);
    };
    Ok([left, right])
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameDepths {
    for_depth: u8,
    call_depth: u8,
    cntxt_depth: u8,
    /// Bit `k` (`0..MAX_CALL_DEPTH`) is set when call frame `k` has an untagged
    /// argument on top that `SETTAG` may legally label.
    taggable_mask: u16,
}

impl FrameDepths {
    fn push_call(self) -> Self {
        Self {
            call_depth: self.call_depth + 1,
            taggable_mask: self.taggable_mask & !(1u16 << self.call_depth),
            ..self
        }
    }

    fn pop_call(self) -> Self {
        let new_depth = self.call_depth - 1;
        Self {
            call_depth: new_depth,
            taggable_mask: self.taggable_mask & !(1u16 << new_depth),
            ..self
        }
    }

    fn top_taggable(self) -> bool {
        self.call_depth > 0 && (self.taggable_mask & (1u16 << (self.call_depth - 1))) != 0
    }

    fn set_top_taggable(self, value: bool) -> Self {
        let bit = 1u16 << (self.call_depth - 1);
        let mask = if value {
            self.taggable_mask | bit
        } else {
            self.taggable_mask & !bit
        };
        Self {
            taggable_mask: mask,
            ..self
        }
    }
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
    let mut closures = Vec::new();
    let mut switches = Vec::new();

    // Phase 1: Decode instruction stream linearly and check instruction boundaries.
    let mut pc = start_pc;
    while pc < words.len() {
        let (op, width) = match &words[pc..] {
            [GETVAR | DDVAL, i, ..] => (Step::Get(symbol(heap, constant(chunk, *i)?)?), 2),
            [GETVAR_MISSOK | DDVAL_MISSOK, i, ..] => {
                (Step::GetMissOk(symbol(heap, constant(chunk, *i)?)?), 2)
            }
            [LDCONST, i, ..] => (Step::Load(constant(chunk, *i)?), 2),
            [LDNULL, ..] => (Step::Load(ValueId::NIL), 1),
            [LDTRUE, ..] => (Step::Logical(true), 1),
            [LDFALSE, ..] => (Step::Logical(false), 1),
            [PRINTVALUE, ..] => (Step::PrintValue, 1),
            [DOTSERR, ..] => (Step::DotsErr, 1),
            [INCLNK | DECLNK | INCLNKSTK | DECLNKSTK, ..] => (Step::Nop, 1),
            [DECLNK_N, _, ..] => (Step::Nop, 2),
            [GETFUN | GETSYMFUN, i, ..] => (
                Step::PushFun(FunLookup::Lexical(symbol(heap, constant(chunk, *i)?)?)),
                2,
            ),
            [GETGLOBFUN, i, ..] => (
                Step::PushFun(FunLookup::Global(symbol(heap, constant(chunk, *i)?)?)),
                2,
            ),
            [GETBUILTIN, i, ..] => (
                Step::PushFun(FunLookup::Builtin(symbol(heap, constant(chunk, *i)?)?)),
                2,
            ),
            [GETINTLBUILTIN, i, ..] => {
                let sym_val = constant(chunk, *i)?;
                symbol(heap, sym_val)?;
                (Step::PushFun(FunLookup::Internal(sym_val)), 2)
            }
            [CHECKFUN, ..] => (Step::CheckFun, 1),
            [MAKEPROM, i, ..] => (Step::MakeProm(decode_prom_spec(heap, chunk, *i)?), 2),
            [DOMISSING, ..] => (Step::DoMissing, 1),
            [SETTAG, i, ..] => {
                let tag = constant(chunk, *i)?;
                if tag != ValueId::NIL && !matches!(heap.object(tag), Some(RObject::Symbol { .. }))
                {
                    return Err(Decode::Invalid);
                }
                (Step::SetTag(tag), 2)
            }
            [DODOTS, ..] => (Step::DoDots, 1),
            [PUSHARG, ..] => (Step::PushArg, 1),
            [PUSHCONSTARG, i, ..] => (Step::PushConstArg(constant(chunk, *i)?), 2),
            [PUSHNULLARG, ..] => (Step::PushNullArg, 1),
            [PUSHTRUEARG, ..] => (Step::PushBoolArg(true), 1),
            [PUSHFALSEARG, ..] => (Step::PushBoolArg(false), 1),
            [CALL, i, ..] => {
                let source = constant(chunk, *i)?;
                let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
                    return Err(Decode::Invalid);
                };
                (Step::Call(source, *cdr), 2)
            }
            [CALLBUILTIN, i, ..] => {
                let source = constant(chunk, *i)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::CallBuiltin(source), 2)
            }
            [CALLSPECIAL, i, ..] => {
                let source = constant(chunk, *i)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::CallSpecial(source), 2)
            }
            [SETTER_CALL, call_w, _, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::SetterCall(source), 3)
            }
            [GETTER_CALL, call_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::GetterCall(source), 2)
            }
            [DOTCALL, call_w, n_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                let n = usize::try_from(i32::from_le_bytes(*n_w)).map_err(|_| Decode::Invalid)?;
                if n > 32 {
                    return Err(Decode::Unsupported);
                }
                (Step::DotCall(source, n), 3)
            }
            [MAKECLOSURE, i, ..] => {
                let spec = decode_closure_spec(heap, chunk, *i)?;
                let index = closures.len();
                closures.push(spec);
                (Step::MakeClosure(index), 2)
            }
            [MATH1, call_w, fn_w, ..] => {
                let source = constant(chunk, *call_w)?;
                let fn_idx =
                    usize::try_from(i32::from_le_bytes(*fn_w)).map_err(|_| Decode::Invalid)?;
                let primitive = *MATH1_TABLE.get(fn_idx).ok_or(Decode::Invalid)?;
                let arg = decode_unary_arg(heap, source)?;
                (Step::Unary(primitive, source, arg), 3)
            }
            [opcode, index, ..] if binary(*opcode).is_some() => {
                let primitive = binary(*opcode).ok_or(Decode::Unsupported)?;
                let source = constant(chunk, *index)?;
                let args = decode_binary_args(heap, source)?;
                (Step::Binary(primitive, source, args), 2)
            }
            [opcode, index, ..] if unary(*opcode).is_some() => {
                let primitive = unary(*opcode).ok_or(Decode::Unsupported)?;
                let source = constant(chunk, *index)?;
                let arg = decode_unary_arg(heap, source)?;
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
            [STARTASSIGN, i, ..] => (
                Step::StartAssign(symbol(heap, constant(chunk, *i)?)?, false),
                2,
            ),
            [STARTASSIGN2, i, ..] => (
                Step::StartAssign(symbol(heap, constant(chunk, *i)?)?, true),
                2,
            ),
            [ENDASSIGN, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::EndAssign(name, false), 2)
            }
            [ENDASSIGN2, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::EndAssign(name, true), 2)
            }
            [STARTSUBSET, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubset(ids::SUBSET, source, layout.local(*end_w)?),
                    3,
                )
            }
            [STARTSUBSET2, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubset(ids::EXTRACT, source, layout.local(*end_w)?),
                    3,
                )
            }
            [STARTC, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubset(ids::CONCAT, source, layout.local(*end_w)?),
                    3,
                )
            }
            [DFLTSUBSET | DFLTSUBSET2 | DFLTC, ..] => (Step::DfltSubset, 1),
            [STARTSUBASSIGN, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubassign(ids::SUBSET_ASSIGN, source, layout.local(*end_w)?),
                    3,
                )
            }
            [STARTSUBASSIGN2, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubassign(ids::SUBSET2_ASSIGN, source, layout.local(*end_w)?),
                    3,
                )
            }
            [DFLTSUBASSIGN | DFLTSUBASSIGN2, ..] => (Step::DfltSubassign, 1),
            [STARTSUBSET_N, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubsetN(ids::SUBSET, source, layout.local(*end_w)?),
                    3,
                )
            }
            [STARTSUBSET2_N, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubsetN(ids::EXTRACT, source, layout.local(*end_w)?),
                    3,
                )
            }
            [VECSUBSET, call_w, ..] => {
                (Step::SubsetN(ids::SUBSET, constant(chunk, *call_w)?, 1), 2)
            }
            [MATSUBSET, call_w, ..] => {
                (Step::SubsetN(ids::SUBSET, constant(chunk, *call_w)?, 2), 2)
            }
            [VECSUBSET2, call_w, ..] => {
                (Step::SubsetN(ids::EXTRACT, constant(chunk, *call_w)?, 1), 2)
            }
            [MATSUBSET2, call_w, ..] => {
                (Step::SubsetN(ids::EXTRACT, constant(chunk, *call_w)?, 2), 2)
            }
            [SUBSET_N, call_w, n_w, ..] => {
                let n = usize::try_from(i32::from_le_bytes(*n_w)).map_err(|_| Decode::Invalid)?;
                if !(1..=32).contains(&n) {
                    return Err(Decode::Invalid);
                }
                (Step::SubsetN(ids::SUBSET, constant(chunk, *call_w)?, n), 3)
            }
            [SUBSET2_N, call_w, n_w, ..] => {
                let n = usize::try_from(i32::from_le_bytes(*n_w)).map_err(|_| Decode::Invalid)?;
                if !(1..=32).contains(&n) {
                    return Err(Decode::Invalid);
                }
                (Step::SubsetN(ids::EXTRACT, constant(chunk, *call_w)?, n), 3)
            }
            [STARTSUBASSIGN_N, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubassignN(ids::SUBSET_ASSIGN, source, layout.local(*end_w)?),
                    3,
                )
            }
            [STARTSUBASSIGN2_N, call_w, end_w, ..] => {
                let source = constant(chunk, *call_w)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::StartSubassignN(ids::SUBSET2_ASSIGN, source, layout.local(*end_w)?),
                    3,
                )
            }
            [VECSUBASSIGN, call_w, ..] => (
                Step::SubassignN(ids::SUBSET_ASSIGN, constant(chunk, *call_w)?, 1),
                2,
            ),
            [MATSUBASSIGN, call_w, ..] => (
                Step::SubassignN(ids::SUBSET_ASSIGN, constant(chunk, *call_w)?, 2),
                2,
            ),
            [VECSUBASSIGN2, call_w, ..] => (
                Step::SubassignN(ids::SUBSET2_ASSIGN, constant(chunk, *call_w)?, 1),
                2,
            ),
            [MATSUBASSIGN2, call_w, ..] => (
                Step::SubassignN(ids::SUBSET2_ASSIGN, constant(chunk, *call_w)?, 2),
                2,
            ),
            [SUBASSIGN_N, call_w, n_w, ..] => {
                let n = usize::try_from(i32::from_le_bytes(*n_w)).map_err(|_| Decode::Invalid)?;
                if !(1..=32).contains(&n) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::SubassignN(ids::SUBSET_ASSIGN, constant(chunk, *call_w)?, n),
                    3,
                )
            }
            [SUBASSIGN2_N, call_w, n_w, ..] => {
                let n = usize::try_from(i32::from_le_bytes(*n_w)).map_err(|_| Decode::Invalid)?;
                if !(1..=32).contains(&n) {
                    return Err(Decode::Invalid);
                }
                (
                    Step::SubassignN(ids::SUBSET2_ASSIGN, constant(chunk, *call_w)?, n),
                    3,
                )
            }
            [DOLLAR, call_w, sym_w, ..] => {
                let source = constant(chunk, *call_w)?;
                let sym = constant(chunk, *sym_w)?;
                symbol(heap, sym)?;
                (Step::Dollar(source, sym), 3)
            }
            [DOLLARGETS, call_w, sym_w, ..] => {
                let source = constant(chunk, *call_w)?;
                let sym = constant(chunk, *sym_w)?;
                symbol(heap, sym)?;
                (Step::DollarGets(source, sym), 3)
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
            [SWITCH, call_w, names_w, chars_w, nums_w, ..] => {
                let spec =
                    decode_switch_spec(heap, chunk, *call_w, *names_w, *chars_w, *nums_w, layout)?;
                let index = switches.len();
                switches.push(spec);
                (Step::Switch(index), 5)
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
            [STARTLOOPCNTXT, is_for_w, end_w, ..] if layout.allows_back_edges() => {
                let is_for = i32::from_le_bytes(*is_for_w) != 0;
                let end_pc = layout.local(*end_w)?;
                (Step::StartLoopCntxt(is_for, end_pc), 3)
            }
            [ENDLOOPCNTXT, is_for_w, ..] if layout.allows_back_edges() => {
                let is_for = i32::from_le_bytes(*is_for_w) != 0;
                (Step::EndLoopCntxt(is_for), 2)
            }
            [DOLOOPNEXT, ..] if layout.allows_back_edges() => (Step::DoLoopNext, 1),
            [DOLOOPBREAK, ..] if layout.allows_back_edges() => (Step::DoLoopBreak, 1),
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
            [SETLOOPVAL, ..] if layout.allows_back_edges() => (Step::SetLoopVal, 1),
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

    // Verify every jump / switch target lands on a decoded instruction boundary
    // and respect fragment/body acyclicity even for dead jumps.
    let check_target = |dest: usize, next: usize, forward_only: bool| -> Result<(), Decode> {
        if (!layout.allows_back_edges() || forward_only) && dest < next {
            return Err(if forward_only {
                Decode::Invalid
            } else {
                Decode::Unsupported
            });
        }
        if dest < start_pc || dest >= words.len() || steps[dest].is_none() {
            return Err(Decode::Invalid);
        }
        Ok(())
    };

    for (pc, entry) in steps.iter().enumerate() {
        let Some(&(op, next)) = entry.as_ref() else {
            continue;
        };
        match op {
            Step::Jump(dest)
            | Step::Branch(_, dest)
            | Step::StartFor(_, _, dest)
            | Step::AdvanceFor(dest)
            | Step::StartLoopCntxt(_, dest) => check_target(dest, next, false)?,
            Step::And1st(_, dest)
            | Step::Or1st(_, dest)
            | Step::BaseGuard(_, _, dest)
            | Step::StartSubset(_, _, dest)
            | Step::StartSubassign(_, _, dest)
            | Step::StartSubsetN(_, _, dest)
            | Step::StartSubassignN(_, _, dest) => check_target(dest, next, true)?,
            Step::Switch(idx) => {
                let spec = &switches[idx];
                if let Some(chars) = &spec.char_offsets {
                    for &dest in chars {
                        check_target(dest, next, false)?;
                    }
                }
                for &dest in &spec.num_offsets {
                    check_target(dest, next, false)?;
                }
            }
            _ => {}
        }
        if incoming[pc] != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }

    // Phase 2: Fixed-point stack-depth, for-depth, call-depth, and loop-context verification.
    let mut frame_depths: Vec<Option<FrameDepths>> = vec![None; words.len()];
    let mut worklist = Vec::new();
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 {
            frame_depths[pc] = Some(FrameDepths {
                for_depth: 0,
                call_depth: 0,
                cntxt_depth: 0,
                taggable_mask: 0,
            });
            worklist.push(pc);
        }
    }

    let push_bits = |depths: u64, n: u32| -> Result<u64, Decode> {
        if n == 0 {
            return Ok(depths);
        }
        if n >= 64 || (depths >> (64 - n)) != 0 {
            return Err(Decode::Unsupported);
        }
        Ok(depths << n)
    };
    let require_min = |depths: u64, min: u32| -> Result<(), Decode> {
        if min == 0 {
            return Ok(());
        }
        let mask = if min >= 64 {
            u64::MAX
        } else {
            (1u64 << min) - 1
        };
        if depths & mask != 0 {
            return Err(Decode::Invalid);
        }
        Ok(())
    };

    let propagate = |dest: usize,
                     new_depths: u64,
                     new_frames: FrameDepths,
                     steps: &[Option<(Step, usize)>],
                     incoming: &mut [u64],
                     frame_depths: &mut [Option<FrameDepths>],
                     worklist: &mut Vec<usize>|
     -> Result<(), Decode> {
        if dest >= steps.len() || steps[dest].is_none() {
            return Err(Decode::Invalid);
        }
        if let Some(existing) = frame_depths[dest] {
            if existing != new_frames {
                return Err(Decode::Invalid);
            }
        } else {
            frame_depths[dest] = Some(new_frames);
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
        let fd = frame_depths[pc].ok_or(Decode::Invalid)?;

        match op {
            Step::Nop | Step::Invisible | Step::Visible => {
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Get(_)
            | Step::GetMissOk(_)
            | Step::Load(_)
            | Step::Logical(_)
            | Step::MakeClosure(_)
            | Step::CallSpecial(_) => {
                let after = push_bits(depths, 1)?;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DotsErr | Step::DoLoopNext | Step::DoLoopBreak => {}
            Step::PrintValue => {
                require_min(depths, 1)?;
                propagate(
                    next,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Dup => {
                require_min(depths, 1)?;
                let after = push_bits(depths, 1)?;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Dup2nd => {
                require_min(depths, 2)?;
                let after = push_bits(depths, 1)?;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Swap => {
                require_min(depths, 2)?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Set(_)
            | Step::SetSuper(_)
            | Step::Unary(..)
            | Step::Predicate(_)
            | Step::Dollar(..) => {
                require_min(depths, 1)?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DollarGets(..) => {
                require_min(depths, 2)?;
                propagate(
                    next,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Pop | Step::SetLoopVal => {
                require_min(depths, 1)?;
                propagate(
                    next,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Binary(..) | Step::And2nd(_) | Step::Or2nd(_) => {
                require_min(depths, 2)?;
                propagate(
                    next,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::PushFun(_) => {
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                propagate(
                    next,
                    depths,
                    fd.push_call(),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::CheckFun => {
                require_min(depths, 1)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                propagate(
                    next,
                    depths >> 1,
                    fd.push_call(),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::MakeProm(_)
            | Step::DoMissing
            | Step::PushConstArg(_)
            | Step::PushNullArg
            | Step::PushBoolArg(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths,
                    fd.set_top_taggable(true),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DoDots => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths,
                    fd.set_top_taggable(false),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::SetTag(_) => {
                if !fd.top_taggable() {
                    return Err(Decode::Invalid);
                }
                propagate(
                    next,
                    depths,
                    fd.set_top_taggable(false),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::PushArg => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 1)?;
                propagate(
                    next,
                    depths >> 1,
                    fd.set_top_taggable(true),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Call(..) | Step::CallBuiltin(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths, 1)?;
                propagate(
                    next,
                    after,
                    fd.pop_call(),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::SetterCall(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                propagate(
                    next,
                    depths >> 1,
                    fd.pop_call(),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::GetterCall(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                let after = push_bits(depths, 1)?;
                propagate(
                    next,
                    after,
                    fd.pop_call(),
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DotCall(_, nargs) => {
                // GNU R's DOTCALL operand counts arguments *after* `.NAME`, so
                // it consumes `nargs + 1` stack slots and pushes 1 result.
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 1)?;
                let after = depths >> n;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartAssign(..) => {
                require_min(depths, 1)?;
                let after = push_bits(depths, 2)?;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::EndAssign(..) => {
                require_min(depths, 2)?;
                propagate(
                    next,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartSubset(_, _, end_pc) => {
                require_min(depths, 1)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                propagate(
                    end_pc,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                let next_fd = fd.push_call();
                propagate(
                    next,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DfltSubset => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 1)?;
                let next_fd = fd.pop_call();
                propagate(
                    next,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartSubassign(_, _, end_pc) => {
                require_min(depths, 2)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                propagate(
                    end_pc,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                let next_fd = fd.push_call();
                propagate(
                    next,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::DfltSubassign => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                let next_fd = fd.pop_call();
                propagate(
                    next,
                    depths >> 1,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartSubsetN(_, _, end_pc) => {
                require_min(depths, 1)?;
                propagate(
                    end_pc,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::SubsetN(_, _, nargs) => {
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 1)?;
                propagate(
                    next,
                    depths >> n,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartSubassignN(_, _, end_pc) => {
                require_min(depths, 2)?;
                propagate(
                    end_pc,
                    depths >> 1,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::SubassignN(_, _, nargs) => {
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 2)?;
                propagate(
                    next,
                    depths >> (n + 1),
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Jump(dest) => {
                propagate(
                    dest,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Branch(_, dest) => {
                require_min(depths, 1)?;
                let after = depths >> 1;
                propagate(
                    dest,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    after,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Switch(idx) => {
                require_min(depths, 1)?;
                let after = depths >> 1;
                let spec = &switches[idx];
                if let Some(chars) = &spec.char_offsets {
                    for &dest in chars {
                        propagate(
                            dest,
                            after,
                            fd,
                            &steps,
                            &mut incoming,
                            &mut frame_depths,
                            &mut worklist,
                        )?;
                    }
                }
                for &dest in &spec.num_offsets {
                    propagate(
                        dest,
                        after,
                        fd,
                        &steps,
                        &mut incoming,
                        &mut frame_depths,
                        &mut worklist,
                    )?;
                }
            }
            Step::And1st(_, dest) | Step::Or1st(_, dest) => {
                require_min(depths, 1)?;
                propagate(
                    dest,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::BaseGuard(_, _, dest) => {
                let skip_depths = push_bits(depths, 1)?;
                propagate(
                    dest,
                    skip_depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartLoopCntxt(_, end_pc) => {
                if fd.cntxt_depth >= MAX_LOOP_CNTXT_DEPTH {
                    return Err(Decode::Unsupported);
                }
                let next_fd = FrameDepths {
                    cntxt_depth: fd.cntxt_depth + 1,
                    ..fd
                };
                propagate(
                    end_pc,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::EndLoopCntxt(_) => {
                if fd.cntxt_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let next_fd = FrameDepths {
                    cntxt_depth: fd.cntxt_depth - 1,
                    ..fd
                };
                propagate(
                    next,
                    depths,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::StartFor(_, _, step_pc) => {
                require_min(depths, 1)?;
                if fd.for_depth >= MAX_FOR_DEPTH {
                    return Err(Decode::Unsupported);
                }
                let next_fd = FrameDepths {
                    for_depth: fd.for_depth + 1,
                    ..fd
                };
                propagate(
                    step_pc,
                    depths >> 1,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::AdvanceFor(body_pc) => {
                if fd.for_depth == 0 {
                    return Err(Decode::Invalid);
                }
                propagate(
                    body_pc,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
                propagate(
                    next,
                    depths,
                    fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::EndFor => {
                if fd.for_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths, 1)?;
                let next_fd = FrameDepths {
                    for_depth: fd.for_depth - 1,
                    ..fd
                };
                propagate(
                    next,
                    after,
                    next_fd,
                    &steps,
                    &mut incoming,
                    &mut frame_depths,
                    &mut worklist,
                )?;
            }
            Step::Next | Step::Break => {}
            Step::Return | Step::ReturnJmp | Step::LoopReturn => {
                require_min(depths, 1)?;
            }
        }
    }

    Ok(Block {
        steps: steps.into_boxed_slice(),
        closures: closures.into_boxed_slice(),
        switches: switches.into_boxed_slice(),
    })
}

fn value_is_object(heap: &Heap, names: &SymbolInterner, value: ValueId) -> bool {
    heap.get(value).is_some_and(|slot| slot.flags.s4)
        || matches!(heap.object(value), Some(RObject::S4Object))
        || crate::attrib::get_attrib(heap, names, value, "class").is_some_and(|c| c != ValueId::NIL)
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

fn eval_symbol_missok(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    sym: SymId,
    env: ValueId,
) -> EvalResult {
    if let Some((_, binding)) = crate::env::lookup(heap, env, sym)
        && !binding.active
    {
        let is_missing_arg = binding.value == ValueId::MISSING
            || matches!(heap.object(binding.value),
                Some(RObject::Symbol { name, .. }) if names.symbol_name(*name).is_empty());
        if is_missing_arg {
            heap.eval.visible = true;
            return Ok(ValueId::MISSING);
        }
        if let Some(RObject::Promise { expr, value, .. }) = heap.object(binding.value)
            && *value == ValueId::UNBOUND
            && *expr == ValueId::MISSING
        {
            heap.eval.visible = true;
            return Ok(ValueId::MISSING);
        }
    }
    eval_symbol(heap, names, sym, env)
}

fn lookup_builtin(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    sym: SymId,
    env: ValueId,
) -> EvalResult {
    for base in [heap.packages.base_env_id, heap.packages.base_namespace_id]
        .into_iter()
        .flatten()
    {
        if let Some(binding) = crate::env::lookup_in_frame(heap, base, sym) {
            let val = force_if_promise(heap, names, binding.value)?;
            if matches!(
                heap.object(val),
                Some(RObject::Primitive(_) | RObject::Closure { .. })
            ) {
                return Ok(val);
            }
        }
    }
    resolve_call_head(heap, names, env, sym, ValueId::NIL)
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
) -> Result<i32, RSignal> {
    let value = force_if_promise(heap, names, value)?;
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

fn call_unary_prim(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    id: ids::PrimitiveId,
    value: ValueId,
    source: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: value,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    let primitive = roots.protect(heap.alloc(RObject::Primitive(id)));
    call(heap, names, primitive, args, env, source)
}

fn resolve_switch_target(
    spec: &SwitchSpec,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    selector: ValueId,
) -> Result<usize, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let selector = roots.protect(force_if_promise(heap, names, selector)?);
    let Some(object) = heap
        .object(selector)
        .filter(|obj| crate::altrep::vector_len(obj) == Some(1))
    else {
        crate::eval::set_error_call(heap, names, spec.source);
        return Err(EvalError::TypeError("EXPR must be a length 1 vector").into());
    };

    if let RObject::String(vals) = object {
        let Some(char_offsets) = &spec.char_offsets else {
            crate::eval::set_error_call(heap, names, spec.source);
            return Err(EvalError::TypeError(
                "numeric EXPR required for 'switch' without named alternatives",
            )
            .into());
        };
        let key = vals[0];
        if let Some(RObject::String(arm_names)) = heap.object(spec.names) {
            // NA_character_ does not match any named alternative; it falls through
            // to the default arm (the last slot in `char_offsets`).
            if names.string_bytes(key) != b"\0NA" {
                let key_text = names.string_text(key);
                if !key_text.is_empty() {
                    for (i, &arm) in arm_names.iter().enumerate() {
                        if names.string_bytes(arm) != b"\0NA" && names.string_text(arm) == key_text
                        {
                            return Ok(char_offsets[i]);
                        }
                    }
                }
            }
        }
        return Ok(char_offsets[char_offsets.len() - 1]);
    }

    // Numeric / non-character EXPR: asInteger is not generic here.
    let n = if let Some(i) = crate::altrep::int_elt(object, 0) {
        if is_factor(heap, names, selector) {
            let msg = concat!(
                "EXPR is a \"factor\", treated as integer.\n",
                " Consider using 'switch(as.character( * ), ...)' instead."
            );
            let warning = crate::apply::make_condition(
                heap,
                names,
                msg,
                spec.source,
                &["simpleWarning", "warning", "condition"],
                None,
            )?;
            call_unary_prim(heap, names, env, ids::WARNING, warning, spec.source)?;
        }
        i
    } else if let RObject::Raw(raw) = object {
        i32::from(raw[0])
    } else if matches!(object, RObject::List(_) | RObject::Expression(_)) {
        0
    } else {
        let bare = heap.alloc(object.clone());
        let value = call_unary_prim(heap, names, env, ids::AS_INTEGER, bare, spec.source)?;
        heap.object(value)
            .and_then(|obj| crate::altrep::int_elt(obj, 0))
            .unwrap_or(0)
    };

    let index = if n > 0 {
        n as usize - 1
    } else {
        spec.num_offsets.len()
    };
    Ok(spec
        .num_offsets
        .get(index)
        .copied()
        .unwrap_or(spec.num_offsets[spec.num_offsets.len() - 1]))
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

#[derive(Clone, Copy)]
enum CallFrameKind {
    General(ValueId),
    Internal(ValueId),
    Subset(ids::PrimitiveId, ValueId),
    Subassign(ids::PrimitiveId, ValueId),
}

#[derive(Clone, Copy)]
enum CallArgKind {
    Value(ValueId),
    Data(ValueId),
    Const(ValueId),
    Prom(PromSpec),
    Missing,
    Dots,
}

#[derive(Clone, Copy)]
struct CallArg {
    kind: CallArgKind,
    tag: ValueId,
}

struct CallFrame {
    kind: CallFrameKind,
    args: Vec<CallArg>,
}

struct LoopCntxt {
    next_pc: usize,
    end_pc: usize,
    stack_depth: usize,
    for_depth: usize,
    call_depth: usize,
    assign_depth: usize,
}

#[derive(Default)]
struct PairlistBuilder {
    head: ValueId,
    last: ValueId,
    len: usize,
}

impl PairlistBuilder {
    fn append(
        &mut self,
        heap: &mut Heap,
        roots: &crate::roots::RootFrame,
        car: ValueId,
        tag: ValueId,
    ) -> Result<(), RSignal> {
        if self.len == crate::eval::MAX_LIST_LENGTH {
            return Err(EvalError::TypeError("too many arguments").into());
        }
        let cell = heap.alloc(RObject::Pairlist {
            car,
            cdr: ValueId::NIL,
            tag,
        });
        if self.len == 0 {
            self.head = roots.protect(cell);
        } else {
            let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(self.last) else {
                return Err(EvalError::TypeError("invalid byte code argument list").into());
            };
            *cdr = cell;
        }
        self.last = cell;
        self.len += 1;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct ArgBuild {
    eager: bool,
    allow_missing: bool,
    raw_const: bool,
}

fn build_call_args(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    args: &[CallArg],
    mode: ArgBuild,
    source: ValueId,
) -> EvalResult {
    let ArgBuild {
        eager,
        allow_missing,
        raw_const,
    } = mode;
    let roots = heap.eval.eval_roots.frame();
    let mut builder = PairlistBuilder::default();
    for arg in args {
        match arg.kind {
            CallArgKind::Value(val) => {
                if val == ValueId::MISSING {
                    if !allow_missing && eager {
                        crate::eval::set_error_call(heap, names, source);
                        return Err(EvalError::Condition(format!(
                            "argument {} is empty",
                            builder.len + 1
                        ))
                        .into());
                    }
                    builder.append(heap, &roots, ValueId::MISSING, arg.tag)?;
                } else {
                    let promise = heap.alloc(RObject::Promise {
                        expr: val,
                        env,
                        value: val,
                    });
                    builder.append(heap, &roots, promise, arg.tag)?;
                }
            }
            CallArgKind::Data(val) => {
                let promise = heap.alloc(RObject::Promise {
                    expr: val,
                    env,
                    value: val,
                });
                builder.append(heap, &roots, promise, arg.tag)?;
            }
            CallArgKind::Const(val) => {
                if raw_const {
                    builder.append(heap, &roots, val, arg.tag)?;
                } else {
                    let promise = heap.alloc(RObject::Promise {
                        expr: val,
                        env,
                        value: val,
                    });
                    builder.append(heap, &roots, promise, arg.tag)?;
                }
            }
            CallArgKind::Prom(spec) => {
                if raw_const {
                    let expr = match spec {
                        PromSpec::Variable(sym) => sym,
                        PromSpec::Literal { source: s, .. } => s,
                        PromSpec::Bytecode(code_id) => {
                            crate::eval::unwrap_bytecode_expr(heap, code_id)
                        }
                    };
                    builder.append(heap, &roots, expr, arg.tag)?;
                } else {
                    let (expr, value) = match spec {
                        PromSpec::Variable(sym) => (sym, ValueId::UNBOUND),
                        PromSpec::Literal { source: s, value } => {
                            (s, heap.load_constant(names, value)?)
                        }
                        PromSpec::Bytecode(code_id) => (code_id, ValueId::UNBOUND),
                    };
                    let promise = heap.alloc(RObject::Promise { expr, env, value });
                    builder.append(heap, &roots, promise, arg.tag)?;
                    if eager {
                        force_if_promise(heap, names, promise)?;
                    }
                }
            }
            CallArgKind::Missing => {
                if eager && !allow_missing {
                    crate::eval::set_error_call(heap, names, source);
                    return Err(EvalError::Condition(format!(
                        "argument {} is empty",
                        builder.len + 1
                    ))
                    .into());
                }
                builder.append(heap, &roots, ValueId::MISSING, arg.tag)?;
            }
            CallArgKind::Dots => {
                if raw_const {
                    let dots = names.intern_symbol("...");
                    let dots_sym = heap.install_symbol_object(dots, ValueId::UNBOUND, ValueId::NIL);
                    builder.append(heap, &roots, dots_sym, arg.tag)?;
                    continue;
                }
                let dots = names.intern_symbol("...");
                let invalid = |heap: &mut Heap, names: &SymbolInterner| {
                    crate::eval::set_error_call(heap, names, source);
                    EvalError::TypeError("'...' used in an incorrect context")
                };
                let Some((_, binding)) = crate::env::lookup(heap, env, dots) else {
                    return Err(invalid(heap, names).into());
                };
                let mut cursor = binding.value;
                if cursor == ValueId::MISSING || cursor == ValueId::NIL {
                    continue;
                }
                if !heap.is_dots(cursor) {
                    return Err(invalid(heap, names).into());
                }
                roots.protect(cursor);
                while cursor != ValueId::NIL {
                    eval_entry_guard(heap)?;
                    let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
                        return Err(invalid(heap, names).into());
                    };
                    if eager && !allow_missing {
                        if car == ValueId::MISSING {
                            return Err(crate::eval::unnamed_missing_argument(heap, names, env));
                        }
                        force_if_promise(heap, names, car)?;
                    }
                    builder.append(heap, &roots, car, tag)?;
                    cursor = cdr;
                }
            }
        }
    }
    Ok(builder.head)
}

fn dispatch_object_subset(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    prim: ids::PrimitiveId,
    source: ValueId,
    lhs: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(lhs);
    let cdr = match heap.object(source) {
        Some(RObject::Language { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    let (first_expr, first_tag, rest) = match heap.object(cdr) {
        Some(&RObject::Pairlist { car, cdr, tag }) => (car, tag, cdr),
        _ => (lhs, ValueId::NIL, ValueId::NIL),
    };
    let lhs_prom = heap.alloc(RObject::Promise {
        expr: first_expr,
        env,
        value: lhs,
    });
    let args = roots.protect(heap.alloc(RObject::Pairlist {
        car: lhs_prom,
        cdr: rest,
        tag: first_tag,
    }));
    let primitive = roots.protect(heap.alloc(RObject::Primitive(prim)));
    call(heap, names, primitive, args, env, source)
}

fn dispatch_object_subassign(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    prim: ids::PrimitiveId,
    source: ValueId,
    lhs: ValueId,
    rhs: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(lhs);
    roots.protect(rhs);
    let mut items: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = match heap.object(source) {
        Some(RObject::Language { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    while cursor != ValueId::NIL {
        let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) else {
            break;
        };
        items.push((car, tag));
        cursor = cdr;
    }
    let mut builder = PairlistBuilder::default();
    let value_sym = {
        let sym = names.intern_symbol("value");
        heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
    };
    if items.is_empty() {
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
        builder.append(heap, &roots, lhs_prom, ValueId::NIL)?;
        builder.append(heap, &roots, rhs_prom, value_sym)?;
    } else {
        let last_idx = items.len() - 1;
        for (i, &(car, tag)) in items.iter().enumerate() {
            if i == 0 {
                let lhs_prom = heap.alloc(RObject::Promise {
                    expr: car,
                    env,
                    value: lhs,
                });
                builder.append(heap, &roots, lhs_prom, tag)?;
            } else if i == last_idx {
                let rhs_prom = heap.alloc(RObject::Promise {
                    expr: car,
                    env,
                    value: rhs,
                });
                let rhs_tag = if tag == ValueId::NIL { value_sym } else { tag };
                builder.append(heap, &roots, rhs_prom, rhs_tag)?;
            } else {
                builder.append(heap, &roots, car, tag)?;
            }
        }
    }
    let primitive = roots.protect(heap.alloc(RObject::Primitive(prim)));
    call(heap, names, primitive, builder.head, env, source)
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

fn sync_call_roots(frame: &crate::roots::RootFrame, call_stack: &[CallFrame]) {
    let mut live = Vec::new();
    for entry in call_stack {
        if let CallFrameKind::General(fun) = entry.kind {
            live.push(fun);
        }
        for arg in &entry.args {
            if let CallArgKind::Value(v) | CallArgKind::Data(v) | CallArgKind::Const(v) = arg.kind {
                live.push(v);
            }
        }
    }
    frame.replace_all(&live);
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
        let call_roots = heap.eval.eval_roots.frame();
        let stack_roots = heap.eval.eval_roots.frame();
        let mut stack: Vec<ValueId> = Vec::new();
        let mut for_stack: Vec<ForFrame> = Vec::new();
        let mut call_stack: Vec<CallFrame> = Vec::new();
        let mut loop_cntxts: Vec<LoopCntxt> = Vec::new();
        let mut assign_candidates: Vec<Option<(SymId, ValueId)>> = Vec::new();
        let invalid = || EvalError::Condition("invalid byte code constant".into());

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
                Step::Call(source, source_cdr) => {
                    let frame = call_stack.pop().ok_or_else(invalid)?;
                    let CallFrameKind::General(fun) = frame.kind else {
                        return Err(invalid().into());
                    };
                    let result = if let Some(RObject::Primitive(id)) = heap.object(fun) {
                        if id.is_special() {
                            try_with_loop_cntxt!(call(heap, names, fun, source_cdr, env, source))
                        } else {
                            let arglist = try_with_loop_cntxt!(build_call_args(
                                heap,
                                names,
                                env,
                                &frame.args,
                                ArgBuild {
                                    eager: false,
                                    allow_missing: true,
                                    raw_const: false,
                                },
                                source
                            ));
                            try_with_loop_cntxt!(call(heap, names, fun, arglist, env, source))
                        }
                    } else {
                        let arglist = try_with_loop_cntxt!(build_call_args(
                            heap,
                            names,
                            env,
                            &frame.args,
                            ArgBuild {
                                eager: false,
                                allow_missing: false,
                                raw_const: false,
                            },
                            source
                        ));
                        try_with_loop_cntxt!(call(heap, names, fun, arglist, env, source))
                    };
                    stack.push(stack_roots.protect(result));
                }
                Step::CallBuiltin(source) => {
                    let frame = call_stack.pop().ok_or_else(invalid)?;
                    let result = match frame.kind {
                        CallFrameKind::General(fun) => {
                            let arglist = try_with_loop_cntxt!(build_call_args(
                                heap,
                                names,
                                env,
                                &frame.args,
                                ArgBuild {
                                    eager: true,
                                    allow_missing: true,
                                    raw_const: false,
                                },
                                source
                            ));
                            try_with_loop_cntxt!(call(heap, names, fun, arglist, env, source))
                        }
                        CallFrameKind::Internal(sym_val) => {
                            let arglist = try_with_loop_cntxt!(build_call_args(
                                heap,
                                names,
                                env,
                                &frame.args,
                                ArgBuild {
                                    eager: true,
                                    allow_missing: true,
                                    raw_const: false,
                                },
                                source
                            ));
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
                            try_with_loop_cntxt!(call(
                                heap,
                                names,
                                internal_prim,
                                outer_args,
                                env,
                                source
                            ))
                        }
                        _ => return Err(invalid().into()),
                    };
                    stack.push(stack_roots.protect(result));
                }
                Step::CallSpecial(source) => {
                    let result = try_with_loop_cntxt!(crate::eval::eval(heap, names, source, env));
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
                    let eager = matches!(heap.object(fun), Some(RObject::Primitive(id)) if !id.is_special());
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager,
                            allow_missing: true,
                            raw_const: is_special,
                        },
                        source
                    ));
                    let updated =
                        try_with_loop_cntxt!(call(heap, names, fun, arglist, env, source));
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
                    let eager = matches!(heap.object(fun), Some(RObject::Primitive(id)) if !id.is_special());
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager,
                            allow_missing: true,
                            raw_const: is_special,
                        },
                        source
                    ));
                    let val = try_with_loop_cntxt!(call(heap, names, fun, arglist, env, source));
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
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &arg_vals,
                        ArgBuild {
                            eager: true,
                            allow_missing: false,
                            raw_const: false,
                        },
                        source
                    ));
                    let primitive =
                        stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOT_CALL)));
                    let result =
                        try_with_loop_cntxt!(call(heap, names, primitive, arglist, env, source));
                    stack.push(stack_roots.protect(result));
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
                Step::StartSubset(prim, source, end_pc) => {
                    let lhs = *stack.last().ok_or_else(invalid)?;
                    let lhs = try_with_loop_cntxt!(force_if_promise(heap, names, lhs));
                    if value_is_object(heap, names, lhs) {
                        stack.pop();
                        let res = try_with_loop_cntxt!(dispatch_object_subset(
                            heap, names, env, prim, source, lhs
                        ));
                        stack.push(stack_roots.protect(res));
                        pc = end_pc;
                    } else {
                        call_stack.push(CallFrame {
                            kind: CallFrameKind::Subset(prim, source),
                            args: Vec::new(),
                        });
                    }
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
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source
                    ));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
                    let res =
                        try_with_loop_cntxt!(call(heap, names, primitive, arglist, env, source));
                    stack.push(stack_roots.protect(res));
                }
                Step::StartSubassign(prim, source, end_pc) => {
                    let len = stack.len();
                    if len < 2 {
                        return Err(invalid().into());
                    }
                    let lhs = try_with_loop_cntxt!(force_if_promise(heap, names, stack[len - 2]));
                    if value_is_object(heap, names, lhs) {
                        let rhs = stack.pop().ok_or_else(invalid)?;
                        let _ = stack.pop().ok_or_else(invalid)?;
                        let updated = try_with_loop_cntxt!(dispatch_object_subassign(
                            heap, names, env, prim, source, lhs, rhs
                        ));
                        stack.push(stack_roots.protect(updated));
                        pc = end_pc;
                    } else {
                        call_stack.push(CallFrame {
                            kind: CallFrameKind::Subassign(prim, source),
                            args: Vec::new(),
                        });
                    }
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
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &frame.args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source
                    ));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
                    let updated =
                        try_with_loop_cntxt!(call(heap, names, primitive, arglist, env, source));
                    stack.push(stack_roots.protect(updated));
                }
                Step::StartSubsetN(prim, source, end_pc) => {
                    let lhs = *stack.last().ok_or_else(invalid)?;
                    let lhs = try_with_loop_cntxt!(force_if_promise(heap, names, lhs));
                    if value_is_object(heap, names, lhs) {
                        stack.pop();
                        let res = try_with_loop_cntxt!(dispatch_object_subset(
                            heap, names, env, prim, source, lhs
                        ));
                        stack.push(stack_roots.protect(res));
                        pc = end_pc;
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
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &all_args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source
                    ));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
                    let res =
                        try_with_loop_cntxt!(call(heap, names, primitive, arglist, env, source));
                    stack.push(stack_roots.protect(res));
                }
                Step::StartSubassignN(prim, source, end_pc) => {
                    let len = stack.len();
                    if len < 2 {
                        return Err(invalid().into());
                    }
                    let lhs = try_with_loop_cntxt!(force_if_promise(heap, names, stack[len - 2]));
                    if value_is_object(heap, names, lhs) {
                        let rhs = stack.pop().ok_or_else(invalid)?;
                        let _ = stack.pop().ok_or_else(invalid)?;
                        let updated = try_with_loop_cntxt!(dispatch_object_subassign(
                            heap, names, env, prim, source, lhs, rhs
                        ));
                        stack.push(stack_roots.protect(updated));
                        pc = end_pc;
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
                    let arglist = try_with_loop_cntxt!(build_call_args(
                        heap,
                        names,
                        env,
                        &all_args,
                        ArgBuild {
                            eager: true,
                            allow_missing: true,
                            raw_const: false,
                        },
                        source
                    ));
                    let primitive = stack_roots.protect(heap.alloc(RObject::Primitive(prim)));
                    let updated =
                        try_with_loop_cntxt!(call(heap, names, primitive, arglist, env, source));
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
                    let primitive =
                        stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOLLAR)));
                    let res = try_with_loop_cntxt!(call(heap, names, primitive, args, env, source));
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
                    let primitive =
                        stack_roots.protect(heap.alloc(RObject::Primitive(ids::DOLLAR_ASSIGN)));
                    let updated =
                        try_with_loop_cntxt!(call(heap, names, primitive, args, env, source));
                    stack.push(stack_roots.protect(updated));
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
