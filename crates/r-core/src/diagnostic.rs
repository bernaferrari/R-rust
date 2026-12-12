#![forbid(unsafe_code)]
//! Byte-oriented diagnostic transport helpers — GNU errors.c's projection
//! of error messages into host-visible text.
//!
//! GNU's errbuf is byte-oriented: a condition message may carry bytes that
//! are not valid UTF-8 (the offending input of a conversion diagnostic
//! rides it verbatim). Rust strings crossing the host boundary cannot hold
//! those bytes, so the host projection escapes every invalid byte as a
//! literal `\xNN` sequence exactly as the printing lattice arranges for
//! invalid string fields, while valid UTF-8 spans pass through as text.

use std::fmt::Write;

pub const NOT_CALLABLE: &str = "attempt to apply non-function";
pub const RECURSIVE_FORCING: &str =
    "promise already under evaluation: recursive default argument reference or earlier problems?";

/// Slice borrowed fragments before allocating, just as Rvsnprintf_mbcs would
/// trim the concatenation. If a scalar straddles the cut, no suffix can fit
/// in the bytes freed by dropping the incomplete scalar.
pub fn bounded_parts(mut parts: [&str; 3], mut remaining: usize) -> [&str; 3] {
    for part in &mut parts {
        if part.len() > remaining {
            while !part.is_char_boundary(remaining) {
                remaining -= 1;
            }
            let original = *part;
            *part = &original[..remaining];
        }
        remaining -= part.len();
    }
    parts
}

pub fn unbound_variable(name: &str) -> [&str; 3] {
    bounded_parts(["object '", name, "' not found"], 8191)
}

pub fn unbound_function(name: &str) -> [&str; 3] {
    bounded_parts(["could not find function \"", name, "\""], 8191)
}

pub fn missing_argument(name: &str) -> [&str; 3] {
    if name.is_empty() {
        return ["argument is missing, with no default", "", ""];
    }
    bounded_parts(
        ["argument \"", name, "\" is missing, with no default"],
        8191,
    )
}

pub fn checked_message(
    heap: &crate::heap::Heap,
    parts: [&str; 3],
) -> Result<String, crate::eval::EvalError> {
    let len = parts
        .iter()
        .try_fold(0usize, |sum, part| sum.checked_add(part.len()))
        .ok_or(crate::eval::EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(len, 1)?;
    let mut text = String::new();
    text.try_reserve_exact(len)
        .map_err(|_| crate::eval::EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(text.capacity(), 1)?;
    for part in parts {
        text.push_str(part);
    }
    Ok(text)
}

/// Strict UTF-8 unit decode — the same validation the printing lattice's
/// converter arranges, rejecting overlongs, surrogates, and truncation.
/// Answers the scalar and its byte length, or None when the sequence at
/// `pos` is not one valid unit.
pub fn decode_utf8_unit_strict(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    let b0 = *bytes.get(pos)?;
    if b0 < 0x80 {
        return Some((b0 as u32, 1));
    }
    let (len, min, mut acc) = if (0xC2..0xE0).contains(&b0) {
        (2usize, 0x80u32, (b0 & 0x1F) as u32)
    } else if (0xE0..0xF0).contains(&b0) {
        (3, 0x800, (b0 & 0x0F) as u32)
    } else if (0xF0..0xF5).contains(&b0) {
        (4, 0x10000, (b0 & 0x07) as u32)
    } else {
        return None;
    };
    for i in 1..len {
        let cont = *bytes.get(pos + i)?;
        if (cont & 0xC0) != 0x80 {
            return None;
        }
        acc = (acc << 6) | ((cont & 0x3F) as u32);
    }
    if acc < min || (0xD800..0xE000).contains(&acc) || acc > 0x10FFFF {
        return None;
    }
    Some((acc, len))
}

/// The host Unicode projection of byte-oriented diagnostic text: valid
/// UTF-8 units pass through verbatim — newlines and other controls
/// included, since the transport is text rather than a printed string
/// literal — and every byte that does not form a valid unit escapes as a
/// literal `\xNN` lowercase-hex sequence exactly as the printing lattice
/// renders invalid string fields.
pub fn escape_diagnostic_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    write_escaped(bytes, &mut out);
    out
}

/// The raw errbuf and its projection can coexist during evaluator reentry.
/// Count invalid bytes, not invalid chunks: each byte becomes four ASCII bytes.
pub fn checked_escape_diagnostic_bytes(
    heap: &crate::heap::Heap,
    bytes: &[u8],
) -> Result<String, crate::eval::EvalError> {
    let len = bytes.utf8_chunks().fold(bytes.len(), |n, chunk| {
        n.saturating_add(chunk.invalid().len().saturating_mul(3))
    });
    heap.check_allocation(len, 1)?;
    let mut out = String::new();
    out.try_reserve_exact(len)
        .map_err(|_| crate::eval::EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(out.capacity(), 1)?;
    write_escaped(bytes, &mut out);
    debug_assert_eq!(out.len(), len);
    Ok(out)
}

fn write_escaped(bytes: &[u8], out: &mut String) {
    let mut pos = 0;
    while pos < bytes.len() {
        if let Some((scalar, len)) = decode_utf8_unit_strict(bytes, pos) {
            out.push(char::from_u32(scalar).expect("validated UTF-8 scalar"));
            pos += len;
        } else {
            write!(out, "\\x{:02x}", bytes[pos]).expect("write to string");
            pos += 1;
        }
    }
}

/// util.c mbcsTruncateToValid over the UTF-8 locale exactly: a no-op when
/// the tail already decodes, otherwise the length retaining everything
/// before the first invalid or incomplete sequence of the tail scan.
/// UTF-8 is self-synchronizing, so the scan backs up over trailing
/// continuation bytes and decodes forward; invalid bytes in the middle of
/// the string are never the scan's concern and survive verbatim.
pub fn mbcs_truncate_tail_len(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let slen = bytes.len();
    let mut goodlen = slen - 1;
    while goodlen > 0 && (bytes[goodlen] & 0xC0) == 0x80 {
        goodlen -= 1;
    }
    while goodlen < slen {
        match decode_utf8_unit_strict(bytes, goodlen) {
            Some((_, len)) => goodlen += len,
            // mbrtowc answering -1 (invalid) or -2 (incomplete) alike
            // strips everything from the offending position onward.
            None => return goodlen,
        }
    }
    slen
}

/// errors.c Rvsnprintf_mbcs over a `%s` rendering into a buffer of
/// `size`: at most `size - 1` bytes are visible, and mbcsTruncateToValid
/// runs only when the content genuinely overflowed the buffer (the
/// would-be length reaching the size). Content that fits passes verbatim,
/// invalid bytes included.
pub fn vsnprintf_sized_bytes(bytes: &[u8], size: usize) -> Vec<u8> {
    vsnprintf_prefix(bytes, size).to_vec()
}

/// Borrow the same bounded message without allocating a temporary copy.
pub fn vsnprintf_prefix(bytes: &[u8], size: usize) -> &[u8] {
    crate::locale::NativeEncoding::Utf8.printf_prefix(bytes, size)
}

impl crate::locale::NativeEncoding {
    /// Single-byte locales have no incomplete multibyte tail, even when
    /// a diagnostic contains bytes outside the locale's character set.
    pub fn diagnostic_tail(self, bytes: &[u8]) -> &[u8] {
        match self {
            Self::Utf8 => &bytes[..mbcs_truncate_tail_len(bytes)],
            Self::Ascii | Self::Latin1 => bytes,
        }
    }

    /// Only a genuine overflow of the buffer (including NUL) trims the tail.
    pub fn printf_prefix(self, bytes: &[u8], size: usize) -> &[u8] {
        if bytes.len() >= size {
            self.diagnostic_tail(&bytes[..size.saturating_sub(1)])
        } else {
            bytes
        }
    }
}

/// errors.c wd() exactly — the mbstowcs width measure the LONGWARN
/// arrangement consults in a multibyte locale: -1 when the bytes are not
/// valid UTF-8 at all (mbstowcs failure, which poisons the whole measure
/// and thereby never triggers the continuation-line wrap), the wcswidth
/// total when they decode, falling back to the character count when the
/// width measure itself fails on unprintable characters, and the bare
/// character count for empty or very long input.
pub fn gnu_diagnostic_width(bytes: &[u8]) -> i64 {
    let mut pos = 0;
    let mut count: i64 = 0;
    let mut width: i64 = 0;
    let mut unprintable = false;
    while pos < bytes.len() {
        let Some((scalar, len)) = decode_utf8_unit_strict(bytes, pos) else {
            return -1;
        };
        count += 1;
        match crate::unicode_width::print_columns(
            char::from_u32(scalar).expect("validated UTF-8 scalar"),
        ) {
            Some(w) => width += w as i64,
            None => unprintable = true,
        }
        pos += len;
    }
    if count == 0 || count >= 2000 {
        return count;
    }
    if unprintable { count } else { width }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_preserves_valid_and_escapes_invalid() {
        assert_eq!(escape_diagnostic_bytes(b"abc"), "abc");
        assert_eq!(escape_diagnostic_bytes(b"a\xff"), "a\\xff");
        assert_eq!(escape_diagnostic_bytes("aéb".as_bytes()), "aéb");
        assert_eq!(escape_diagnostic_bytes(b"a\xff\nb"), "a\\xff\nb");
        assert_eq!(escape_diagnostic_bytes(b"\xc3\xa9\xff\xc3"), "é\\xff\\xc3");
    }

    #[test]
    fn mbcs_tail_strip_only_touches_invalid_tails() {
        assert_eq!(mbcs_truncate_tail_len(b"abc"), 3);
        assert_eq!(mbcs_truncate_tail_len(b"ab\xff"), 2);
        // Invalid bytes in the middle survive — the scan is tail-only.
        assert_eq!(mbcs_truncate_tail_len(b"\xffab"), 3);
        assert_eq!(mbcs_truncate_tail_len("aé".as_bytes()), 3);
        // An incomplete trailing sequence strips.
        assert_eq!(mbcs_truncate_tail_len(b"ab\xc3"), 2);
    }

    #[test]
    fn vsnprintf_truncates_only_on_overflow() {
        // Fits exactly (len == size - 1): verbatim, invalid bytes included.
        assert_eq!(vsnprintf_sized_bytes(b"ab\xff", 4), b"ab\xff");
        // Overflows: truncated to size - 1, then the invalid tail strips.
        assert_eq!(vsnprintf_sized_bytes(b"ab\xffc", 4), b"ab");
        // Comfortably inside: verbatim.
        assert_eq!(vsnprintf_sized_bytes(b"ab\xff", 10), b"ab\xff");
    }

    #[test]
    fn width_poisoned_by_invalid_bytes() {
        assert_eq!(gnu_diagnostic_width(b"abc"), 3);
        assert_eq!(gnu_diagnostic_width(b"ab\xff"), -1);
        assert_eq!(gnu_diagnostic_width("aé".as_bytes()), 2);
        // Control characters fall back to the character count.
        assert_eq!(gnu_diagnostic_width(b"a\tb"), 3);
    }
}
