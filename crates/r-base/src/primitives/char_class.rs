#![forbid(unsafe_code)]
//! utils::charClass, corresponding to src/library/utils/src/utils.c.
use super::*;
use r_core::intern::{EncMark, InternedStr};
use r_core::locale::NativeEncoding;
use r_core::object::{AltrepLogicalType, NA_INTEGER};
use r_core::support::wctype::predicate;

fn scalar_text(interner: &SymbolInterner, id: InternedStr) -> &str {
    match interner.string_text(id) {
        "\0NA" => "NA",
        text => text,
    }
}

// Do not format an arbitrarily large class name before truncating. Rvsnprintf
// counts its trailing NUL and discards an incomplete UTF-8 scalar at the cut.
fn invalid_class(heap: &mut Heap, interner: &mut SymbolInterner, id: InternedStr) -> EvalError {
    let limit = lookup_option(heap, interner, "warning.length")
        .and_then(|v| match heap.object(v) {
            Some(RObject::Integer(v)) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(1000)
        .clamp(100, 8170) as usize
        - 1;
    let parts = r_core::diagnostic::bounded_parts(
        [
            "character class \"",
            scalar_text(interner, id),
            "\" is invalid",
        ],
        limit,
    );
    let message = match r_core::diagnostic::checked_message(heap, parts) {
        Ok(text) => text,
        Err(error) => return error,
    };
    // Keep the signal's actual allocation admitted while the errbuf
    // acquires its own copy (or reuses its existing backing).
    let _source = match heap.reserve_diagnostic(message.capacity()) {
        Ok(charge) => charge,
        Err(error) => return error,
    };
    if let Err(error) = heap.retain_error_message(message.as_bytes()) {
        return error;
    }
    EvalError::Condition(message)
}

fn buffer<T>(heap: &Heap, count: usize) -> Result<Vec<T>, EvalError> {
    heap.check_allocation(count, size_of::<T>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok(out)
}

fn string_classes(
    heap: &Heap,
    interner: &SymbolInterner,
    id: InternedStr,
    test: fn(char) -> bool,
) -> Result<Vec<i32>, EvalError> {
    let bytes = match interner.string_bytes(id) {
        b"\0NA" => b"NA".as_slice(),
        bytes => bytes,
    };
    if !bytes.is_ascii() {
        match interner.enc_mark(id) {
            EncMark::Bytes => {
                return Err(EvalError::TypeError(
                    "translating strings with \"bytes\" encoding is not allowed",
                ));
            }
            EncMark::Utf8 => (),
            EncMark::Unknown if heap.io.native_encoding == NativeEncoding::Utf8 => (),
            _ => {
                return Err(EvalError::TypeError(
                    "argument 'x' must be UTF-8 encoded (including ASCII)",
                ));
            }
        }
    }
    // wtransChar substitutes each malformed UTF-8 byte as <xx>.
    let mut len = 0usize;
    for chunk in bytes.utf8_chunks() {
        len = len
            .saturating_add(chunk.valid().chars().count())
            .saturating_add(4 * chunk.invalid().len());
    }
    let mut out = buffer(heap, len)?;
    let classify = |ch| i32::from(test(ch));
    for chunk in bytes.utf8_chunks() {
        out.extend(chunk.valid().chars().map(classify));
        for &byte in chunk.invalid() {
            const HEX: &[u8] = b"0123456789abcdef";
            let digits = [
                b'<',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 15)],
                b'>',
            ];
            out.extend(digits.into_iter().map(char::from).map(classify));
        }
    }
    Ok(out)
}

fn pairlist_items(heap: &Heap, value: ValueId) -> Result<Vec<ValueId>, EvalError> {
    let mut len = 0;
    let mut cursor = value;
    while let Some(RObject::Pairlist { cdr, .. }) = heap.object(cursor) {
        len += 1;
        if len > heap.live_count() {
            return Err(EvalError::TypeError("invalid pairlist"));
        }
        cursor = *cdr;
    }
    let mut items = buffer(heap, len)?;
    cursor = value;
    while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
        items.push(*car);
        cursor = *cdr;
    }
    Ok(items)
}

pub(super) fn classify(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    input: ValueId,
    class: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let class_id = match heap.object(class) {
        Some(RObject::String(names)) if names.len() == 1 => names[0],
        _ => {
            let message = "argument 'class' must be a character string";
            heap.retain_error_message(message.as_bytes())?;
            return Err(EvalError::TypeError(message).into());
        }
    };
    let Some(test) = predicate(scalar_text(interner, class_id)) else {
        return Err(invalid_class(heap, interner, class_id).into());
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(input);
    let source = match heap.object(input) {
        Some(RObject::String(ids)) => {
            if ids.len() != 1 {
                let message = "argument 'x' must be a length-1 character vector";
                heap.retain_error_message(message.as_bytes())?;
                return Err(EvalError::TypeError(message).into());
            }
            let out = string_classes(heap, interner, ids[0], test)?;
            return Ok(heap.alloc(RObject::Logical(out)));
        }
        None | Some(RObject::Nil) => return Ok(heap.alloc(RObject::Logical(Vec::new()))),
        Some(RObject::Integer(_) | RObject::Logical(_)) => input,
        Some(RObject::Altrep(p))
            if matches!(
                p.logical_type(),
                AltrepLogicalType::Integer | AltrepLogicalType::Logical
            ) =>
        {
            input
        }
        Some(RObject::Environment { .. }) => {
            return Err(
                EvalError::TypeError("environments cannot be coerced to other types").into(),
            );
        }
        Some(RObject::Symbol { .. } | RObject::Language { .. }) => {
            let kind = types::type_name(heap, input);
            return Err(EvalError::Condition(format!(
                "'{kind}' object cannot be coerced to type 'integer'"
            ))
            .into());
        }
        Some(RObject::Pairlist { .. }) => {
            let items = pairlist_items(heap, input)?;
            let list = heap.alloc(RObject::List(items));
            roots.protect(list);
            coerce_integer(heap, interner, list, caller_env)?
        }
        Some(body) => {
            let Some(count) = r_core::altrep::vector_len(body) else {
                let kind = types::type_name(heap, input);
                return Err(EvalError::Condition(format!(
                    "cannot coerce type '{kind}' to vector of type 'integer'"
                ))
                .into());
            };
            if matches!(body, RObject::Altrep(_)) {
                heap.check_allocation(count, size_of::<f64>())?;
                r_core::prim::materialize_operand(heap, input)?;
            }
            heap.check_allocation(count, size_of::<i32>())?;
            coerce_integer(heap, interner, input, caller_env)?
        }
    };
    roots.protect(source);
    let body = heap
        .object(source)
        .ok_or(EvalError::TypeError("invalid integer vector"))?;
    let len =
        r_core::altrep::vector_len(body).ok_or(EvalError::TypeError("invalid integer vector"))?;
    let mut out = buffer(heap, len)?;
    for i in 0..len {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let n = r_core::altrep::int_elt(body, i)
            .ok_or(EvalError::TypeError("invalid ALTREP representation"))?;
        out.push(if n < 0 {
            NA_INTEGER
        } else {
            i32::from(char::from_u32(n as u32).is_some_and(test))
        });
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    #[test]
    fn charclass_denies_oversized_results_and_error_text_before_allocation() {
        let mut s = Session::try_new().expect("initialize session");
        let mut scalar = |text: &str| {
            s.heap
                .alloc(RObject::String(vec![s.interner.intern_string(text)]))
        };
        let valid = scalar("alpha");
        let invalid = scalar(&"x".repeat(8192));
        let input = scalar(&"á".repeat(512));
        let before = s.heap.payload_bytes();
        s.heap.limits.memory_cap_bytes = Some(before + 16);
        for class in [valid, invalid] {
            let err =
                classify(&mut s.heap, &mut s.interner, input, class, s.global_env).unwrap_err();
            assert!(matches!(
                err,
                RSignal::Error(err)
                    if matches!(err.as_ref(), EvalError::TypeError("memory limit exceeded"))
            ));
            assert_eq!(s.heap.payload_bytes(), before);
        }
        // The signal fits in isolation, but storing its duplicate would
        // exceed the cap. No partial message may be published.
        s.heap.limits.memory_cap_bytes = Some(before + 1000);
        let err = classify(&mut s.heap, &mut s.interner, input, invalid, s.global_env).unwrap_err();
        assert!(matches!(
            err,
            RSignal::Error(err)
                if matches!(err.as_ref(), EvalError::TypeError("memory limit exceeded"))
        ));
        assert!(s.heap.error_message_bytes().is_empty());
        assert_eq!(s.heap.payload_bytes(), before);
        s.heap.limits.memory_cap_bytes = None;
        let result = classify(&mut s.heap, &mut s.interner, input, valid, s.global_env).unwrap();
        assert!(
            matches!(s.heap.object(result),Some(RObject::Logical(v)) if v.as_slice() == [1;512])
        );
    }
}
