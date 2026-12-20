//! GNU strtrim counts display columns on native bytes, before quoting.
use super::*;
use r_core::intern::{EncMark, InternedStr};
use r_core::locale::{NativeEncoding, decode_utf8_unit_strict, visit_native_bytes};

pub(super) fn malformed(heap: &Heap, suffix: &[u8], limit: usize) -> EvalError {
    const PREFIX: &str = "invalid multibyte string at '";
    let len = suffix
        .utf8_chunks()
        .fold(PREFIX.len() + 1, |len, part| {
            len.saturating_add(part.valid().len())
                .saturating_add(part.invalid().len().saturating_mul(4))
        })
        .min(limit);
    if let Err(err) = heap.check_allocation(len, 1) {
        return err;
    }
    let mut text = String::new();
    if text.try_reserve_exact(len).is_err() {
        return EvalError::TypeError("allocation is too large");
    }
    text.push_str(PREFIX);
    let hex = b"0123456789abcdef";
    for part in suffix.utf8_chunks() {
        for ch in part.valid().chars() {
            if text.len() + ch.len_utf8() > limit {
                return EvalError::Condition(text);
            }
            text.push(ch);
        }
        for &b in part.invalid() {
            for byte in [
                b'<',
                hex[usize::from(b >> 4)],
                hex[usize::from(b & 15)],
                b'>',
            ] {
                if text.len() == limit {
                    return EvalError::Condition(text);
                }
                text.push(char::from(byte));
            }
        }
    }
    if text.len() < limit {
        text.push('\'');
    }
    EvalError::Condition(text)
}

fn trim_one(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: InternedStr,
    mut width: usize,
    limit: usize,
) -> Result<InternedStr, EvalError> {
    let input = names.string_bytes(id);
    if input == b"\0NA" {
        return Ok(id);
    }
    let mark = names.enc_mark(id);
    let native = heap.io.native_encoding;
    let mut len = 0usize;
    let mut invalid = false;
    visit_native_bytes(input, mark, native, |chunk| {
        let mut pos = 0;
        while pos < chunk.len() {
            let (scalar, n) = if native == NativeEncoding::Utf8 {
                let Some(unit) = decode_utf8_unit_strict(chunk, pos) else {
                    invalid = true;
                    return false;
                };
                unit
            } else {
                (u32::from(chunk[pos]), 1)
            };
            let Some(ch) = char::from_u32(scalar) else {
                invalid = true;
                return false;
            };
            let columns = r_core::unicode_width::print_columns(ch).unwrap_or(0);
            if columns > width {
                return false;
            }
            width -= columns;
            len = len.saturating_add(n);
            pos += n;
        }
        true
    })
    .map_err(EvalError::TypeError)?;
    if invalid {
        // Translated pieces are valid in the target encoding. Only the
        // original native input can supply a malformed suffix.
        return Err(malformed(heap, &input[len..], limit));
    }
    let result_mark = match (mark, native) {
        (EncMark::Unknown, _) | (_, NativeEncoding::Ascii) => EncMark::Unknown,
        (_, NativeEncoding::Utf8) => EncMark::Utf8,
        (_, NativeEncoding::Latin1) => EncMark::Latin1,
    };
    if mark == result_mark && len == input.len() {
        return Ok(id);
    }
    heap.check_allocation(len, 1)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(result.capacity(), 1)?;
    visit_native_bytes(input, mark, native, |chunk| {
        let take = chunk.len().min(len - result.len());
        result.extend_from_slice(&chunk[..take]);
        result.len() < len
    })
    .map_err(EvalError::TypeError)?;
    names.intern_bytes_marked_checked(heap, &result, result_mark, result.capacity())
}

pub(super) fn internal(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = eval_internal_args(heap, names, args, env)?;
    let &[x, width] = operands.as_slice() else {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to .Internal(strtrim) which requires 2",
            operands.len()
        ))
        .into());
    };
    roots.protect(x);
    roots.protect(width);
    r_core::prim::materialize_operand(heap, x)?;
    r_core::prim::materialize_operand(heap, width)?;
    let Some(RObject::String(input)) = heap.object(x) else {
        return Err(EvalError::TypeError("strtrim() requires a character vector").into());
    };
    let n = input.len();
    if n == 0 {
        return Ok(x);
    }
    let width = if matches!(heap.object(width), Some(RObject::Integer(_))) {
        width
    } else {
        roots.protect(coercion::coerce_integer(heap, names, width, env)?)
    };
    let Some(RObject::Integer(widths)) = heap.object(width) else {
        unreachable!()
    };
    let nw = widths.len();
    if nw == 0 || (nw < n && !n.is_multiple_of(nw)) || widths.iter().any(|&w| w < 0) {
        return Err(EvalError::TypeError("invalid 'width' argument").into());
    }
    let limit = lookup_option(heap, names, "warning.length")
        .and_then(|v| match heap.object(v) {
            Some(RObject::Integer(v)) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(1000)
        .clamp(100, 8170) as usize
        - 1;
    heap.check_allocation(n, size_of::<InternedStr>())?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let shape = heap.reserve_diagnostic(output.capacity() * size_of::<InternedStr>())?;
    for i in 0..n {
        let Some(RObject::String(input)) = heap.object(x) else {
            unreachable!()
        };
        let Some(RObject::Integer(widths)) = heap.object(width) else {
            unreachable!()
        };
        let id = input[i];
        let width = widths[i % nw] as usize;
        output.push(trim_one(heap, names, id, width, limit)?);
    }
    drop(shape);
    let answer = heap.alloc(RObject::String(output));
    coercion::copy_shallow_attributes(heap, x, answer);
    Ok(answer)
}
