//! Verified GNU GETFUN ... CALL frames. The retained call supplies syntax
//! for specials and diagnostics. Closures and builtins consume the operands
//! encoded by the argument opcodes, even if the source has been edited.
use super::{
    Action, Argument, BytecodeChunk, CALL, Decode, GETFUN, Heap, Instruction, Op, RObject, ValueId,
    Word, constant, load,
};
use crate::eval::{EvalError, EvalResult, RSignal, eval_entry_guard, force_if_promise};
use crate::intern::SymbolInterner;

const MAKEPROM: Word = 29_i32.to_le_bytes();
const DOMISSING: Word = 30_i32.to_le_bytes();
const SETTAG: Word = 31_i32.to_le_bytes();
const DODOTS: Word = 32_i32.to_le_bytes();
const PUSHCONSTARG: Word = 34_i32.to_le_bytes();
const PUSHNULLARG: Word = 35_i32.to_le_bytes();
const PUSHTRUEARG: Word = 36_i32.to_le_bytes();
const PUSHFALSEARG: Word = 37_i32.to_le_bytes();

#[derive(Debug)]
pub(in crate::eval::jit) struct Actual {
    kind: Kind,
    tag: ValueId,
}

#[derive(Debug)]
enum Kind {
    Load(Argument),
    Bytecode(ValueId),
    Logical(bool),
    Missing,
    Dots,
}

/// Return the entire frame's width. The enclosing block verifier rejects
/// incoming edges to any operand or instruction inside this fused step.
pub(super) fn decode(
    heap: &Heap,
    chunk: &BytecodeChunk,
    words: &[Word],
) -> Result<(Instruction, usize), Decode> {
    let [GETFUN, index, params @ ..] = words else {
        return Err(Decode::Invalid);
    };
    let Some(RObject::Symbol { name, .. }) = heap.object(constant(chunk, *index)?) else {
        return Err(Decode::Invalid);
    };
    let mut rest = params;
    let mut params = Vec::new();
    loop {
        if let [CALL, call, ..] = rest {
            let source = constant(chunk, *call)?;
            let Some(RObject::Language { cdr, .. }) = heap.object(source) else {
                return Err(Decode::Invalid);
            };
            let op = Op::Call {
                name: *name,
                args: *cdr,
                action: Action::Promises(params.into_boxed_slice()),
            };
            return Ok((Instruction { source, op }, words.len() - rest.len() + 2));
        }
        if params.len() >= super::super::MAX_BLOCK {
            return Err(Decode::Unsupported);
        }
        let (kind, tail) = match rest {
            [MAKEPROM, index, tail @ ..] => {
                let code_id = constant(chunk, *index)?;
                let Some(RObject::Bytecode(code)) = heap.object(code_id) else {
                    return Err(Decode::Invalid);
                };
                match load(heap, code) {
                    Ok(arg) => (Kind::Load(arg), tail),
                    Err(Decode::Unsupported) => {
                        let nested_words = super::instructions(code)?;
                        if !matches!(nested_words, [super::VERSION, _, ..]) {
                            return Err(Decode::Invalid);
                        }
                        (Kind::Bytecode(code_id), tail)
                    }
                    Err(Decode::Invalid) => return Err(Decode::Invalid),
                }
            }
            [PUSHCONSTARG, index, tail @ ..] => {
                let value = constant(chunk, *index)?;
                (
                    Kind::Load(Argument::Literal {
                        source: value,
                        value,
                    }),
                    tail,
                )
            }
            [PUSHNULLARG, tail @ ..] => (
                Kind::Load(Argument::Literal {
                    source: ValueId::NIL,
                    value: ValueId::NIL,
                }),
                tail,
            ),
            [PUSHTRUEARG, tail @ ..] => (Kind::Logical(true), tail),
            [PUSHFALSEARG, tail @ ..] => (Kind::Logical(false), tail),
            [DOMISSING, tail @ ..] => (Kind::Missing, tail),
            [DODOTS, tail @ ..] => (Kind::Dots, tail),
            [] | [SETTAG, ..] | [CALL | MAKEPROM | PUSHCONSTARG] => return Err(Decode::Invalid),
            _ => return Err(Decode::Unsupported),
        };
        let tag = if let [SETTAG, index, more @ ..] = tail {
            let tag = constant(chunk, *index)?;
            if matches!(kind, Kind::Dots)
                || !matches!(heap.object(tag), Some(RObject::Symbol { .. }))
            {
                return Err(Decode::Invalid);
            }
            rest = more;
            tag
        } else {
            rest = tail;
            ValueId::NIL
        };
        params.push(Actual { kind, tag });
    }
}

// Link only freshly allocated pairlist cells. The rooted head keeps every
// earlier promise live while a later argument runs user code or triggers GC.
#[derive(Default)]
struct Actuals {
    head: ValueId,
    last: ValueId,
    len: usize,
}

impl Actuals {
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

pub(in crate::eval::jit) fn arguments(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    args: &[Actual],
    eager: bool,
    source: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let mut actuals = Actuals::default();
    for arg in args {
        let (expr, value) = match arg.kind {
            Kind::Load(Argument::Variable(symbol)) => (symbol, ValueId::UNBOUND),
            Kind::Load(Argument::Literal { source, value }) => {
                (source, heap.load_constant(names, value)?)
            }
            Kind::Bytecode(code_id) => (code_id, ValueId::UNBOUND),
            Kind::Logical(flag) => {
                let value = heap.alloc(RObject::Logical(vec![i32::from(flag)]));
                (value, value)
            }
            Kind::Missing => {
                if eager {
                    crate::eval::set_error_call(heap, names, source);
                    return Err(EvalError::Condition(format!(
                        "argument {} is empty",
                        actuals.len + 1
                    ))
                    .into());
                }
                actuals.append(heap, &roots, ValueId::MISSING, arg.tag)?;
                continue;
            }
            Kind::Dots => {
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
                    if eager {
                        if car == ValueId::MISSING {
                            return Err(crate::eval::unnamed_missing_argument(heap, names, env));
                        }
                        force_if_promise(heap, names, car)?;
                    }
                    actuals.append(heap, &roots, car, tag)?;
                    cursor = cdr;
                }
                continue;
            }
        };
        let promise = heap.alloc(RObject::Promise { expr, env, value });
        actuals.append(heap, &roots, promise, arg.tag)?;
        if eager {
            force_if_promise(heap, names, promise)?;
        }
    }
    Ok(actuals.head)
}
