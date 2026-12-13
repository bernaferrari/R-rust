//! Acyclic GNU v12 statement blocks and switch code. The compiler emits a real, shadowable
//! stop("empty alternative ...") call that may return and fall through
//! into the no-match LDNULL. Prove both depths at that join, not just one.
use super::super::{
    EvalError, EvalResult, MAX_BLOCK, SymId, SymbolInterner, call, eval_symbol, ids,
};
use super::{
    BytecodeChunk, Decode, GETFUN, GETVAR, Heap, Instruction, LDCONST, Op, RETURN, RObject,
    VERSION, ValueId, Word, constant,
};

const SWITCH: Word = 102_i32.to_le_bytes();
const BRIFNOT: Word = 3_i32.to_le_bytes();
const GOTO: Word = 2_i32.to_le_bytes();
const POP: Word = 4_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();
const LDTRUE: Word = 18_i32.to_le_bytes();
const LDFALSE: Word = 19_i32.to_le_bytes();
const SETVAR: Word = 22_i32.to_le_bytes();

#[derive(Debug, Clone, Copy)]
enum Step {
    Get(SymId),
    Load(ValueId),
    Logical(bool),
    Binary(ids::PrimitiveId, ValueId, [ValueId; 2]),
    Call(usize),
    Set(ValueId),
    Pop,
    Invisible,
    Jump(usize),
    Branch(ValueId, usize),
    Next,
    Break,
    LoopReturn,
    Return,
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
}

fn symbol(heap: &Heap, id: ValueId) -> Result<SymId, Decode> {
    match heap.object(id) {
        Some(RObject::Symbol { name, .. }) => Ok(*name),
        _ => Err(Decode::Invalid),
    }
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
        // Leave single constants and variables to the existing leaf decoder.
        // Never execute a prefix of a mixed or unsupported instruction stream.
        if words.len() > MAX_BLOCK
            || words.len() <= 4
            || !matches!(
                words,
                [
                    VERSION,
                    GETVAR | LDCONST | LDNULL | LDTRUE | LDFALSE | GETFUN,
                    ..,
                    RETURN
                ]
            )
        {
            return Ok(None);
        }
        let source = *chunk.constants.first().ok_or(Decode::Invalid)?;
        let mut incoming = [0u64; MAX_BLOCK];
        incoming[1] = 1; // one entry, empty stack
        let block = validate(heap, chunk, words, 1, incoming, Layout::Program)?;
        return Ok(Some(Instruction {
            source,
            op: Op::Block(block),
        }));
    };
    if words.len() > MAX_BLOCK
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
    if !(2..=MAX_BLOCK).contains(&targets.len()) {
        return Err(Decode::Unsupported);
    }
    // One bit per possible depth. No frame survives a fused call and every
    // edge advances, so one forward pass suffices. No path is executed until
    // all targets have been checked against instruction boundaries.
    const { assert!(MAX_BLOCK <= u64::BITS as usize) };
    let mut incoming = [0u64; MAX_BLOCK];
    let mut offsets = Vec::with_capacity(targets.len());
    let pc = 8;
    for &target in targets {
        let dest = target as usize;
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
    crate::apply::assign_form(heap, names, args, env, false)?;
    heap.eval.visible = visible;
    Ok(())
}

pub(super) fn binary(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        44 => ids::ADD,
        45 => ids::SUB,
        46 => ids::MUL,
        47 => ids::DIV,
        51 => ids::EQ,
        52 => ids::NE,
        53 => ids::LT,
        54 => ids::LE,
        55 => ids::GE,
        56 => ids::GT,
        120 => ids::COLON,
        _ => return None,
    })
}

// GNU targets are absolute word offsets. Only the structured loop decoder
// can designate the two external destinations that re-enter its controller.
// Every other accepted jump advances within one fully verified block.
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
            let dest = i32::from_le_bytes(word) as usize;
            if dest == next {
                return Ok(Step::Next);
            }
            if dest == exit {
                return Ok(Step::Break);
            }
        }
        Ok(Step::Jump(self.local(word)?))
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
    if words.is_empty() || words.len() > MAX_BLOCK - 2 {
        return Err(Decode::Invalid);
    }
    let mut code = Vec::with_capacity(words.len() + 2);
    code.push(VERSION);
    code.extend_from_slice(words);
    code.push(RETURN);
    let mut incoming = [0u64; MAX_BLOCK];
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
    mut pc: usize,
    mut incoming: [u64; MAX_BLOCK],
    layout: Layout,
) -> Result<Block, Decode> {
    let in_loop = matches!(layout, Layout::Fragment | Layout::Body { .. });
    let mut steps = vec![None; words.len()];
    let mut calls = Vec::new();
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
            [opcode, index, ..] if in_loop && binary(*opcode).is_some() => {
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
            [SETVAR, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::Set(name), 2)
            }
            [POP, ..] => (Step::Pop, 1),
            [INVISIBLE, ..] => (Step::Invisible, 1),
            [GOTO, i, ..] => (layout.jump(*i)?, 2),
            [BRIFNOT, call, target, ..] => {
                let source = constant(chunk, *call)?;
                if !matches!(heap.object(source), Some(RObject::Language { .. })) {
                    return Err(Decode::Invalid);
                }
                (Step::Branch(source, layout.local(*target)?), 3)
            }
            [RETURN, _, ..] if matches!(layout, Layout::Body { .. }) => (Step::LoopReturn, 1),
            [RETURN, _, ..] if matches!(layout, Layout::Fragment) => {
                return Err(Decode::Unsupported);
            }
            [RETURN, ..] => (Step::Return, 1),
            _ => return Err(Decode::Unsupported),
        };
        let next = pc + width;
        if incoming[pc + 1..next].iter().any(|&d| d != 0) {
            return Err(Decode::Invalid);
        }
        steps[pc] = Some((op, next));
        let depths = incoming[pc];
        // Validate even dead jumps. GNU emits an unreachable GOTO after
        // a return, break or next in the first arm of an if expression.
        if let Step::Jump(dest) | Step::Branch(_, dest) = op {
            if dest < next {
                return Err(Decode::Unsupported);
            }
            if dest >= words.len() {
                return Err(Decode::Invalid);
            }
        }
        if depths != 0 {
            let after = match op {
                Step::Call(_) | Step::Get(_) | Step::Load(_) | Step::Logical(_) => depths << 1,
                Step::Return | Step::LoopReturn
                    if !matches!(layout, Layout::Switch) && depths != 2 =>
                {
                    return Err(Decode::Invalid);
                }
                Step::Next | Step::Break if depths != 1 => return Err(Decode::Invalid),
                Step::Return | Step::Pop | Step::Set(_) | Step::Branch(..) if depths & 1 != 0 => {
                    return Err(Decode::Invalid);
                }
                Step::Binary(..) if depths & 3 != 0 => return Err(Decode::Invalid),
                Step::Binary(..) | Step::Pop | Step::Branch(..) => depths >> 1,
                _ => depths,
            };
            match op {
                Step::Return | Step::LoopReturn | Step::Break | Step::Next => {}
                Step::Jump(dest) => incoming[dest] |= after,
                _ => {
                    if let Step::Branch(_, dest) = op {
                        incoming[dest] |= after;
                    }
                    if next >= words.len() {
                        return Err(Decode::Invalid);
                    }
                    incoming[next] |= after;
                }
            }
        }
        pc = next;
    }
    for &(op, _) in steps.iter().flatten() {
        if let Step::Jump(dest) | Step::Branch(_, dest) = op
            && steps[dest].is_none()
        {
            return Err(Decode::Invalid);
        }
    }
    Ok(Block {
        steps: steps.into_boxed_slice(),
        calls: calls.into_boxed_slice(),
    })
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
        mut pc: usize,
    ) -> EvalResult {
        let roots = heap.eval.eval_roots.frame();
        let mut stack = Vec::new();
        let invalid = || EvalError::Condition("invalid byte code constant".into());
        loop {
            let (step, next) = self.steps.get(pc).copied().flatten().ok_or_else(invalid)?;
            pc = next;
            match step {
                Step::Jump(dest) => pc = dest,
                Step::Branch(source, dest) => {
                    let test = stack.pop().ok_or_else(invalid)?;
                    let test = crate::eval::force_if_promise(heap, names, test)?;
                    if !crate::eval::condition_truth(heap, Some(names), test).inspect_err(|_| {
                        crate::eval::set_error_call(heap, names, source);
                    })? {
                        pc = dest;
                    }
                }
                Step::Next => return Err(crate::eval::RSignal::Next(env)),
                Step::Break => return Err(crate::eval::RSignal::Break(env)),
                Step::LoopReturn => {
                    let value = stack.pop().ok_or_else(invalid)?;
                    return Err(crate::eval::RSignal::Return(value, Some(env)));
                }
                Step::Get(name) => stack.push(roots.protect(eval_symbol(heap, names, name, env)?)),
                Step::Call(index) => {
                    let instruction = self.calls.get(index).ok_or_else(invalid)?;
                    stack.push(roots.protect(super::super::execute(
                        instruction,
                        heap,
                        names,
                        env,
                    )?));
                }
                Step::Logical(value) => {
                    heap.eval.visible = true;
                    stack.push(roots.protect(heap.alloc(RObject::Logical(vec![i32::from(value)]))));
                }
                Step::Load(value) => {
                    heap.eval.visible = true;
                    stack.push(roots.protect(heap.load_constant(names, value)?));
                }
                Step::Set(name) => {
                    let value = *stack.last().ok_or_else(invalid)?;
                    assign(heap, names, env, name, value)?;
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
                    roots.protect(args);
                    let primitive = roots.protect(heap.alloc(RObject::Primitive(id)));
                    let result = call(heap, names, primitive, args, env, source)?;
                    stack.push(roots.protect(result));
                }
                Step::Pop => {
                    stack.pop().ok_or_else(invalid)?;
                }
                Step::Invisible => heap.eval.visible = false,
                Step::Return => return Ok(stack.pop().ok_or_else(invalid)?),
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
        assert!(matches!(heap.object(result),Some(RObject::Integer(v)) if v==&[42]));
        assert!(heap.eval.visible);
        let hidden = code(&mut heap, &[12, 18, 4, 19, 22, 2, 15, 1]);
        let result = eval_bytecode(&mut heap, &mut names, hidden, env).unwrap();
        assert!(matches!(heap.object(result),Some(RObject::Logical(v)) if v==&[0]));
        assert!(!heap.eval.visible);
        heap.eval.jit.disable_bytecode = true;
        assert_eq!(
            eval_bytecode(&mut heap, &mut names, valid, env).unwrap(),
            ValueId::NIL
        );
        assert!(
            matches!(heap.object(crate::env::lookup_in_frame(&heap,env,x).unwrap().value),Some(RObject::Logical(v)) if v==&[0])
        );
    }
}
