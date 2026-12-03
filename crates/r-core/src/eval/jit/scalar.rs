//! Bounded scalar expressions in compiled code.
//! Every read is side-effect-free until the assignment commits.
use crate::env;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{SymId, SymbolInterner};
use crate::object::{NA_INTEGER, RObject};
use crate::prim::pairlist_parts;
use crate::primitive_ids::{self as ids, PrimitiveId};

pub(super) mod integer_loop;

const MAX_DEPTH: usize = 4;

#[derive(Debug)]
pub(super) struct Assignment {
    target: SymId,
    rhs: Expression,
    rhs_depth: usize,
}

#[derive(Debug)]
pub(super) struct ResultExpression {
    expression: Expression,
    depth: usize,
}

impl ResultExpression {
    pub(super) fn lower(heap: &Heap, names: &SymbolInterner, source: ValueId) -> Option<Self> {
        let (expression, depth) = Expression::lower(heap, names, source, MAX_DEPTH)?;
        if !matches!(expression, Expression::Binary(..)) {
            return None;
        }
        Some(Self { expression, depth })
    }

    pub(super) fn execute(&self, heap: &mut Heap, env: ValueId) -> Option<ValueId> {
        if heap.limits.eval_depth + self.depth - 1 > super::super::eval_depth_ceiling(heap) {
            return None;
        }
        let result = self.expression.read(heap, env)?;
        heap.eval.visible = true;
        Some(result.allocate(heap))
    }
}

#[derive(Debug)]
enum Expression {
    Literal(Number),
    Variable(SymId),
    Group(SymId, Box<Self>),
    Binary(SymId, PrimitiveId, Box<[Self; 2]>),
}

#[derive(Debug, Clone, Copy)]
enum Number {
    Integer(i32),
    Real(f64),
}

impl Assignment {
    pub(super) fn lower(heap: &Heap, names: &SymbolInterner, args: ValueId) -> Option<Self> {
        let [lhs, rhs] = operands(heap, args)?;
        let RObject::Symbol { name: target, .. } = heap.object(lhs)? else {
            return None;
        };
        if names.symbol_name(*target) == "..." {
            return None;
        }
        let (rhs, rhs_depth) = Expression::lower(heap, names, rhs, MAX_DEPTH)?;
        if !matches!(rhs, Expression::Binary(..)) {
            return None;
        }
        Some(Self {
            target: *target,
            rhs,
            rhs_depth,
        })
    }

    pub(super) fn execute(&self, heap: &mut Heap, env: ValueId) -> Option<ValueId> {
        if heap.limits.eval_depth + self.rhs_depth > super::super::eval_depth_ceiling(heap) {
            return None;
        }
        let target = env::lookup_in_frame(heap, env, self.target)?;
        if target.active || target.locked {
            return None;
        }
        let value = self.rhs.read(heap, env)?;
        let value = value.allocate(heap);
        // A live local binding was checked above, and no user code or GC has run since.
        env::define(heap, env, self.target, value).ok()?;
        heap.eval.visible = false;
        Some(value)
    }
}

impl Expression {
    fn lower(
        heap: &Heap,
        names: &SymbolInterner,
        value: ValueId,
        remaining: usize,
    ) -> Option<(Self, usize)> {
        if remaining == 0 {
            return None;
        }
        match heap.object(value)? {
            RObject::Symbol { name, .. } if names.symbol_name(*name) != "..." => {
                Some((Self::Variable(*name), 1))
            }
            RObject::Language { car, cdr, .. } => {
                let RObject::Symbol { name, .. } = heap.object(*car)? else {
                    return None;
                };
                let op = match names.symbol_name(*name) {
                    "(" => {
                        let [inner] = operands(heap, *cdr)?;
                        let (inner, depth) = Self::lower(heap, names, inner, remaining - 1)?;
                        return Some((Self::Group(*name, Box::new(inner)), depth + 1));
                    }
                    "+" => ids::ADD,
                    "-" => ids::SUB,
                    "*" => ids::MUL,
                    "/" => ids::DIV,
                    "%%" => ids::MOD,
                    _ => return None,
                };
                let [left, right] = operands(heap, *cdr)?;
                let (left, l_depth) = Self::lower(heap, names, left, remaining - 1)?;
                let (right, r_depth) = Self::lower(heap, names, right, remaining - 1)?;
                Some((
                    Self::Binary(*name, op, Box::new([left, right])),
                    1 + l_depth.max(r_depth),
                ))
            }
            _ => Number::read(heap, value).map(|number| (Self::Literal(number), 1)),
        }
    }

    fn read(&self, heap: &Heap, env: ValueId) -> Option<Number> {
        match self {
            Self::Literal(number) => Some(*number),
            Self::Variable(name) => read_binding(heap, env, *name),
            Self::Group(name, inner) if has_primitive(heap, env, *name, ids::PAREN) => {
                inner.read(heap, env)
            }
            Self::Binary(name, op, operands) if has_primitive(heap, env, *name, *op) => {
                let [left, right] = operands.as_ref();
                left.read(heap, env)?.binary(*op, right.read(heap, env)?)
            }
            _ => None,
        }
    }
}

impl Number {
    fn allocate(self, heap: &mut Heap) -> ValueId {
        heap.alloc(match self {
            Self::Integer(value) => RObject::Integer(vec![value]),
            Self::Real(value) => RObject::Real(vec![value]),
        })
    }

    fn read(heap: &Heap, value: ValueId) -> Option<Self> {
        let slot = heap.get(value)?;
        if slot.attrib != ValueId::NIL || slot.flags.s4 {
            return None;
        }
        match &slot.body {
            RObject::Integer(values) if matches!(values.as_slice(), [v] if *v != NA_INTEGER) => {
                Some(Self::Integer(values[0]))
            }
            RObject::Real(values) if matches!(values.as_slice(), [v] if v.is_finite()) => {
                Some(Self::Real(values[0]))
            }
            _ => None,
        }
    }

    fn real(self) -> f64 {
        match self {
            Self::Integer(value) => f64::from(value),
            Self::Real(value) => value,
        }
    }

    fn binary(self, op: PrimitiveId, other: Self) -> Option<Self> {
        if let (Self::Integer(left), Self::Integer(right)) = (self, other)
            && op != ids::DIV
        {
            let value = match op {
                ids::ADD => left.checked_add(right)?,
                ids::SUB => left.checked_sub(right)?,
                ids::MUL => left.checked_mul(right)?,
                ids::MOD if left >= 0 && right > 0 => left % right,
                _ => return None,
            };
            return (value != NA_INTEGER).then_some(Self::Integer(value));
        }
        let (left, right) = (self.real(), other.real());
        let value = match op {
            ids::ADD => left + right,
            ids::SUB => left - right,
            ids::MUL => left * right,
            ids::DIV => left / right,
            _ => return None,
        };
        value.is_finite().then_some(Self::Real(value))
    }
}

fn read_binding(heap: &Heap, env: ValueId, name: SymId) -> Option<Number> {
    let (_, binding) = env::lookup(heap, env, name)?;
    if binding.active {
        return None;
    }
    let value = match heap.object(binding.value)? {
        RObject::Promise { value, .. } => *value,
        _ => binding.value,
    };
    Number::read(heap, value)
}

fn operands<const N: usize>(heap: &Heap, mut args: ValueId) -> Option<[ValueId; N]> {
    let mut values = [ValueId::NIL; N];
    for value in &mut values {
        let (car, cdr, tag) = pairlist_parts(heap, args)?;
        if tag != ValueId::NIL {
            return None;
        }
        *value = car;
        args = cdr;
    }
    (args == ValueId::NIL).then_some(values)
}

fn has_primitive(heap: &Heap, env: ValueId, name: SymId, expected: PrimitiveId) -> bool {
    env::lookup(heap, env, name).is_some_and(|(_, binding)| {
        !binding.active
            && matches!(heap.object(binding.value), Some(RObject::Primitive(op)) if *op == expected)
    })
}
