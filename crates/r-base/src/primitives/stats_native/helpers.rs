//! Shared argument-extraction and error helpers for `stats` native adapters.

use super::super::*;

pub(super) fn invalid_input() -> EvalResult {
    Err(EvalError::TypeError("invalid input").into())
}

pub(super) fn invalid_state_argument() -> RSignal {
    EvalError::TypeError("invalid argument type").into()
}

pub(in crate::primitives) fn named_list_element(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    name: &str,
) -> Option<ValueId> {
    let RObject::List(items) = heap.object(value)? else {
        return None;
    };
    let names_value = get_attrib(heap, interner, value, "names")?;
    let RObject::String(names) = heap.object(names_value)? else {
        return None;
    };
    names
        .iter()
        .position(|&candidate| interner.string_text(candidate) == name)
        .and_then(|index| items.get(index).copied())
}

pub(in crate::primitives) fn strict_real_vector(heap: &Heap, value: ValueId) -> Option<Vec<f64>> {
    match heap.object(value) {
        Some(RObject::Real(values)) => Some(values.clone()),
        _ => None,
    }
}

pub(in crate::primitives) fn strict_integer_vector(
    heap: &Heap,
    value: ValueId,
) -> Option<Vec<i32>> {
    match heap.object(value) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        _ => None,
    }
}

pub(in crate::primitives) fn scalar_numeric_value(heap: &Heap, value: ValueId) -> f64 {
    match heap.object(value) {
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(f64::NAN),
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0) as f64,
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) as f64,
        _ => f64::NAN,
    }
}

pub(super) fn scalar_integer_value(heap: &Heap, value: ValueId) -> i64 {
    match heap.object(value) {
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0) as i64,
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(0.0) as i64,
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) as i64,
        _ => 0,
    }
}
