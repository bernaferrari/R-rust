//! Vector resizing primitives (`length<-` and `resize_vector`).

use super::super::*;
use super::attr::remove_attrib;

/// `length<-(x, n)` — resize: truncation drops the tail, extension pads
/// with the type's NA exactly as GNU.
pub fn length_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's internal genericity exactly as length<- arranges: a classed
    // object dispatches `length<-.<class>` when the method resolves — the
    // POSIXlt resizing every component through the method rather
    // than the bare vector resize — unclassed objects and methodless
    // classes falling through to the primitive resize. The strict
    // arguments evaluate once before the probe exactly as GNU's single
    // evaluation arranges.
    if let Some(result) =
        try_method_dispatch_evaluated(heap, interner, "length<-", args, &operands, caller_env)?
    {
        return Ok(result);
    }
    let target = match heap.object(operands[1]) {
        Some(RObject::Real(v)) if !v.is_empty() && !v[0].is_nan() && v[0] >= 0.0 => v[0] as usize,
        Some(RObject::Integer(v))
            if !v.is_empty() && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            v[0] as usize
        }
        _ => return Err(EvalError::Condition("invalid value".to_string()).into()),
    };
    let object = heap
        .object(operands[0])
        .cloned()
        .ok_or(EvalError::TypeError("length target missing"))?;
    let resized = match object {
        RObject::Real(mut v) => {
            v.resize(target, f64::from_bits(r_core::object::NA_REAL_BITS));
            RObject::Real(v)
        }
        RObject::Integer(mut v) => {
            v.resize(target, r_core::object::NA_INTEGER);
            RObject::Integer(v)
        }
        RObject::Logical(mut v) => {
            v.resize(target, r_core::object::NA_INTEGER);
            RObject::Logical(v)
        }
        RObject::String(mut v) => {
            let na = interner.intern_string("\0NA");
            v.resize(target, na);
            RObject::String(v)
        }
        RObject::List(mut v) => {
            v.resize(target, ValueId::NIL);
            RObject::List(v)
        }
        RObject::Expression(mut v) => {
            v.resize(target, ValueId::NIL);
            RObject::Expression(v)
        }
        RObject::Nil => {
            if target == 0 {
                return Ok(ValueId::NIL);
            }
            RObject::List(vec![ValueId::NIL; target])
        }
        RObject::Pairlist { .. } => {
            if target == 0 {
                return Ok(ValueId::NIL);
            }
            let mut cells: Vec<(ValueId, ValueId)> = Vec::with_capacity(target);
            let mut cursor = operands[0];
            while cells.len() < target {
                match pairlist_parts(heap, cursor) {
                    Some((car, next, tag)) => {
                        cells.push((car, tag));
                        if next == ValueId::NIL {
                            break;
                        }
                        cursor = next;
                    }
                    None => break,
                }
            }
            while cells.len() < target {
                cells.push((ValueId::NIL, ValueId::NIL));
            }
            let mut chain = ValueId::NIL;
            for (car, tag) in cells.into_iter().rev() {
                chain = heap.alloc(RObject::Pairlist {
                    car,
                    cdr: chain,
                    tag,
                });
            }
            return Ok(chain);
        }
        RObject::Complex(mut v) => {
            v.resize(
                target,
                r_core::object::RComplex {
                    r: f64::from_bits(r_core::object::NA_REAL_BITS),
                    i: f64::from_bits(r_core::object::NA_REAL_BITS),
                },
            );
            RObject::Complex(v)
        }
        RObject::Raw(mut v) => {
            v.resize(target, 0u8);
            RObject::Raw(v)
        }
        _ => return Err(EvalError::TypeError("length replacement target").into()),
    };
    // GNU drops dim/dimnames on resize; names survive and pad with empty
    // strings when the vector extends.
    let chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let id = heap.alloc(resized);
    if let Some(slot) = heap.get_mut(id) {
        slot.attrib = chain;
    }
    let id = remove_attrib(heap, interner, id, "dim").map_err(RSignal::from)?;
    let id = remove_attrib(heap, interner, id, "dimnames").map_err(RSignal::from)?;
    if let Some(names_id) = get_attrib(heap, interner, id, "names")
        && let Some(RObject::String(vals)) = heap.object(names_id)
    {
        let mut vals = vals.clone();
        if vals.len() != target {
            let empty = interner.intern_string("");
            vals.resize(target, empty);
            let names_obj = heap.alloc(RObject::String(vals));
            return copy_with_attrib(heap, interner, id, "names", names_obj).map_err(Into::into);
        }
    }
    Ok(id)
}

/// Truncate or recycle a vector to an exact length — GNU's length.out
/// semantics shared by rep and rep_len.
pub fn resize_vector(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target: usize,
) -> Result<ValueId, RSignal> {
    macro_rules! resize {
        ($variant:ident, $empty:expr) => {
            if let Some(RObject::$variant(vals)) = heap.object(value) {
                if vals.len() == target {
                    return Ok(value);
                }
                if vals.is_empty() {
                    return Ok(heap.alloc(RObject::$variant(vec![$empty; target])));
                }
                let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()].clone()).collect();
                return Ok(heap.alloc(RObject::$variant(out)));
            }
        };
    }
    resize!(Integer, r_core::object::NA_INTEGER);
    resize!(Logical, r_core::object::NA_INTEGER);
    resize!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    resize!(String, interner.intern_string("\0NA"));
    resize!(Raw, 0u8);
    resize!(
        Complex,
        r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: f64::from_bits(r_core::object::NA_REAL_BITS)
        }
    );
    if let Some(RObject::List(vals)) = heap.object(value) {
        if vals.len() == target {
            return Ok(value);
        }
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::List(vec![ValueId::NIL; target])));
        }
        let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()]).collect();
        return Ok(heap.alloc(RObject::List(out)));
    }
    if let Some(RObject::Expression(vals)) = heap.object(value) {
        if vals.len() == target {
            return Ok(value);
        }
        if vals.is_empty() {
            return Ok(heap.alloc(RObject::Expression(vec![ValueId::NIL; target])));
        }
        let out: Vec<_> = (0..target).map(|i| vals[i % vals.len()]).collect();
        return Ok(heap.alloc(RObject::Expression(out)));
    }
    Ok(value)
}
