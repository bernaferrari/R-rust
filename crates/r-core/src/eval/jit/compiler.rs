//! Bounded GNU v12 code generation. Plan the complete expression before
//! allocating bytecode. Limit nesting, total visited nodes (including
//! shared edges), and arguments per call independently. Unsupported or
//! cyclic trees keep the normal source evaluator.
use super::leaf::{finish, load_op};
use super::{EvalError, Heap, RObject, SymbolInterner, ValueId};
use crate::intern::SymId;
use crate::object::NA_INTEGER;
use crate::primitive_ids as ids;

struct Argument {
    value: ValueId,
    tag: ValueId,
    kind: Operand,
}

enum Operand {
    Leaf(i32),
    Call(Box<Plan>),
}

struct Plan {
    source: ValueId,
    fun: ValueId,
    args: Vec<Argument>,
    op: Option<i32>,
    optimize: i32,
}

struct Planner<'a> {
    heap: &'a Heap,
    names: &'a SymbolInterner,
    env: ValueId,
    scopes: Vec<ValueId>,
    remaining: usize,
    optimize: i32,
}

impl Planner<'_> {
    fn call(&mut self, source: ValueId, depth: usize) -> Option<Plan> {
        if depth >= 8 {
            return None;
        }
        let &RObject::Language {
            car: fun,
            cdr: mut cell,
            ..
        } = self.heap.object(source)?
        else {
            return None;
        };
        let &RObject::Symbol { name, .. } = self.heap.object(fun)? else {
            return None;
        };
        let label = self.names.symbol_name(name);
        if matches!(label, "browser" | "..." | "{" | "break" | "next") {
            return None;
        }
        let closure = label == "function";
        let mut args = Vec::new();
        while cell != ValueId::NIL {
            if args.len() == 8 {
                return None;
            }
            self.remaining = self.remaining.checked_sub(1)?;
            let &RObject::Pairlist {
                car: value,
                cdr,
                tag,
            } = self.heap.object(cell)?
            else {
                return None;
            };
            let kind = if closure && args.is_empty() {
                self.scopes.push(value);
                if value == ValueId::NIL {
                    Operand::Leaf(17)
                } else if matches!(self.heap.object(value), Some(RObject::Pairlist { .. })) {
                    Operand::Leaf(16)
                } else {
                    return None;
                }
            } else if let Some(op) = load_op(self.heap, self.names, value) {
                Operand::Leaf(op)
            } else {
                Operand::Call(Box::new(self.call(value, depth + 1)?))
            };
            args.push(Argument { value, tag, kind });
            cell = cdr;
        }
        if closure {
            self.scopes.pop();
            if args.len() != 3
                || (args[2].value != ValueId::NIL
                    && !matches!(self.heap.object(args[2].value), Some(RObject::Integer(_))))
            {
                return None;
            }
        }
        let op = if self.optimize > 0 && args.iter().all(|arg| arg.tag == ValueId::NIL) {
            operator(self.heap, self.env, &self.scopes, name, args.len())
                .filter(|&op| op != 22 || matches!(args[0].kind, Operand::Leaf(20)))
        } else {
            None
        };
        Some(Plan {
            source,
            fun,
            args,
            op,
            optimize: self.optimize,
        })
    }
}

// A formal shadows the operator even when it has a default. Never force
// a promise or invoke an active binding to decide whether to specialize.
fn operator(
    heap: &Heap,
    env: ValueId,
    scopes: &[ValueId],
    head: SymId,
    arity: usize,
) -> Option<i32> {
    for &scope in scopes {
        let mut formals = scope;
        for _ in 0..super::MAX_BLOCK {
            if formals == ValueId::NIL {
                break;
            }
            let &RObject::Pairlist { tag, cdr, .. } = heap.object(formals)? else {
                return None;
            };
            if matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if *name == head) {
                return None;
            }
            formals = cdr;
        }
        if formals != ValueId::NIL {
            return None;
        }
    }
    let (frame, binding) = crate::env::lookup(heap, env, head)?;
    if binding.active
        || (Some(frame) != heap.packages.base_env_id
            && Some(frame) != heap.packages.base_namespace_id)
    {
        return None;
    }
    let &RObject::Primitive(op) = heap.object(binding.value)? else {
        return None;
    };
    Some(match (op, arity) {
        (ids::ASSIGN, 2) => 22,
        (ids::FUNCTION, 3) => 41,
        (ids::SUB, 1) => 42,
        (ids::ADD, 1) => 43,
        (ids::ADD, 2) => 44,
        (ids::SUB, 2) => 45,
        (ids::MUL, 2) => 46,
        (ids::DIV, 2) => 47,
        (ids::POW, 2) => 48,
        (ids::EQ, 2) => 51,
        (ids::NE, 2) => 52,
        (ids::LT, 2) => 53,
        (ids::LE, 2) => 54,
        (ids::GE, 2) => 55,
        (ids::GT, 2) => 56,
        (ids::AND, 2) => 57,
        (ids::OR, 2) => 58,
        (ids::NOT, 1) => 59,
        _ => return None,
    })
}

// Folding must not call R code or move warnings from evaluation to
// compilation. Restrict it to unclassed finite scalar literals, and
// decline integer overflow rather than turning it into a constant NA.
#[derive(Clone, Copy)]
enum Number {
    Integer(i32),
    Real(f64),
}

impl Number {
    fn read(heap: &Heap, value: ValueId) -> Option<Self> {
        let slot = heap.get(value)?;
        if slot.attrib != ValueId::NIL || slot.flags.s4 {
            return None;
        }
        match &slot.body {
            RObject::Integer(x) if x.len() == 1 && x[0] != NA_INTEGER => Some(Self::Integer(x[0])),
            RObject::Real(x) if x.len() == 1 && x[0].is_finite() => Some(Self::Real(x[0])),
            _ => None,
        }
    }
    fn real(self) -> f64 {
        match self {
            Self::Integer(i) => f64::from(i),
            Self::Real(x) => x,
        }
    }
}

fn fold(heap: &Heap, op: i32, args: &[Argument]) -> Option<RObject> {
    use Number::Integer;
    let a = Number::read(heap, args.first()?.value)?;
    if matches!(op, 42 | 43) {
        let negative = op == 42;
        return Some(match a {
            Integer(x) => RObject::Integer(vec![if negative { -x } else { x }]),
            Number::Real(x) => RObject::Real(vec![if negative { -x } else { x }]),
        });
    }
    let b = Number::read(heap, args.get(1)?.value)?;
    if let (Integer(x), Integer(y), 44..=46) = (a, b, op) {
        let answer = match op {
            44 => x.checked_add(y),
            45 => x.checked_sub(y),
            _ => x.checked_mul(y),
        }?;
        return (answer != NA_INTEGER).then(|| RObject::Integer(vec![answer]));
    }
    let (x, y) = (a.real(), b.real());
    let value = match op {
        44 => x + y,
        45 => x - y,
        46 => x * y,
        47 => x / y,
        51..=56 => {
            let result = match op {
                51 => x == y,
                52 => x != y,
                53 => x < y,
                54 => x <= y,
                55 => x >= y,
                _ => x > y,
            };
            return Some(RObject::Logical(vec![i32::from(result)]));
        }
        _ => return None,
    };
    value.is_finite().then(|| RObject::Real(vec![value]))
}

struct Code {
    words: Vec<i32>,
    positions: Vec<i32>,
    constants: Vec<ValueId>,
    srcref: ValueId,
    srcref_index: Option<i32>,
}

impl Code {
    fn new(source: ValueId, srcref: ValueId) -> Self {
        Self {
            words: vec![crate::gnuser::GNU_BC_VERSION],
            positions: vec![NA_INTEGER],
            constants: vec![source],
            srcref,
            srcref_index: None,
        }
    }
    fn emit(&mut self, location: i32, words: &[i32]) {
        // GNU putcode interns location data after the operands of the
        // first instruction. Appending it after all code generation would
        // leave every subsequent pool operand off by one.
        if self.srcref != ValueId::NIL && self.srcref_index.is_none() {
            let index = if let Some(i) = self.constants.iter().position(|&v| v == self.srcref) {
                i
            } else {
                self.constants.push(self.srcref);
                self.constants.len() - 1
            };
            self.srcref_index = Some(index as i32);
        }
        self.words.extend_from_slice(words);
        self.positions.resize(self.words.len(), location);
    }
    fn put(&mut self, heap: &Heap, value: ValueId) -> i32 {
        let same = |&previous: &ValueId| {
            if previous == value {
                return true;
            }
            match (heap.object(previous), heap.object(value)) {
                (Some(RObject::Symbol { name: a, .. }), Some(RObject::Symbol { name: b, .. })) => {
                    a == b
                }
                _ => match (Number::read(heap, previous), Number::read(heap, value)) {
                    (Some(Number::Integer(x)), Some(Number::Integer(y))) => x == y,
                    (Some(Number::Real(x)), Some(Number::Real(y))) => x.to_bits() == y.to_bits(),
                    _ => false,
                },
            }
        };
        if let Some(index) = self.constants.iter().position(same) {
            return index as i32;
        }
        self.constants.push(value);
        self.constants.len() as i32 - 1
    }
    fn leaf(&mut self, heap: &Heap, value: ValueId, op: i32, location: ValueId) -> i32 {
        let index = self.put(heap, value);
        let loc = self.put(heap, location);
        if matches!(op, 16 | 20) {
            self.emit(loc, &[op, index]);
        } else {
            self.emit(loc, &[op]);
        }
        loc
    }

    fn nested(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        arg: &Argument,
        parent: ValueId,
    ) -> Result<ValueId, EvalError> {
        let mut code = Self::new(arg.value, self.srcref);
        // A simple promise reports the enclosing call. A nested call
        // supplies its own location unless folded into a literal.
        let loc = match &arg.kind {
            Operand::Leaf(op) => code.leaf(heap, arg.value, *op, parent),
            Operand::Call(plan) => code.expression(heap, names, plan, parent)?,
        };
        code.emit(loc, &[1]);
        finish(
            heap,
            names,
            code.words,
            code.positions,
            code.constants,
            code.srcref_index,
        )
    }

    fn expression(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        location: ValueId,
    ) -> Result<i32, EvalError> {
        let Some(op) = plan.op else {
            return self.call(heap, names, plan);
        };
        if plan.optimize >= 2
            && let Some(result) = fold(heap, op, &plan.args)
        {
            if let RObject::Logical(value) = result {
                let loc = self.put(heap, location);
                self.emit(loc, &[if value[0] == 1 { 18 } else { 19 }]);
                return Ok(loc);
            }
            let folded = heap.alloc(result);
            return Ok(self.leaf(heap, folded, 16, location));
        }
        let guard = if plan.optimize == 1 {
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[123, loc, 0]); // BASEGUARD jumps past this expression.
            Some(self.words.len() - 1)
        } else {
            None
        };
        let loc = if op == 41 {
            let body = self.nested(heap, names, &plan.args[1], plan.source)?;
            let parts = heap.alloc(RObject::List(vec![
                plan.args[0].value,
                body,
                plan.args[2].value,
            ]));
            let index = self.put(heap, parts);
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[41, index]); // MAKECLOSURE
            loc
        } else {
            let assign = op == 22;
            for arg in &plan.args[usize::from(assign)..] {
                match &arg.kind {
                    Operand::Leaf(load) => {
                        self.leaf(heap, arg.value, *load, arg.value);
                    }
                    Operand::Call(nested) => {
                        self.expression(heap, names, nested, arg.value)?;
                    }
                }
            }
            let target = assign.then(|| self.put(heap, plan.args[0].value));
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[op, target.unwrap_or(loc)]);
            if assign && guard.is_none() && plan.source == self.constants[0] {
                self.emit(loc, &[15]); // INVISIBLE
            }
            loc
        };
        if let Some(index) = guard {
            self.words[index] = self.words.len() as i32;
        }
        Ok(loc)
    }

    fn call(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
    ) -> Result<i32, EvalError> {
        let fun = self.put(heap, plan.fun);
        let loc = self.put(heap, plan.source);
        self.emit(loc, &[23, fun]); // GETFUN
        let mut promises = Vec::new();
        for arg in &plan.args {
            match &arg.kind {
                Operand::Leaf(load @ 17..=19) => self.emit(loc, &[*load + 18]),
                Operand::Leaf(16) => {
                    let index = self.put(heap, arg.value);
                    self.emit(loc, &[34, index]); // PUSHCONSTARG
                }
                _ => {
                    let symbol = match heap.object(arg.value) {
                        Some(RObject::Symbol { name, .. }) => Some(*name),
                        _ => None,
                    };
                    let existing =
                        symbol.and_then(|key| promises.iter().find(|(id, _)| *id == key));
                    let index = if let Some(&(_, index)) = existing {
                        index
                    } else {
                        let promise = self.nested(heap, names, arg, plan.source)?;
                        let index = self.put(heap, promise);
                        if let Some(key) = symbol {
                            promises.push((key, index));
                        }
                        index
                    };
                    self.emit(loc, &[29, index]); // MAKEPROM
                }
            }
            if arg.tag != ValueId::NIL {
                let tag = self.put(heap, arg.tag);
                self.emit(loc, &[31, tag]);
            }
        }
        self.emit(loc, &[38, loc]); // CALL
        Ok(loc)
    }
}

pub(super) fn source_reference(heap: &Heap, names: &SymbolInterner, obj: ValueId) -> ValueId {
    let Some(id) = crate::attrib::get_attrib(heap, names, obj, "srcref") else {
        return ValueId::NIL;
    };
    match heap.object(id) {
        Some(RObject::List(refs)) => refs.first().copied().unwrap_or(ValueId::NIL),
        Some(RObject::Integer(v)) if v.len() >= 6 => id,
        _ => ValueId::NIL,
    }
}

pub fn compile_expression(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    source: ValueId,
    env: ValueId,
    formals: ValueId,
    optimize: i32,
) -> Result<Option<ValueId>, EvalError> {
    compile_with_srcref(heap, names, source, env, formals, optimize, ValueId::NIL)
}

pub fn compile_with_srcref(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    source: ValueId,
    env: ValueId,
    formals: ValueId,
    optimize: i32,
    srcref: ValueId,
) -> Result<Option<ValueId>, EvalError> {
    let srcref = if srcref == ValueId::NIL {
        source_reference(heap, names, source)
    } else {
        srcref
    };
    let mut code = Code::new(source, srcref);
    let loc = if let Some(op) = load_op(heap, names, source) {
        code.leaf(heap, source, op, source)
    } else {
        let mut planner = Planner {
            heap,
            names,
            env,
            scopes: vec![formals],
            remaining: super::MAX_BLOCK,
            optimize,
        };
        let Some(plan) = planner.call(source, 0) else {
            return Ok(None);
        };
        code.expression(heap, names, &plan, source)?
    };
    code.emit(loc, &[1]);
    finish(
        heap,
        names,
        code.words,
        code.positions,
        code.constants,
        code.srcref_index,
    )
    .map(Some)
}
