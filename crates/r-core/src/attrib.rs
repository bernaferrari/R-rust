//! Attribute-chain access exactly as GNU's attrib.c semantics — the
//! pairlist-walking lookup and the class helpers every downstream
//! consumer (printing, dispatch, coercion) shares.

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

pub fn get_attrib(
    heap: &Heap,
    interner: &SymbolInterner,
    obj: ValueId,
    attr_name: &str,
) -> Option<ValueId> {
    let mut cursor = heap.get(obj)?.attrib;
    let cached = interner.cached_symbol(attr_name);
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while cursor != ValueId::NIL {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag)
                    && match cached {
                        Some(target) => *name == target,
                        None => interner.symbol_name(*name) == attr_name,
                    }
                {
                    return Some(*car);
                }
                cursor = *cdr;
                if cycle.step_is_cycle(cursor) {
                    break;
                }
            }
            _ => return None,
        }
    }
    None
}

/// All slots of a class — own first, then the contains chain exactly as
/// GNU's slot ordering (deduplicated so completed class definitions never
/// emit duplicate slots).
pub fn s4_all_slots(heap: &Heap, class: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut current = Some(class.to_string());
    let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
    while let Some(name) = current {
        if !visited.insert(name.clone()) {
            break;
        }
        match heap.eval.s4_classes.get(&name) {
            Some((slots, parent, _validity)) => {
                for (sname, stype) in slots {
                    if seen.insert(sname.clone()) {
                        out.push((sname.clone(), stype.clone()));
                    }
                }
                current = parent.clone();
            }
            None => break,
        }
    }
    out
}

/// Check the size of the attribute chain without expanding the names
/// vector. Used after looking up every attribute a fast path can preserve.
pub fn has_attribute_count(heap: &Heap, value: ValueId, count: usize) -> bool {
    let Some(slot) = heap.get(value) else {
        return false;
    };
    let mut cursor = slot.attrib;
    for _ in 0..count {
        let Some(RObject::Pairlist { cdr, .. }) = heap.object(cursor) else {
            return false;
        };
        cursor = *cdr;
    }
    cursor == ValueId::NIL
}

/// The names attribute as plain strings — slot ordering for the S4
/// deparser exactly as the attribute carries it.
pub fn attrib_names(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    get_attrib(heap, interner, value, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default()
}

/// Read one named attribute off an object's slot attribute chain — the
/// pairlist walk every attribute access shares. Attribute chains are
/// pairlist nodes whose tags are the attribute name symbols.
/// Cross-module attribute access for the deparser — same reading as the
/// internal getter.
pub fn get_attrib_public(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    name: &str,
) -> Option<ValueId> {
    get_attrib(heap, interner, value, name)
}

/// print.rs reaches the same extraction through this crate-visible alias.
pub fn string_vec_pub(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    string_vec(heap, interner, value)
}

pub fn string_vec(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    match heap.object(value) {
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether the object carries the Date class.
pub fn is_date_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "Date"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

/// Whether the object carries the POSIXct class (first of the two-element
/// POSIXct/POSIXt class vector exactly as GNU).
pub fn is_posixct_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "POSIXct"))
            }
            _ => None,
        })
        .unwrap_or(false)
}
