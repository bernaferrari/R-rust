//! GNU translateChar/mkChar semantics for the runtime's native locale.
//!
//! The foreign-function interface passes character data through the native
//! encoding. The byte-oriented conversion lattice lives in r-core so the
//! print renderer and the FFI share exactly one implementation: unmarked
//! native strings pass through verbatim, latin1 input uses GNU libiconv's
//! CP1252 supplement, UTF-8 input substitutes per character when the native
//! codeset cannot represent it, and copyback through mkChar(CE_NATIVE) is
//! encoding-neutral even when the bytes happen to be valid UTF-8.

use r_core::intern::{EncMark, InternedStr, SymbolInterner};
use r_core::locale::NativeEncoding;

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
            b"a<80><81><e7>b"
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
