//! Fuse simple integer replacements without inferring ownership of a heap value.
//! The destination is always a new private Vec until the completed prefix commits.
use super::{has_primitive, operands};
use crate::env;
use crate::eval::jit::{Instruction, LoopProgress, Op};
use crate::eval::{eval_depth_ceiling, eval_stack_guard};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{SymId, SymbolInterner};
use crate::object::RObject;
use crate::primitive_ids as ids;

/// A direct global write with a literal index can bypass the full setter
/// only when no other reachable edge can observe the change. All checks
/// precede the write. A miss leaves the ordinary evaluator in charge.
pub fn write_global_scalar(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    frame: ValueId,
    lhs: ValueId,
    rhs: ValueId,
) -> Option<()> {
    if Some(frame) != heap.packages.global_env_id
        || !heap.sole_opaque_primitive()
        || !heap.eval.contexts.is_empty()
        || !heap.eval.loop_frames.is_empty()
        || !heap.eval.jit.uses_base_dispatch(heap)
        || heap.arena.gctorture_gap > 0
        || heap.arena.gc_requested
        || heap.limits.eval_depth + 6 > eval_depth_ceiling(heap)
        || env::is_locked(heap, frame)
        || env::lookup_in_frame(heap, frame, names.intern_symbol("*tmp*")).is_some()
    {
        return None;
    }
    let RObject::Language { car, cdr, .. } = heap.object(lhs)? else {
        return None;
    };
    let [object, index] = operands(heap, *cdr)?;
    let RObject::Symbol { name: getter, .. } = heap.object(*car)? else {
        return None;
    };
    let (setter, id) = match names.symbol_name(*getter) {
        "[" => ("[<-", ids::SUBSET_ASSIGN),
        "[[" => ("[[<-", ids::SUBSET2_ASSIGN),
        _ => return None,
    };
    if !has_primitive(heap, frame, names.intern_symbol(setter), id) {
        return None;
    }
    let RObject::Symbol { name, .. } = heap.object(object)? else {
        return None;
    };
    let name = *name;
    let binding = env::lookup_in_frame(heap, frame, name)?;
    if !ordinary(names, name) || binding.locked || binding.active || binding.omitted {
        return None;
    }
    let old = binding.value;
    for v in [old, rhs, index] {
        let slot = heap.get(v)?;
        if slot.attrib != ValueId::NIL || slot.flags.s4() {
            return None;
        }
    }
    let i = match heap.object(index)? {
        RObject::Integer(v) if v.len() == 1 => usize::try_from(v[0]).ok()?.checked_sub(1)?,
        RObject::Real(v) if v.len() == 1 && v[0].fract() == 0.0 => {
            (v[0] as usize).checked_sub(1)?
        }
        _ => return None,
    };
    enum Scalar {
        Int(i32),
        Real(f64),
    }
    let value = match (heap.object(old)?, heap.object(rhs)?) {
        (RObject::Integer(x), RObject::Integer(v)) if i < x.len() && v.len() == 1 => {
            Scalar::Int(v[0])
        }
        (RObject::Real(x), RObject::Real(v)) if i < x.len() && v.len() == 1 => Scalar::Real(v[0]),
        _ => return None,
    };
    if !crate::gc::detached_except(heap, old, rhs, Some((frame, name))) {
        return None;
    }
    match (&mut heap.get_mut(old)?.body, value) {
        (RObject::Integer(x), Scalar::Int(n)) => x[i] = n,
        (RObject::Real(x), Scalar::Real(n)) => x[i] = n,
        _ => return None,
    }
    Some(())
}

enum Input {
    Counter,
    Constant(i32),
}

impl Input {
    fn bind(
        heap: &Heap,
        names: &SymbolInterner,
        frame: ValueId,
        expr: ValueId,
        counter: SymId,
        target: SymId,
    ) -> Option<Self> {
        let value = match heap.object(expr)? {
            RObject::Symbol { name, .. } => {
                if *name == counter {
                    return Some(Self::Counter);
                }
                if *name == target || !ordinary(names, *name) {
                    return None;
                }
                let (_, binding) = env::lookup(heap, frame, *name)?;
                if binding.active || binding.omitted {
                    return None;
                }
                binding.value
            }
            _ => expr,
        };
        let [n] = integers(heap, value)? else {
            return None;
        };
        Some(Self::Constant(*n))
    }

    fn value(&self, counter: i32) -> i32 {
        match self {
            Self::Counter => counter,
            Self::Constant(n) => *n,
        }
    }
}

fn integers(heap: &Heap, value: ValueId) -> Option<&[i32]> {
    let slot = heap.get(value)?;
    if slot.attrib != ValueId::NIL || slot.flags.s4() {
        return None;
    }
    match &slot.body {
        RObject::Integer(v) => Some(v),
        _ => None,
    }
}

fn ordinary(names: &SymbolInterner, symbol: SymId) -> bool {
    let name = names.symbol_name(symbol);
    !matches!(name, "" | "*tmp*") && !name.starts_with("..")
}

struct Write {
    target: SymId,
    source: ValueId,
    index: Input,
    rhs: Input,
}

impl Write {
    fn prepare(
        code: &Instruction,
        heap: &Heap,
        names: &mut SymbolInterner,
        frame: ValueId,
        brace: Option<SymId>,
        counter: SymId,
    ) -> Option<Self> {
        let Op::Call { name, args, .. } = &code.op else {
            return None;
        };
        if names.symbol_name(*name) != "<-" {
            return None;
        }
        let [lhs, rhs] = operands(heap, *args)?;
        let RObject::Language { car, cdr, .. } = heap.object(lhs)? else {
            return None;
        };
        let RObject::Symbol { name: getter, .. } = heap.object(*car)? else {
            return None;
        };
        let (read, setter, write) = match names.symbol_name(*getter) {
            "[" => (ids::SUBSET, "[<-", ids::SUBSET_ASSIGN),
            "[[" => (ids::EXTRACT, "[[<-", ids::SUBSET2_ASSIGN),
            _ => return None,
        };
        let [base, index] = operands(heap, *cdr)?;
        let RObject::Symbol { name: target, .. } = heap.object(base)? else {
            return None;
        };
        let target = *target;
        if target == counter
            || !ordinary(names, target)
            || !ordinary(names, counter)
            || env::is_locked(heap, frame)
            || env::lookup_in_frame(heap, frame, names.intern_symbol("*tmp*")).is_some()
            || env::lookup_in_frame(heap, frame, counter).is_some_and(|b| b.active || b.locked)
        {
            return None;
        }
        let binding = env::lookup_in_frame(heap, frame, target)?;
        if binding.locked || binding.active || binding.omitted {
            return None;
        }
        let stable = |symbol, id| {
            symbol != target && symbol != counter && has_primitive(heap, frame, symbol, id)
        };
        if !stable(*name, ids::ASSIGN)
            || !stable(*getter, read)
            || !stable(names.intern_symbol(setter), write)
            || brace.is_some_and(|symbol| !stable(symbol, ids::BRACE))
        {
            return None;
        }
        Some(Self {
            target,
            source: binding.value,
            index: Input::bind(heap, names, frame, index, counter, target)?,
            rhs: Input::bind(heap, names, frame, rhs, counter, target)?,
        })
    }
}

pub(in crate::eval::jit) fn run(
    code: &Instruction,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    frame: ValueId,
    brace: Option<SymId>,
    counter: SymId,
    values: &[i32],
) -> LoopProgress {
    let mut progress = LoopProgress::default();
    if values.len() < 2
        || !heap.eval.jit.uses_base_dispatch(heap)
        || heap.arena.gctorture_gap > 0
        || heap.arena.gc_requested
        || heap.limits.eval_depth + 6 + usize::from(brace.is_some()) > eval_depth_ceiling(heap)
        || heap
            .limits
            .node_cap
            .is_some_and(|cap| cap.saturating_sub(heap.live_count()) < 3)
    {
        return progress;
    }
    let Some(plan) = Write::prepare(code, heap, names, frame, brace, counter) else {
        return progress;
    };
    if eval_stack_guard(heap).is_err() {
        return progress;
    }
    let Some(original) = integers(heap, plan.source) else {
        return progress;
    };
    // Reserve for the vector, final counter and a possible fallback counter.
    if heap
        .check_allocation(original.len().saturating_add(2), size_of::<i32>())
        .is_err()
    {
        return progress;
    }
    let mut updated = Vec::new();
    for &i in values {
        if let Some(signal) = super::integer_loop::interrupt(heap) {
            progress.interrupt = Some(signal);
            break;
        }
        let index = plan.index.value(i);
        if index <= 0 || index as usize > original.len() {
            break;
        }
        if progress.completed == 0 {
            if updated.try_reserve_exact(original.len()).is_err() {
                return progress;
            }
            updated.extend_from_slice(original);
        }
        updated[index as usize - 1] = plan.rhs.value(i);
        progress.completed += 1;
    }
    if progress.completed > 0 {
        // No callbacks or collection occur between validation and publication.
        // The ordinary evaluator binds any next (failed or interrupted) counter.
        let last = heap.alloc(RObject::Integer(vec![values[progress.completed - 1]]));
        let result = heap.alloc(RObject::Integer(updated));
        let Some(RObject::Environment { frame, .. }) = heap.object_mut(frame) else {
            return LoopProgress::default();
        };
        frame.insert(counter, last);
        frame.insert(plan.target, result);
    }
    progress
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::jit::{compile, install_base_dispatch, run_numeric_loop};
    use crate::eval::{EvalError, RSignal};
    use crate::parser::parse_native_expressions;
    use std::sync::{Arc, atomic::AtomicBool};

    #[test]
    fn integer_replacement_publishes_one_new_vector_and_only_the_completed_prefix() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        install_base_dispatch(&mut heap, |_, _, _, _, _| unreachable!());
        let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        for (name, primitive) in [
            ("<-", ids::ASSIGN),
            ("[", ids::SUBSET),
            ("[<-", ids::SUBSET_ASSIGN),
        ] {
            let binding = heap.alloc(RObject::Primitive(primitive));
            env::define(&mut heap, frame, names.intern_symbol(name), binding).unwrap();
        }
        let target = names.intern_symbol("x");
        let counter = names.intern_symbol("i");
        let source = heap.alloc(RObject::Integer(vec![0; 1000]));
        let retained = heap.arena.retained_roots.register(source);
        env::define(&mut heap, frame, target, source).unwrap();
        let expr = parse_native_expressions("x[i] <- i", &mut heap, &mut names).unwrap()[0];
        let code = compile(&heap, &names, expr, false);
        let indices: Vec<i32> = (1..=1001).collect();
        let mut run = |heap: &mut Heap| {
            run_numeric_loop(
                &code,
                heap,
                &mut names,
                frame,
                counter,
                crate::eval::jit::LoopValues::Integers(&indices),
            )
        };

        heap.limits.cancellation = Some(Arc::new(AtomicBool::new(true)));
        let cancelled = run(&mut heap);
        assert_eq!(cancelled.completed, 0);
        assert!(matches!(
            cancelled.interrupt,
            Some(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "operation cancelled")
        ));
        heap.limits.cancellation = None;
        heap.limits.eval_deadline = Some(web_time::Instant::now());
        let expired = run(&mut heap);
        assert_eq!(expired.completed, 0);
        assert!(matches!(
            expired.interrupt,
            Some(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "evaluation time limit exceeded")
        ));
        heap.limits.eval_deadline = None;
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 4000);
        assert_eq!(run(&mut heap).completed, 0);
        heap.limits.memory_cap_bytes = None;
        heap.limits.node_cap = Some(heap.live_count() + 2);
        assert_eq!(run(&mut heap).completed, 0);
        heap.limits.node_cap = None;
        env::lock_binding(&mut heap, frame, target).unwrap();
        assert_eq!(run(&mut heap).completed, 0);
        env::unlock_binding(&mut heap, frame, target).unwrap();
        assert_eq!(
            env::lookup_in_frame(&heap, frame, target).unwrap().value,
            source
        );
        assert!(env::lookup_in_frame(&heap, frame, counter).is_none());
        let before = heap.allocations_since_gc();
        let progress = run(&mut heap);
        assert_eq!(progress.completed, 1000);
        assert!(progress.interrupt.is_none());
        assert_eq!(heap.allocations_since_gc() - before, 2);
        let bound = |name| env::lookup_in_frame(&heap, frame, name).unwrap().value;
        assert_ne!(bound(target), source);
        assert_eq!(integers(&heap, bound(target)).unwrap(), &indices[..1000]);
        assert_eq!(integers(&heap, bound(counter)).unwrap(), &[1000]);
        assert_eq!(heap.arena.retained_roots.get(retained), Some(source));
        assert!(
            integers(&heap, source)
                .unwrap()
                .iter()
                .all(|&value| value == 0)
        );
    }
}
