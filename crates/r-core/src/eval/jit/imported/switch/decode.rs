//! Linear decoder for GNU v12 bytecode streams and block entry points.
use super::super::super::{MAX_BLOCK, SymId, ids};
use super::super::{
    Argument, BytecodeChunk, Decode, GETFUN, GETVAR, Heap, Instruction, LDCONST, Op, RETURN,
    RObject, VERSION, ValueId, Word, constant, instructions, load,
};
use super::ir::{Block, ClosureSpec, FunLookup, Layout, PromSpec, Step, SwitchSpec};
use super::opcodes::{
    AND1ST, AND2ND, BASEGUARD, BRIFNOT, CALL, CALLBUILTIN, CALLSPECIAL, CHECKFUN, DDVAL,
    DDVAL_MISSOK, DECLNK, DECLNK_N, DECLNKSTK, DFLTC, DFLTSUBASSIGN, DFLTSUBASSIGN2, DFLTSUBSET,
    DFLTSUBSET2, DODOTS, DOLLAR, DOLLARGETS, DOLOOPBREAK, DOLOOPNEXT, DOMISSING, DOTCALL, DOTSERR,
    DUP, DUP2ND, ENDASSIGN, ENDASSIGN2, ENDFOR, ENDLOOPCNTXT, GETBUILTIN, GETGLOBFUN,
    GETINTLBUILTIN, GETSYMFUN, GETTER_CALL, GETVAR_MISSOK, GOTO, INCLNK, INCLNKSTK, INVISIBLE,
    LDFALSE, LDNULL, LDTRUE, MAKECLOSURE, MAKEPROM, MATH1, MATH1_TABLE, MATSUBASSIGN,
    MATSUBASSIGN2, MATSUBSET, MATSUBSET2, MAX_VM_WORDS, OR1ST, OR2ND, POP, PRINTVALUE, PUSHARG,
    PUSHCONSTARG, PUSHFALSEARG, PUSHNULLARG, PUSHTRUEARG, RETURNJMP, SETLOOPVAL, SETTAG,
    SETTER_CALL, SETVAR, SETVAR2, STARTASSIGN, STARTASSIGN2, STARTC, STARTFOR, STARTLOOPCNTXT,
    STARTSUBASSIGN, STARTSUBASSIGN_N, STARTSUBASSIGN2, STARTSUBASSIGN2_N, STARTSUBSET,
    STARTSUBSET_N, STARTSUBSET2, STARTSUBSET2_N, STEPFOR, SUBASSIGN_N, SUBASSIGN2_N, SUBSET_N,
    SUBSET2_N, SWAP, SWITCH, VECSUBASSIGN, VECSUBASSIGN2, VECSUBSET, VECSUBSET2, VISIBLE, binary,
    predicate, unary,
};
use super::verify::verify;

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
    match load(heap, nested) {
        Ok(Argument::Variable(sym)) => Ok(PromSpec::Variable(sym)),
        Ok(Argument::Literal { source, value }) => Ok(PromSpec::Literal { source, value }),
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

pub(in crate::eval::jit::imported) fn decode(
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

// Loop fragments return a single value unless a control transfer leaves
// the body. The artificial RETURN corresponds to the original trailing POP.
pub(in crate::eval::jit::imported) fn fragment(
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

fn validate(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
    start_pc: usize,
    incoming: Vec<u64>,
    layout: Layout,
) -> Result<Block, Decode> {
    let (steps, closures, switches) = decode_steps(heap, chunk, words, start_pc, layout)?;
    verify(steps, closures, switches, start_pc, incoming, layout)
}

type DecodedStream = (
    Vec<Option<(Step, usize)>>,
    Vec<ClosureSpec>,
    Vec<SwitchSpec>,
);

fn decode_steps(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
    start_pc: usize,
    layout: Layout,
) -> Result<DecodedStream, Decode> {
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

    Ok((steps, closures, switches))
}
