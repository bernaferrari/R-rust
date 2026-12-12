//! Built-in GNU serialized ALTREP classes used by named model vectors.

use super::*;
use crate::altrep::{CompactSeq, int_elt, vector_len};
use crate::object::{AltrepLogicalType, AltrepProvider, NA_INTEGER};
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

// A compact_realseq has the same three-number state as compact_intseq.
// Keep it lazy on input. A small record must not cause a dense allocation.
#[derive(Debug)]
struct RealSequence(CompactSeq);

impl AltrepProvider for RealSequence {
    fn compact_real_sequence(&self) -> Option<&CompactSeq> {
        Some(&self.0)
    }
    fn len(&self) -> usize {
        self.0.length()
    }
    fn logical_type(&self) -> AltrepLogicalType {
        AltrepLogicalType::Real
    }
    fn elt_real(&self, index: usize) -> Option<f64> {
        self.0.elt_int(index).map(f64::from)
    }
    fn materialize(&self) -> Option<RObject> {
        if self.len() > (1 << 30) / size_of::<f64>() {
            return None;
        }
        let mut values = Vec::new();
        values.try_reserve_exact(self.len()).ok()?;
        for i in 0..self.len() {
            values.push(self.elt_real(i)?);
        }
        Some(RObject::Real(values))
    }
}

fn compact_sequence(heap: &Heap, state: ValueId, real: bool) -> Option<RObject> {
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
    if real {
        Some(RObject::Altrep(Rc::new(RealSequence(seq))))
    } else {
        Some(RObject::Altrep(Rc::new(seq)))
    }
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
            interner.intern_string("\0NA")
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
        ("compact_intseq", [13]) => Some(false),
        ("compact_realseq", [14]) => Some(true),
        ("deferred_string", [16]) => None,
        _ => return None,
    };
    let state = read_object_item(heap, interner, reader, env, prim)?;
    let attrib = read_attrib(heap, interner, reader, env, prim)?;
    let body = if let Some(real) = compact {
        compact_sequence(heap, state, real)?
    } else {
        integer_strings(heap, interner, reader, state)?
    };
    let value = heap.alloc_decoded(body)?;
    heap.get_mut(value)?.attrib = attrib;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_integer_names_obey_the_session_budget() {
        // Pinned GNU R serialize(as.character(3:1), NULL, ascii=TRUE).
        let stream = b"A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n15\ndeferred_string\n2\n1\n262153\n4\nbase\n2\n13\n1\n16\n254\n2\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n767\n2\n13\n1\n13\n254\n14\n3\n3\n3\n-1\n254\n13\n1\n0\n254\n";
        for (budget, allowed) in [(Some(64), false), (None, true)] {
            let mut heap = Heap::new();
            let mut strings = SymbolInterner::new();
            heap.limits.memory_cap_bytes = budget;
            let restored = decode_rds(&mut heap, &mut strings, stream, ValueId::BASE_ENV, &|_| {
                None
            });
            assert_eq!(restored.is_some(), allowed);
            if let Some((value, _)) = restored {
                let Some(RObject::String(names)) = heap.object(value) else {
                    panic!("expected deferred names")
                };
                let names: Vec<_> = names.iter().map(|s| strings.string_text(*s)).collect();
                assert_eq!(names, ["3", "2", "1"]);
            }
        }
    }
}
