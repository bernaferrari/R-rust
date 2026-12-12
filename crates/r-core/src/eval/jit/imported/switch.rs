//! Acyclic GNU v12 switch code. The compiler emits a real, shadowable
//! stop("empty alternative ...") call that may return and fall through
//! into the no-match LDNULL. Prove both depths at that join, not just one.
use super::super::{
    Action, EvalError, EvalResult, MAX_BLOCK, SymId, SymbolInterner, call, eval_symbol, ids,
};
use super::{
    BytecodeChunk, CALL, Decode, GETFUN, GETVAR, Heap, Instruction, LDCONST, Op, RETURN, RObject,
    VERSION, ValueId, Word, constant,
};

const SWITCH: Word = 102_i32.to_le_bytes();
const PUSHCONSTARG: Word = 34_i32.to_le_bytes();
const GOTO: Word = 2_i32.to_le_bytes();
const POP: Word = 4_i32.to_le_bytes();
const INVISIBLE: Word = 15_i32.to_le_bytes();
const LDNULL: Word = 17_i32.to_le_bytes();
const SETVAR: Word = 22_i32.to_le_bytes();

#[derive(Debug, Clone, Copy)]
enum Step {
    Get(SymId),
    Load(ValueId),
    Call {
        name: SymId,
        source: ValueId,
        args: ValueId,
        value: ValueId,
    },
    Set(ValueId),
    Pop,
    Invisible,
    Jump(usize),
    Return,
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Switch {
    selector: SymId,
    source: ValueId,
    offsets: Box<[usize]>,
    steps: Box<[Option<(Step, usize)>]>,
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
        return Ok(None);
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
    let mut pc = 8;
    for &target in targets {
        let dest = target as usize;
        if !(pc..words.len()).contains(&dest) {
            return Err(Decode::Invalid);
        }
        offsets.push(dest);
        incoming[dest] = 1;
    }
    let mut steps = vec![None; words.len()];
    while pc < words.len() {
        let (op, width) = match &words[pc..] {
            [GETVAR, i, ..] => (Step::Get(symbol(heap, constant(chunk, *i)?)?), 2),
            [LDCONST, i, ..] => (Step::Load(constant(chunk, *i)?), 2),
            [LDNULL, ..] => (Step::Load(ValueId::NIL), 1),
            [GETFUN, fun, PUSHCONSTARG, arg, CALL, i, ..] => {
                // GETFUN and CALL form a complete frame with one literal.
                // CALL retains its source separately from the code operands.
                let source = constant(chunk, *i)?;
                let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
                    return Err(Decode::Invalid);
                };
                let name = symbol(heap, constant(chunk, *fun)?)?;
                let value = constant(chunk, *arg)?;
                (
                    Step::Call {
                        name,
                        source,
                        args: *cdr,
                        value,
                    },
                    6,
                )
            }
            [SETVAR, i, ..] => {
                let name = constant(chunk, *i)?;
                symbol(heap, name)?;
                (Step::Set(name), 2)
            }
            [POP, ..] => (Step::Pop, 1),
            [INVISIBLE, ..] => (Step::Invisible, 1),
            [GOTO, i, ..] => (Step::Jump(i32::from_le_bytes(*i) as usize), 2),
            [RETURN, ..] => (Step::Return, 1),
            _ => return Err(Decode::Unsupported),
        };
        let next = pc + width;
        if incoming[pc + 1..next].iter().any(|&d| d != 0) {
            return Err(Decode::Invalid);
        }
        steps[pc] = Some((op, next));
        let depths = incoming[pc];
        if depths != 0 {
            let after = match op {
                Step::Call { .. } | Step::Get(_) | Step::Load(_) => depths << 1,
                Step::Return | Step::Pop | Step::Set(_) if depths & 1 != 0 => {
                    return Err(Decode::Invalid);
                }
                Step::Pop => depths >> 1,
                _ => depths,
            };
            if !matches!(op, Step::Return) {
                let dest = if let Step::Jump(dest) = op {
                    dest
                } else {
                    next
                };
                if dest < next {
                    return Err(Decode::Unsupported);
                }
                if dest >= words.len() {
                    return Err(Decode::Invalid);
                }
                incoming[dest] |= after;
            }
        }
        pc = next;
    }
    let plan = Switch {
        selector,
        source,
        offsets: offsets.into_boxed_slice(),
        steps: steps.into_boxed_slice(),
    };
    Ok(Some(Instruction {
        source,
        op: Op::Switch(Box::new(plan)),
    }))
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
        let mut pc = self
            .offsets
            .get(index)
            .copied()
            .unwrap_or(self.offsets[self.offsets.len() - 1]);
        let mut stack = Vec::new();
        let invalid = || EvalError::Condition("invalid byte code constant".into());
        loop {
            let (step, next) = self.steps.get(pc).copied().flatten().ok_or_else(invalid)?;
            pc = next;
            match step {
                Step::Jump(dest) => pc = dest,
                Step::Get(name) => stack.push(roots.protect(eval_symbol(heap, names, name, env)?)),
                Step::Call {
                    name,
                    source,
                    args,
                    value,
                } => {
                    let literal = super::Argument::Literal {
                        source: value,
                        value,
                    };
                    let action = Action::Promises(Box::new([literal]));
                    let instruction = Instruction {
                        source,
                        op: Op::Call { name, args, action },
                    };
                    stack.push(roots.protect(super::super::execute(
                        &instruction,
                        heap,
                        names,
                        env,
                    )?));
                }
                Step::Load(value) => {
                    heap.eval.visible = true;
                    stack.push(roots.protect(heap.load_constant(names, value)?));
                }
                Step::Set(name) => {
                    let value = *stack.last().ok_or_else(invalid)?;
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
