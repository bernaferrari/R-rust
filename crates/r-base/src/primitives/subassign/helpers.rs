use super::super::*;

// A single sparse subscript may request many gigabytes of padding.
// Admit the full output (including names or pairlist cells) before growing
// any temporary Rust vector. Match the ceiling for language replacement
// when the host has not configured a tighter allocation budget.
pub(super) fn grow_replacement<T: Clone>(
    heap: &Heap,
    out: &mut Vec<T>,
    len: usize,
    fill: T,
    companion_bytes: usize,
) -> Result<(), EvalError> {
    if len <= out.len() {
        return Ok(());
    }
    let bytes = size_of::<T>() + companion_bytes;
    heap.check_allocation(len, bytes)?;
    if len > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
        return Err(EvalError::TypeError("allocation is too large"));
    }
    out.try_reserve_exact(len - out.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    out.resize(len, fill);
    Ok(())
}

pub(super) fn pairlist_cells(heap: &Heap, mut cursor: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut cells = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        cells.push((car, tag));
        cursor = cdr;
    }
    cells
}

pub(super) fn symbol_object(heap: &mut Heap, name: r_core::intern::SymId) -> ValueId {
    heap.alloc(RObject::Symbol {
        name,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    })
}

/// GNU's single-bracket list coercion atomizes a zero-argument call when
/// it becomes one replacement element: the inserted value is the call head
/// rather than the one-node language object. This applies across list,
/// pairlist and expression targets; double-bracket replacement deliberately
/// preserves the zero-argument call itself.
pub(super) fn single_bracket_replacement_element(heap: &Heap, value: ValueId) -> ValueId {
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value)
        && *cdr == ValueId::NIL
    {
        return *car;
    }
    value
}

/// GNU converts an atomic vector to a list or expression before writing.
/// Only list conversion retains names. Neither restores dimensions, class
/// or other attributes from the source vector.
pub(super) fn promoted_container(heap: &Heap, source: ValueId, result: ValueId) -> bool {
    matches!(
        heap.object(result),
        Some(RObject::List(_) | RObject::Expression(_))
    ) && matches!(
        heap.object(source),
        Some(
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
                | RObject::Altrep(_)
        )
    )
}

pub(super) fn assignment_type(heap: &Heap, id: ValueId) -> &'static str {
    match heap.object(id) {
        Some(RObject::Primitive(op)) if op.is_special() => "special",
        _ => types::type_name(heap, id),
    }
}

pub(super) fn incompatible_assignment(heap: &Heap, object: ValueId, value: ValueId) -> EvalResult {
    Err(EvalError::Condition(format!(
        "incompatible types (from {} to {}) in subassignment type fix",
        assignment_type(heap, object),
        assignment_type(heap, value)
    ))
    .into())
}
