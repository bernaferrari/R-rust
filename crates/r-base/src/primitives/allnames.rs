//! GNU list.c do_allnames. Calls recurse only into argument values
//! (and optionally the operator). Ordinary lists and tags are opaque.
use super::*;
use r_core::heap::DiagnosticCharge;
use r_core::intern::InternedStr;

enum Visit {
    Node(ValueId),
    Args(ValueId),
    Elements(ValueId, usize),
}

// Grow geometrically, admitting the replacement alongside the old buffer.
fn push<T>(
    heap: &mut Heap,
    values: &mut Vec<T>,
    charge: &mut Option<DiagnosticCharge>,
    value: T,
) -> Result<(), EvalError> {
    if values.len() == values.capacity() {
        let cap = values.capacity().saturating_mul(2).max(4);
        heap.check_allocation(cap, size_of::<T>())?;
        let mut replacement = Vec::new();
        replacement
            .try_reserve_exact(cap)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        let ticket = heap.reserve_diagnostic(replacement.capacity() * size_of::<T>())?;
        replacement.append(values);
        *values = replacement;
        *charge = Some(ticket);
    }
    values.push(value);
    Ok(())
}

fn max_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> Result<usize, RSignal> {
    // asInteger coerces only the first value, including its warnings.
    let scalar = match heap.object(value) {
        Some(obj @ (RObject::Real(_) | RObject::Altrep(_))) => {
            r_core::altrep::real_elt(obj, 0).map(|x| RObject::Real(vec![x]))
        }
        Some(RObject::Complex(v)) => v.first().map(|&x| RObject::Complex(vec![x])),
        Some(RObject::String(v)) => v.first().map(|&x| RObject::String(vec![x])),
        _ => None,
    };
    let n = if let Some(scalar) = scalar {
        let arg = heap.alloc(scalar);
        let arg = coerce_integer(heap, interner, arg, env)?;
        first_as_integer(heap, arg)
    } else if let Some(RObject::Raw(v)) = heap.object(value) {
        i32::from(v.first().copied().unwrap_or(0))
    } else {
        heap.object(value)
            .and_then(|obj| r_core::altrep::int_elt(obj, 0))
            .unwrap_or(0)
    };
    Ok(if n == -1 {
        i32::MAX as usize
    } else {
        n.max(0) as usize
    })
}

pub(super) fn internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = eval_internal_args(heap, interner, args, env)?;
    let &[expr, functions, max, unique] = operands.as_slice() else {
        let n = operands.len();
        let suffix = if n == 1 { "" } else { "s" };
        return Err(EvalError::Condition(format!(
            "{n} argument{suffix} passed to .Internal(all.names) which requires 4"
        ))
        .into());
    };
    roots.protect(expr);
    roots.protect(unique);
    // Compact providers expose element zero directly. Expand only a
    // nonempty provider that has no scalar accessor.
    for id in [functions, max, unique] {
        if let Some(obj @ RObject::Altrep(provider)) = heap.object(id)
            && !provider.is_empty()
            && r_core::altrep::int_elt(obj, 0).is_none()
            && r_core::altrep::real_elt(obj, 0).is_none()
        {
            materialize_operand(heap, id)?;
        }
    }
    let functions = !matches!(
        scalar_as_logical(heap, interner, functions),
        0 | r_core::object::NA_INTEGER
    );
    let limit = max_names(heap, interner, max, env)?;
    let unique = scalar_as_logical(heap, interner, unique) != 0;
    if limit == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }

    // Symbol ids are dense. One bit per interned symbol avoids quadratic
    // duplicate checks without cloning strings or expression vectors.
    let bytes = if unique {
        interner.symbol_count().div_ceil(8)
    } else {
        0
    };
    let _seen = heap.reserve_diagnostic(bytes)?;
    let mut seen = Vec::new();
    seen.try_reserve_exact(bytes)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    seen.resize(bytes, 0u8);
    let mut work = Vec::new();
    let mut names: Vec<InternedStr> = Vec::new();
    let mut stack_charge = None;
    let mut output_charge = None;
    push(heap, &mut work, &mut stack_charge, Visit::Node(expr))?;
    // Shared subexpressions may expand exponentially even without yielding
    // names. Bound total work as well as the depth of a cyclic graph.
    let mut remaining = 1usize << 24;
    let max_depth = heap.live_object_count();
    while let Some(visit) = work.pop() {
        if remaining == 0 || work.len() > max_depth {
            return Err(EvalError::TypeError("all.names traversal limit exceeded").into());
        }
        remaining -= 1;
        if remaining.is_multiple_of(1024) {
            if heap
                .limits
                .cancellation
                .as_ref()
                .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
            {
                return Err(EvalError::TypeError("operation cancelled").into());
            }
            if heap
                .limits
                .eval_deadline
                .is_some_and(|t| web_time::Instant::now() >= t)
            {
                return Err(EvalError::TypeError("evaluation time limit exceeded").into());
            }
        }
        let mut schedule = |heap: &mut Heap, next| push(heap, &mut work, &mut stack_charge, next);
        match visit {
            Visit::Node(id) => match heap.object(id) {
                Some(&RObject::Symbol { name, .. }) if !interner.symbol_name(name).is_empty() => {
                    if unique {
                        let i = name.0 as usize;
                        let mask = 1 << (i % 8);
                        if seen[i / 8] & mask != 0 {
                            continue;
                        }
                        seen[i / 8] |= mask;
                    }
                    let text = interner.symbol_print_name(name);
                    push(heap, &mut names, &mut output_charge, text)?;
                    if names.len() == limit {
                        break;
                    }
                }
                Some(&RObject::Language { car, cdr, .. }) => {
                    schedule(heap, Visit::Args(cdr))?;
                    if functions {
                        schedule(heap, Visit::Node(car))?;
                    }
                }
                Some(RObject::Expression(_)) => schedule(heap, Visit::Elements(id, 0))?,
                _ => {}
            },
            Visit::Args(id) => {
                if let Some(&RObject::Pairlist { car, cdr, .. }) = heap.object(id) {
                    schedule(heap, Visit::Args(cdr))?;
                    schedule(heap, Visit::Node(car))?;
                }
            }
            Visit::Elements(id, i) => {
                if let Some(RObject::Expression(items)) = heap.object(id)
                    && let Some(&child) = items.get(i)
                {
                    schedule(heap, Visit::Elements(id, i + 1))?;
                    schedule(heap, Visit::Node(child))?;
                }
            }
        }
    }
    drop(output_charge);
    Ok(heap.alloc(RObject::String(names)))
}
