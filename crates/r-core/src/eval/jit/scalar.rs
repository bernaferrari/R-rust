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
pub(super) mod replacement;

const MAX_DEPTH: usize = 4;

/// A scalar callback whose successful execution cannot run user code. The
/// operands and operators stay valid across GC, which only queues finalizers.
pub(crate) struct NumericCallback {
    expression: CallbackExpression,
    depth: usize,
}

enum CallbackExpression {
    Input,
    Sqrt,
    Literal(Number),
    Binary(PrimitiveId, Box<[Self; 2]>),
}

#[derive(Clone, Copy)]
struct CallbackBindings {
    input: SymId,
    extra: Option<(SymId, Number)>,
}

impl CallbackBindings {
    fn shadows(self, name: SymId) -> bool {
        self.input == name || self.extra.is_some_and(|(extra, _)| extra == name)
    }
}

impl NumericCallback {
    pub(crate) fn prepare(
        heap: &Heap,
        names: &SymbolInterner,
        fun: ValueId,
        extra_args: ValueId,
    ) -> Option<Self> {
        let jit = &heap.eval.jit;
        if jit.disable_bytecode || (jit.level < 2 && !jit.explicit.contains_key(&fun)) {
            return None;
        }
        // ApplyLoop has already resolved FUN and verified a direct,
        // unclassed atomic source. Only shortcut the actual primitive.
        if extra_args == ValueId::NIL && matches!(heap.object(fun)?, RObject::Primitive(ids::SQRT))
        {
            return Some(Self {
                expression: CallbackExpression::Sqrt,
                depth: 1,
            });
        }
        let &RObject::Closure { formals, body, env } = heap.object(fun)? else {
            return None;
        };
        let (_, tail, tag) = pairlist_parts(heap, formals)?;
        let input = formal_name(heap, names, tag)?;
        let extra = if extra_args == ValueId::NIL && tail == ValueId::NIL {
            None
        } else {
            // The only forwarded shape handled here has one exact name
            // match and one positional match. Inspect the shared promise's
            // value after the first application, without triggering a force.
            let (_, remaining_formals, formal_tag) = pairlist_parts(heap, tail)?;
            let (argument, remaining_args, argument_tag) = pairlist_parts(heap, extra_args)?;
            let name = formal_name(heap, names, formal_tag)?;
            if remaining_formals != ValueId::NIL
                || remaining_args != ValueId::NIL
                || name == input
                || name != formal_name(heap, names, argument_tag)?
            {
                return None;
            }
            let &RObject::Promise { value, .. } = heap.object(argument)? else {
                return None;
            };
            Some((name, Number::read(heap, value)?))
        };
        let ResultExpression { expression, depth } = ResultExpression::lower(heap, names, body)?;
        Some(Self {
            expression: expression.bind_callback(heap, env, CallbackBindings { input, extra })?,
            depth,
        })
    }

    pub(crate) fn execute(
        &self,
        heap: &mut Heap,
        source: ValueId,
        index: usize,
    ) -> Option<ValueId> {
        let result = self.evaluate_at(heap, source, index)?;
        heap.eval.visible = true;
        Some(result.allocate(heap))
    }

    pub(crate) fn real_at(&self, heap: &mut Heap, source: ValueId, index: usize) -> Option<f64> {
        self.evaluate_at(heap, source, index).map(Number::real)
    }

    fn evaluate_at(&self, heap: &mut Heap, source: ValueId, index: usize) -> Option<Number> {
        // Let the ordinary activation report resource failures in its context.
        if heap.limits.eval_depth + self.depth > super::super::eval_depth_ceiling(heap) {
            return None;
        }
        super::super::eval_entry_guard(heap).ok()?;
        let input = match heap.object(source)? {
            RObject::Integer(values) => {
                let value = *values.get(index)?;
                (value != NA_INTEGER).then_some(Number::Integer(value))?
            }
            RObject::Real(values) => {
                let value = *values.get(index)?;
                value.is_finite().then_some(Number::Real(value))?
            }
            _ => return None,
        };
        self.expression.evaluate(input)
    }
}

impl CallbackExpression {
    fn evaluate(&self, input: Number) -> Option<Number> {
        match self {
            Self::Input => Some(input),
            // Negative inputs need the normal warning and handler context.
            Self::Sqrt => (input.real() >= 0.0).then(|| Number::Real(input.real().sqrt())),
            Self::Literal(value) => Some(*value),
            Self::Binary(op, args) => args[0]
                .evaluate(input)?
                .binary(*op, args[1].evaluate(input)?),
        }
    }
}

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

    fn bind_callback(
        &self,
        heap: &Heap,
        env: ValueId,
        bindings: CallbackBindings,
    ) -> Option<CallbackExpression> {
        match self {
            Self::Literal(value) => Some(CallbackExpression::Literal(*value)),
            Self::Variable(name) if *name == bindings.input => Some(CallbackExpression::Input),
            Self::Variable(name) => {
                let captured = match bindings.extra {
                    Some((extra, value)) if *name == extra => value,
                    _ => read_binding(heap, env, *name)?,
                };
                Some(CallbackExpression::Literal(captured))
            }
            Self::Group(name, inner)
                if !bindings.shadows(*name) && has_primitive(heap, env, *name, ids::PAREN) =>
            {
                inner.bind_callback(heap, env, bindings)
            }
            Self::Binary(name, op, args)
                if !bindings.shadows(*name) && has_primitive(heap, env, *name, *op) =>
            {
                Some(CallbackExpression::Binary(
                    *op,
                    Box::new([
                        args[0].bind_callback(heap, env, bindings)?,
                        args[1].bind_callback(heap, env, bindings)?,
                    ]),
                ))
            }
            _ => None,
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
        if slot.attrib != ValueId::NIL || slot.flags.s4() {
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

fn formal_name(heap: &Heap, names: &SymbolInterner, tag: ValueId) -> Option<SymId> {
    let &RObject::Symbol { name, .. } = heap.object(tag)? else {
        return None;
    };
    (!matches!(names.symbol_name(name), "..." | "")).then_some(name)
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
