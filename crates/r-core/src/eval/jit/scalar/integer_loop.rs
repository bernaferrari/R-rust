//! Execute an integer for-loop's scalar assignment before publishing its bindings.
//! No R code or collection can run while the evolving values live in Rust locals.
use super::{Assignment, Expression, Number, has_primitive, read_binding};
use crate::env;
use crate::eval::jit::IntegerLoopProgress;
use crate::eval::{
    EvalError, eval_cancelled, eval_deadline_exceeded, eval_depth_ceiling, eval_stack_guard,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymId;
use crate::object::{NA_INTEGER, RObject};
use crate::primitive_ids::{self as ids, PrimitiveId};

pub(super) fn interrupt(heap: &Heap) -> Option<crate::eval::RSignal> {
    let message = if eval_cancelled(heap) {
        "operation cancelled"
    } else if eval_deadline_exceeded(heap) {
        "evaluation time limit exceeded"
    } else {
        return None;
    };
    Some(EvalError::Condition(message.to_owned()).into())
}

enum LoopExpression {
    Literal(Number),
    Counter,
    Accumulator,
    Binary(PrimitiveId, Box<[Self; 2]>),
}

pub(in crate::eval::jit) fn run(
    assignment: &Assignment,
    heap: &mut Heap,
    frame: ValueId,
    assign_symbol: SymId,
    brace: Option<SymId>,
    counter: SymId,
    values: &[i32],
) -> IntegerLoopProgress {
    let target = assignment.target;
    if values.is_empty()
        || counter == target
        || [counter, target].contains(&assign_symbol)
        || heap.limits.eval_depth + 1 + usize::from(brace.is_some()) + assignment.rhs_depth
            > eval_depth_ceiling(heap)
        || heap.arena.gctorture_gap > 0
        || heap.arena.gc_requested
        || heap.gc_pressure()
        // Leave headroom for both published values and the counter of
        // an iteration that resumes in the evaluator.
        || heap.check_allocation(5, 4).is_err()
        || heap
            .limits
            .node_cap
                .is_some_and(|cap| cap.saturating_sub(heap.live_count()) < 3)
        || eval_stack_guard(heap).is_err()
        || brace.is_some_and(|name| {
            [counter, target].contains(&name) || !has_primitive(heap, frame, name, ids::BRACE)
        })
        || !has_primitive(heap, frame, assign_symbol, ids::ASSIGN)
    {
        return IntegerLoopProgress::default();
    }
    let Some(binding) = env::lookup_in_frame(heap, frame, target) else {
        return IntegerLoopProgress::default();
    };
    if binding.locked || binding.active {
        return IntegerLoopProgress::default();
    }
    match env::lookup_in_frame(heap, frame, counter) {
        Some(binding) if binding.locked || binding.active => return IntegerLoopProgress::default(),
        None if env::is_locked(heap, frame) => return IntegerLoopProgress::default(),
        _ => {}
    }

    let Some(mut accumulator) = Number::read(heap, binding.value) else {
        return IntegerLoopProgress::default();
    };
    let Some(expression) = LoopExpression::bind(&assignment.rhs, heap, frame, counter, target)
    else {
        return IntegerLoopProgress::default();
    };
    let mut progress = IntegerLoopProgress::default();
    for &index in values {
        if let Some(signal) = interrupt(heap) {
            progress.interrupt = Some(signal);
            break;
        }
        let Some(value) = expression.evaluate(index, accumulator) else {
            break;
        };
        accumulator = value;
        progress.completed += 1;
    }

    if progress.completed != 0 {
        let index = heap.alloc(RObject::Integer(vec![values[progress.completed - 1]]));
        let value = accumulator.allocate(heap);
        // Both destinations were checked before the scan. Allocation does
        // not invoke user code or collect, so the frame is still live.
        let Some(RObject::Environment { frame, .. }) = heap.object_mut(frame) else {
            return IntegerLoopProgress::default();
        };
        frame.insert(counter, index);
        frame.insert(target, value);
    }
    progress
}

impl LoopExpression {
    fn bind(
        expression: &Expression,
        heap: &Heap,
        frame: ValueId,
        counter: SymId,
        target: SymId,
    ) -> Option<Self> {
        let stable_operator = |name, expected| {
            name != counter && name != target && has_primitive(heap, frame, name, expected)
        };
        match expression {
            Expression::Literal(value) => Some(Self::Literal(*value)),
            Expression::Variable(name) if *name == counter => Some(Self::Counter),
            Expression::Variable(name) if *name == target => Some(Self::Accumulator),
            Expression::Variable(name) => read_binding(heap, frame, *name).map(Self::Literal),
            Expression::Group(name, inner) if stable_operator(*name, ids::PAREN) => {
                Self::bind(inner, heap, frame, counter, target)
            }
            Expression::Binary(name, op, args) if stable_operator(*name, *op) => {
                let [left, right] = args.as_ref();
                Some(Self::Binary(
                    *op,
                    Box::new([
                        Self::bind(left, heap, frame, counter, target)?,
                        Self::bind(right, heap, frame, counter, target)?,
                    ]),
                ))
            }
            _ => None,
        }
    }

    fn evaluate(&self, index: i32, accumulator: Number) -> Option<Number> {
        match self {
            Self::Literal(value) => Some(*value),
            Self::Counter => (index != NA_INTEGER).then_some(Number::Integer(index)),
            Self::Accumulator => Some(accumulator),
            Self::Binary(op, args) => {
                let [left, right] = args.as_ref();
                left.evaluate(index, accumulator)?
                    .binary(*op, right.evaluate(index, accumulator)?)
            }
        }
    }
}
