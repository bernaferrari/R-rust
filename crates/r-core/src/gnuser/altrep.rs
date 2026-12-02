//! Built-in GNU serialized ALTREP classes used by named model vectors.

use super::*;
use crate::altrep::{CompactSeq, int_elt, vector_len};
use crate::object::{AltrepLogicalType, NA_INTEGER};
use std::rc::Rc;

fn cell(heap: &Heap, id: ValueId) -> Option<(ValueId, ValueId)> {
    match heap.object(id)? {
        RObject::Pairlist { car, cdr, .. } => Some((*car, *cdr)),
        _ => None,
    }
}

fn symbol<'a>(heap: &Heap, interner: &'a SymbolInterner, id: ValueId) -> Option<&'a str> {
    match heap.object(id)? {
        RObject::Symbol { name, .. } => Some(interner.symbol_name(*name)),
        _ => None,
    }
}

fn compact_sequence(heap: &Heap, state: ValueId) -> Option<RObject> {
    let RObject::Real(values) = heap.object(state)? else {
        return None;
    };
    let &[len, first, step] = values.as_slice() else {
        return None;
    };
    if !(0.0..=f64::from(u32::MAX)).contains(&len)
        || len.fract() != 0.0
        || first != f64::from(first as i32)
        || !matches!(step, -1.0 | 1.0)
    {
        return None;
    }
    let seq = CompactSeq::new(len as usize, first as i32, step as i32)?;
    Some(RObject::Altrep(Rc::new(seq)))
}

fn integer_strings(
    heap: &Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    state: ValueId,
) -> Option<RObject> {
    let (source, options) = cell(heap, state)?;
    // GNU stores the scipen option in the cdr. It only affects real formatting.
    if !matches!(heap.object(options)?, RObject::Integer(opts) if opts.len() == 1) {
        return None;
    }
    let source = heap.object(source)?;
    match source {
        RObject::Integer(_) => {}
        RObject::Altrep(p) if p.logical_type() == AltrepLogicalType::Integer => {}
        _ => return None,
    }
    let len = vector_len(source)?;
    // The string interner retains its entries. Bound cumulative eager expansion
    // before interning anything, including when a tiny file names a long sequence.
    reader.string_expansion_remaining = reader.string_expansion_remaining.checked_sub(len)?;
    let mut strings = Vec::new();
    strings.try_reserve_exact(len).ok()?;
    for i in 0..len {
        let value = int_elt(source, i)?;
        strings.push(if value == NA_INTEGER {
            interner.intern_string("\\0NA")
        } else {
            interner.intern_string(&value.to_string())
        });
    }
    Some(RObject::String(strings))
}

pub(super) fn read(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    env: ValueId,
    prim: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<ValueId> {
    let info = read_object_item(heap, interner, reader, env, prim)?;
    let (class, tail) = cell(heap, info)?;
    let (package, tail) = cell(heap, tail)?;
    let (kind, end) = cell(heap, tail)?;
    if end != ValueId::NIL || symbol(heap, interner, package)? != "base" {
        return None;
    }
    let RObject::Integer(kind) = heap.object(kind)? else {
        return None;
    };
    let compact = match (symbol(heap, interner, class)?, kind.as_slice()) {
        ("compact_intseq", [13]) => true,
        ("deferred_string", [16]) => false,
        _ => return None,
    };
    let state = read_object_item(heap, interner, reader, env, prim)?;
    let attrib = read_attrib(heap, interner, reader, env, prim)?;
    let body = if compact {
        compact_sequence(heap, state)?
    } else {
        integer_strings(heap, interner, reader, state)?
    };
    let value = heap.alloc(body);
    heap.get_mut(value)?.attrib = attrib;
    Some(value)
}
