//! Built-in GNU serialized ALTREP classes used by named model vectors.

use super::*;
use crate::altrep::{CompactSeq, int_elt, real_elt, vector_len};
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

fn deferred_strings(
    heap: &Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    state: ValueId,
) -> Option<RObject> {
    let (source, options) = cell(heap, state)?;
    let RObject::Integer(opts) = heap.object(options)? else {
        return None;
    };
    let &[scipen] = opts.as_slice() else {
        return None;
    };
    let decimal = match crate::attrib::get_attrib(heap, interner, options, "OutDec") {
        None => '.',
        Some(id) => {
            let RObject::String(values) = heap.object(id)? else {
                return None;
            };
            let &[separator] = values.as_slice() else {
                return None;
            };
            let mut chars = interner.string_text(separator).chars();
            let ch = chars.next()?;
            if chars.next().is_some() || ch == '\0' {
                return None;
            }
            ch
        }
    };
    let source = heap.object(source)?;
    let real = match source {
        RObject::Integer(_) => false,
        RObject::Real(_) => true,
        RObject::Altrep(p) => match p.logical_type() {
            AltrepLogicalType::Integer => false,
            AltrepLogicalType::Real => true,
            _ => return None,
        },
        _ => return None,
    };
    let len = vector_len(source)?;
    // The stream budget is in 64-byte units. Reserve a unit per element
    // before expanding a sequence, then account for unusually long fixed
    // decimal strings before interning them.
    reader.string_expansion_remaining = reader.string_expansion_remaining.checked_sub(len)?;
    let mut bytes = reader.pending_bytes.checked_add(len.checked_mul(64)?)?;
    heap.check_allocation(bytes, 1).ok()?;
    let mut strings = Vec::new();
    strings.try_reserve_exact(len).ok()?;
    for i in 0..len {
        if i % 1024 == 0 {
            heap.check_numerical_limits().ok()?;
        }
        let text = if real {
            let value = real_elt(source, i)?;
            if crate::object::is_na_real(value) {
                None
            } else {
                let mut text = crate::print::format_real_scalar_with_scipen(value, 15, scipen);
                if decimal != '.' {
                    text = text.replace('.', &decimal.to_string());
                }
                Some(text)
            }
        } else {
            let value = int_elt(source, i)?;
            (value != NA_INTEGER).then(|| value.to_string())
        };
        let text = text.as_deref().unwrap_or("\0NA");
        let extra = text.len().saturating_sub(16).div_ceil(64);
        if extra != 0 {
            reader.string_expansion_remaining =
                reader.string_expansion_remaining.checked_sub(extra)?;
            bytes = bytes.checked_add(extra.checked_mul(64)?)?;
            heap.check_allocation(bytes, 1).ok()?;
        }
        strings.push(interner.intern_string(text));
    }
    Some(RObject::String(strings))
}

/// GNU wrapper_Serialized_state is CONS(vector, c(sortedness, noNA)).
/// Require an inline vector, never an existing reference or restore-hook
/// value. Its fresh slot can then take the outer attributes without a
/// second allocation, even for nested sort wrappers. Metadata is a hint,
/// never authority for a shortcut in subsequent comparisons.
fn wrapper(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    env: ValueId,
    prim: &dyn Fn(&str) -> Option<PrimitiveId>,
    kind: u32,
) -> Option<ValueId> {
    if reader.in_int()? as u32 != LISTSXP {
        return None;
    }
    let flags = reader.in_int()? as u32;
    let source_type = unpack_flags(flags).0;
    if source_type != kind && source_type != ALTREP_SXP {
        return None;
    }
    let Item::Object(value) = read_item_with_flags(heap, interner, reader, env, prim, flags)?
    else {
        return None;
    };
    let actual = match heap.object(value)? {
        RObject::Altrep(provider) => match provider.logical_type() {
            AltrepLogicalType::Integer => INTSXP,
            AltrepLogicalType::Real => REALSXP,
            _ => return None,
        },
        body => gnu_typeof_value(Some(body)),
    };
    if actual != kind {
        return None;
    }
    let metadata = read_object_item(heap, interner, reader, env, prim)?;
    if !matches!(heap.object(metadata)?, RObject::Integer(v) if v.len() == 2) {
        return None;
    }
    Some(value)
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
    let &[kind] = kind.as_slice() else {
        return None;
    };
    let kind = u32::try_from(kind).ok()?;
    let value = match (symbol(heap, interner, class)?, kind) {
        ("compact_intseq", INTSXP) | ("compact_realseq", REALSXP) => {
            let state = read_object_item(heap, interner, reader, env, prim)?;
            let body = compact_sequence(heap, state, kind == REALSXP)?;
            heap.alloc_decoded(body)?
        }
        ("deferred_string", STRSXP) => {
            let state = read_object_item(heap, interner, reader, env, prim)?;
            let body = deferred_strings(heap, interner, reader, state)?;
            heap.alloc_decoded(body)?
        }
        ("wrap_integer", INTSXP)
        | ("wrap_real", REALSXP)
        | ("wrap_logical", LGLSXP)
        | ("wrap_complex", CPLXSXP)
        | ("wrap_raw", RAWSXP)
        | ("wrap_string", STRSXP)
        | ("wrap_list", VECSXP) => wrapper(heap, interner, reader, env, prim, kind)?,
        _ => return None,
    };
    let attrib = read_attrib(heap, interner, reader, env, prim)?;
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

    #[test]
    fn sort_wrappers_require_matching_inline_data_and_metadata() {
        // Pinned GNU R serialize(sort(6:1), NULL, ascii=TRUE).
        let stream = "A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n12\nwrap_integer\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n2\n13\n6\n1\n2\n3\n4\n5\n6\n13\n2\n1\n1\n254\n";
        let read = |wire: &str| {
            let mut heap = Heap::new();
            let mut strings = SymbolInterner::new();
            decode_rds(
                &mut heap,
                &mut strings,
                wire.as_bytes(),
                ValueId::BASE_ENV,
                &|_| None,
            )
        };
        assert!(read(stream).is_some());
        for invalid in [
            stream.replace("wrap_integer", "wrap_logical"),
            stream.replace("2\n13\n6\n", "2\n14\n6\n"),
            stream.replace("2\n13\n6\n", "2\n511\n6\n"),
            stream.replace("13\n2\n1\n1\n254", "13\n1\n1\n254"),
        ] {
            assert!(read(&invalid).is_none());
        }
    }

    #[test]
    fn deferred_real_sequence_is_admitted_before_string_expansion() {
        let wire = b"A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n15\ndeferred_string\n2\n1\n262153\n4\nbase\n2\n13\n1\n16\n254\n2\n238\n2\n1\n262153\n15\ncompact_realseq\n2\n767\n2\n13\n1\n14\n254\n14\n3\n10000\n1\n1\n254\n13\n1\n0\n254\n";
        let mut heap = Heap::new();
        let mut strings = SymbolInterner::new();
        heap.limits.memory_cap_bytes = Some(4096);
        assert!(decode_rds(&mut heap, &mut strings, wire, ValueId::BASE_ENV, &|_| None).is_none());
        assert!(strings.string_count() < 100);
    }
}
