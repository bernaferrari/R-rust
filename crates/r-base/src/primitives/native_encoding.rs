//! GNU translateChar/mkChar semantics for the runtime's native locale.
//!
//! The foreign-function interface passes character data through the native
//! encoding. The byte-oriented conversion lattice lives in r-core so the
//! print renderer and the FFI share exactly one implementation: unmarked
//! native strings pass through verbatim, latin1 input uses GNU libiconv's
//! CP1252 supplement, UTF-8 input substitutes per character when the native
//! codeset cannot represent it, and copyback through mkChar(CE_NATIVE) is
//! encoding-neutral even when the bytes happen to be valid UTF-8.

use super::{EvalError, EvalResult, Heap, RObject, ValueId, coercion};
use r_core::intern::{EncMark, InternedStr, SymbolInterner};
use r_core::locale::{NativeEncoding, visit_native_bytes};

/// GNU `translateChar` for one CHARSXP payload, shared with the print
/// lattice exactly as the single conversion arrangement arranges.
pub(crate) fn translate_char_to_native(
    bytes: &[u8],
    mark: EncMark,
    native: NativeEncoding,
) -> Result<Vec<u8>, &'static str> {
    r_core::locale::translate_char_to_native(bytes, mark, native)
}

/// GNU `mkChar(..., CE_NATIVE)`: non-ASCII bytes do not acquire a UTF-8
/// mark merely because they happen to be valid UTF-8 in this process.
pub(crate) fn intern_native_copyback(interner: &mut SymbolInterner, bytes: &[u8]) -> InternedStr {
    interner.intern_bytes_marked(bytes, EncMark::Unknown)
}

/// Visit translated bytes without building an intermediate string. The
/// caller can count and copy a byte prefix, including a partial UTF-8 unit.
pub(super) fn visit_translation(
    bytes: &[u8],
    mark: EncMark,
    native: NativeEncoding,
    target: NativeEncoding,
    emit: &mut dyn FnMut(&[u8]),
) -> Result<(), EvalError> {
    let source = match (mark, native) {
        (EncMark::Unknown, NativeEncoding::Utf8) => EncMark::Utf8,
        (EncMark::Unknown, NativeEncoding::Latin1) => EncMark::Latin1,
        _ => mark,
    };
    if source == EncMark::Unknown && target == NativeEncoding::Utf8 {
        // Native C-locale input cannot combine adjacent non-ASCII
        // bytes into a single character, even a valid UTF-8 pair.
        const HEX: &[u8] = b"0123456789abcdef";
        for &byte in bytes {
            if byte.is_ascii() {
                emit(&[byte]);
            } else {
                emit(&[
                    b'<',
                    HEX[(byte >> 4) as usize],
                    HEX[(byte & 15) as usize],
                    b'>',
                ]);
            }
        }
        Ok(())
    } else {
        visit_native_bytes(bytes, source, target, |piece| {
            emit(piece);
            true
        })
        .map_err(EvalError::TypeError)
    }
}

/// GNU util.c do_enc2: in a UTF-8 locale both entry points mark native
/// text as UTF-8. A "bytes" string is opaque even if it decodes cleanly.
pub(super) fn convert(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    x: ValueId,
    utf8: bool,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(x);
    let Some(RObject::String(input)) = heap.object(x) else {
        return Err(EvalError::TypeError("argument is not a character vector").into());
    };
    let native = heap.io.native_encoding;
    let target = if utf8 { NativeEncoding::Utf8 } else { native };
    let needs_conversion = |names: &SymbolInterner, id| {
        let mark = names.enc_mark(id);
        !names.string_bytes(id).is_ascii()
            && mark != EncMark::Bytes
            && match target {
                NativeEncoding::Utf8 => mark != EncMark::Utf8,
                NativeEncoding::Latin1 => mark == EncMark::Utf8,
                NativeEncoding::Ascii => mark != EncMark::Unknown,
            }
    };
    if !input.iter().copied().any(|id| needs_conversion(names, id)) {
        return Ok(x);
    }
    let len = input.len();
    heap.check_allocation(len, size_of::<InternedStr>())?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    output.extend_from_slice(input);
    let shape = heap.reserve_diagnostic(output.capacity() * size_of::<InternedStr>())?;
    let result_mark = match target {
        NativeEncoding::Utf8 => EncMark::Utf8,
        NativeEncoding::Latin1 => EncMark::Latin1,
        NativeEncoding::Ascii => EncMark::Unknown,
    };
    for id in &mut output {
        if !needs_conversion(names, *id) {
            continue;
        }
        let mark = names.enc_mark(*id);
        let bytes = names.string_bytes(*id);
        let visit =
            |emit: &mut dyn FnMut(&[u8])| visit_translation(bytes, mark, native, target, emit);
        let mut size = 0usize;
        visit(&mut |chunk| {
            size = size.saturating_add(chunk.len());
        })?;
        heap.check_allocation(size, 1)?;
        let mut translated = Vec::new();
        translated
            .try_reserve_exact(size)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        visit(&mut |chunk| {
            translated.extend_from_slice(chunk);
        })?;
        *id = names.intern_bytes_marked_checked(
            heap,
            &translated,
            result_mark,
            translated.capacity(),
        )?;
    }
    drop(shape);
    let result = heap.alloc(RObject::String(output));
    coercion::copy_shallow_attributes(heap, x, result);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_translation_uses_cp1252_and_byte_substitution() {
        let input = [0x61, 0x80, 0x81, 0xE7, 0x62];
        assert_eq!(
            translate_char_to_native(&input, EncMark::Latin1, NativeEncoding::Utf8).unwrap(),
            "a€<81>çb".as_bytes()
        );
        assert_eq!(
            translate_char_to_native(&input, EncMark::Latin1, NativeEncoding::Ascii).unwrap(),
            if cfg!(target_os = "macos") {
                // Apple CP1252 substitutes the prefix before undefined 0x81.
                &b"a?<81><e7>b"[..]
            } else {
                &b"a<80><81><e7>b"[..]
            }
        );
    }

    #[test]
    fn utf8_translation_substitutes_scalar_or_offending_byte() {
        let input = b"a\xC3\xA7\xF0\x9F\x98\x80\xC3(b";
        assert_eq!(
            translate_char_to_native(input, EncMark::Utf8, NativeEncoding::Ascii).unwrap(),
            b"a<U+00E7><U+0001F600><c3>(b"
        );
    }
}
