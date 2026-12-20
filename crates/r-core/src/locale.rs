#![forbid(unsafe_code)]
//! Session locale detection and native character translation for the portable runtime.
//!
//! GNU R initializes its C locale from the process environment at session
//! startup. The pure runtime needs the same answer in data rather than a
//! hard-coded platform assumption: the character-translation layer cares
//! about LC_CTYPE's codeset, while the reporting primitives expose the
//! locale categories separately.

use crate::intern::EncMark;

pub mod formatting;

/// The native single/multibyte encoding families rport can honor exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeEncoding {
    /// POSIX/C — bytes outside ASCII are not representable in the native encoding.
    Ascii,
    /// ISO-8859-1 single-byte locale.
    Latin1,
    /// UTF-8 multibyte locale. This is the portable/embedder default.
    #[default]
    Utf8,
}

impl NativeEncoding {
    /// The process codeset name used by l10n_info(). GNU libc and Darwin
    /// use different names for the same single-byte locales.
    pub fn codeset(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Latin1 if cfg!(all(target_os = "linux", target_env = "gnu")) => "ISO-8859-1",
            Self::Latin1 => "ISO8859-1",
            Self::Ascii if cfg!(all(target_os = "linux", target_env = "gnu")) => "ANSI_X3.4-1968",
            Self::Ascii => "US-ASCII",
        }
    }

    /// GNU platform.c R_check_locale canonicalizes UTF-8 and Latin-1,
    /// while leaving other POSIX codeset labels intact for R_Serialize.
    pub(crate) fn stream_encoding(self) -> &'static str {
        match self {
            Self::Latin1 if cfg!(windows) => "CP1252",
            Self::Latin1 => "ISO-8859-1",
            Self::Ascii if cfg!(windows) => "ASCII",
            _ => self.codeset(),
        }
    }

    /// Classify one POSIX locale name by its normalized charset suffix.
    /// Unknown or explicitly empty locales conservatively follow POSIX/C;
    /// the UTF-8 spellings cover both `en_US.UTF-8` and macOS's bare `UTF-8`.
    pub fn from_locale(locale: &str) -> Self {
        let normalized = locale
            .chars()
            .map(|ch| ch.to_ascii_lowercase())
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>();
        if normalized.contains("utf8") {
            return Self::Utf8;
        }
        if normalized.contains("iso88591") || normalized.contains("latin1") {
            return Self::Latin1;
        }
        Self::Ascii
    }
}

/// CP1252's C1 supplement exactly as GNU libiconv resolves latin1 input on
/// the pinned macOS oracle. Undefined bytes are conversion errors.
fn cp1252_c1_scalar(byte: u8) -> Option<u32> {
    Some(match byte {
        0x80 => 0x20AC,
        0x82 => 0x201A,
        0x83 => 0x0192,
        0x84 => 0x201E,
        0x85 => 0x2026,
        0x86 => 0x2020,
        0x87 => 0x2021,
        0x88 => 0x02C6,
        0x89 => 0x2030,
        0x8A => 0x0160,
        0x8B => 0x2039,
        0x8C => 0x0152,
        0x8E => 0x017D,
        0x91 => 0x2018,
        0x92 => 0x2019,
        0x93 => 0x201C,
        0x94 => 0x201D,
        0x95 => 0x2022,
        0x96 => 0x2013,
        0x97 => 0x2014,
        0x98 => 0x02DC,
        0x99 => 0x2122,
        0x9A => 0x0161,
        0x9B => 0x203A,
        0x9C => 0x0153,
        0x9E => 0x017E,
        0x9F => 0x0178,
        _ => return None,
    })
}

fn latin1_input_scalar(byte: u8) -> Option<u32> {
    match byte {
        0x80..=0x9F => cp1252_c1_scalar(byte),
        _ => Some(byte as u32),
    }
}

fn push_utf8_scalar(scalar: u32, out: &mut Vec<u8>) {
    if let Some(ch) = char::from_u32(scalar) {
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }
}

/// Strict UTF-8 decode of one scalar: overlongs, surrogates, out-of-range
/// values and truncated sequences are all invalid, matching the conversion
/// routine rather than Rust's lossy decoder.
pub fn decode_utf8_unit_strict(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    let b0 = *bytes.get(pos)?;
    if b0 < 0x80 {
        return Some((b0 as u32, 1));
    }
    let (len, min, mut scalar) = match b0 {
        0xC2..=0xDF => (2, 0x80, (b0 & 0x1F) as u32),
        0xE0..=0xEF => (3, 0x800, (b0 & 0x0F) as u32),
        0xF0..=0xF4 => (4, 0x10000, (b0 & 0x07) as u32),
        _ => return None,
    };
    for offset in 1..len {
        let byte = *bytes.get(pos + offset)?;
        if byte & 0xC0 != 0x80 {
            return None;
        }
        scalar = (scalar << 6) | ((byte & 0x3F) as u32);
    }
    if scalar < min || (0xD800..0xE000).contains(&scalar) || scalar > 0x10FFFF {
        None
    } else {
        Some((scalar, len))
    }
}

fn encode_native_scalar(native: NativeEncoding, scalar: u32, out: &mut Vec<u8>) -> bool {
    match native {
        NativeEncoding::Utf8 => {
            push_utf8_scalar(scalar, out);
            true
        }
        NativeEncoding::Latin1 if scalar <= 0xFF => {
            out.push(scalar as u8);
            true
        }
        NativeEncoding::Ascii if scalar <= 0x7F => {
            out.push(scalar as u8);
            true
        }
        _ => false,
    }
}

fn push_byte_substitution(byte: u8, out: &mut Vec<u8>) {
    out.extend_from_slice(format!("<{byte:02x}>").as_bytes());
}

fn push_unicode_substitution(scalar: u32, out: &mut Vec<u8>) {
    if scalar < 0x10000 {
        out.extend_from_slice(format!("<U+{scalar:04X}>").as_bytes());
    } else {
        out.extend_from_slice(format!("<U+{scalar:08X}>").as_bytes());
    }
}

/// GNU `translateChar` for one CHARSXP payload. Byte-marked input is the
/// only hard error; unmarked native data passes byte-for-byte in every
/// locale, exactly as `needsTranslation` arranges. Input already in the
/// native encoding also passes byte-for-byte — including invalid bytes —
/// because no conversion invocation intervenes.
pub fn translate_char_to_native(
    bytes: &[u8],
    mark: EncMark,
    native: NativeEncoding,
) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::new();
    visit_native_bytes(bytes, mark, native, |chunk| {
        out.extend_from_slice(chunk);
        true
    })?;
    Ok(out)
}

/// Visit native bytes without constructing the whole translation. A native
/// input is borrowed in one piece. Otherwise each piece represents one
/// source character or substitution. Returning false stops at that piece.
pub fn visit_native_bytes(
    bytes: &[u8],
    mark: EncMark,
    native: NativeEncoding,
    mut visit: impl FnMut(&[u8]) -> bool,
) -> Result<(), &'static str> {
    if mark == EncMark::Bytes {
        return Err("translating strings with \"bytes\" encoding is not allowed");
    }
    if mark == EncMark::Unknown
        || mark == EncMark::Utf8 && native == NativeEncoding::Utf8
        || mark == EncMark::Latin1 && native == NativeEncoding::Latin1
    {
        visit(bytes);
        return Ok(());
    }

    let mut piece = Vec::with_capacity(12);
    let mut pos = 0;
    while pos < bytes.len() {
        piece.clear();
        if mark == EncMark::Latin1 {
            let byte = bytes[pos];
            match latin1_input_scalar(byte) {
                Some(scalar) if encode_native_scalar(native, scalar, &mut piece) => {}
                // The pinned Apple CP1252 converter processes up to 32
                // source bytes. An undefined byte in that window leaves
                // the already converted prefix in its fallback form. Keep
                // ASCII pairs intact and replace other code units by '?'.
                Some(scalar)
                    if cfg!(target_os = "macos")
                        && native == NativeEncoding::Ascii
                        && bytes[pos + 1..]
                            .iter()
                            .take(31)
                            .any(|&next| !crate::intern::latin1_byte_is_defined(next)) =>
                {
                    let pair = (scalar as u16).to_le_bytes();
                    if pair.is_ascii() {
                        piece.extend_from_slice(&pair);
                    } else {
                        piece.push(b'?');
                    }
                }
                _ => push_byte_substitution(byte, &mut piece),
            }
            pos += 1;
        } else if let Some((scalar, len)) = decode_utf8_unit_strict(bytes, pos) {
            if !encode_native_scalar(native, scalar, &mut piece) {
                push_unicode_substitution(scalar, &mut piece);
            }
            pos += len;
        } else {
            push_byte_substitution(bytes[pos], &mut piece);
            pos += 1;
        }
        if !visit(&piece) {
            break;
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_locale(category: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    ["LC_ALL", category, "LANG"]
        .into_iter()
        .find_map(|name| lookup(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "C".to_owned())
}

/// The LC_CTYPE locale selected at process startup, following POSIX
/// precedence exactly: nonempty LC_ALL, then LC_CTYPE, then LANG, then C.
/// Reads `std::env::var` as the native host-process startup default fallback.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn initial_ctype_locale() -> String {
    resolve_locale("LC_CTYPE", |name| std::env::var(name).ok())
}

/// Browser and Android sessions use the portable runtime's native
/// encoding contract is UTF-8 there.
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
pub fn initial_ctype_locale() -> String {
    "UTF-8".to_owned()
}

/// The LC_COLLATE locale selected at process startup, following POSIX
/// precedence exactly: nonempty LC_ALL, then LC_COLLATE, then LANG, then C.
/// Reads `std::env::var` as the native host-process startup default fallback.
#[cfg(not(target_arch = "wasm32"))]
pub fn initial_collate_locale() -> String {
    resolve_locale("LC_COLLATE", |name| std::env::var(name).ok())
}

/// Browser sessions have no host locale; mirroring the ctype contract, the
/// portable runtime's collation follows the UTF-8 locale family there.
#[cfg(target_arch = "wasm32")]
pub fn initial_collate_locale() -> String {
    "UTF-8".to_owned()
}

/// True when the named collate locale is the POSIX/C locale — GNU's strcoll
/// there is plain unsigned byte order exactly.
fn collate_locale_is_c(locale: &str) -> bool {
    // This runs inside sort comparisons. Most locales are ruled out by
    // the first alphanumeric byte, without allocating a normalized name.
    let mut bytes = locale
        .bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| b.to_ascii_lowercase());
    match bytes.next() {
        None => true,
        Some(b'c') => bytes.next().is_none(),
        Some(b'p') => bytes.eq(*b"osix"),
        _ => false,
    }
}

/// GNU's alphabetic collation approximation for UTF-8 locale families:
/// letters order alphabetically without regard to case, lowercase winning
/// the tertiary tie before uppercase, while non-letters keep byte order.
/// This is the observable en_US.UTF-8 ordering that places a string "NA"
/// after lowercase letters even though ASCII byte order would place it
/// first. Full UCA weighting (punctuation before digits, for instance) is
/// outside the portable runtime; the pinned corpus exercises ASCII letters.
fn locale_aware_cmp_bytes(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    // Primary level first, over the whole string: case-folded bytes compare
    // lexicographically, a shorter prefix winning exactly as strcoll's
    // primary weights arrange ("NA" precedes "NaN" even though 'A' > 'a').
    let primary = left
        .iter()
        .map(u8::to_ascii_lowercase)
        .cmp(right.iter().map(u8::to_ascii_lowercase));
    if primary != std::cmp::Ordering::Equal {
        return primary;
    }
    // Tertiary level only once the primaries tie: equal-length case-folded
    // strings differ solely by case, lowercase winning before uppercase
    // exactly as the en_US.UTF-8 tertiary weight arranges.
    for (a, b) in left.iter().zip(right.iter()) {
        if a != b {
            return if a.is_ascii_uppercase() {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            };
        }
    }
    std::cmp::Ordering::Equal
}

/// GNU's Scollate ordering for one collate locale: the C/POSIX locale
/// compares unsigned bytes exactly (strcoll degenerates to strcmp there),
/// while UTF-8 locale families follow the alphabetic approximation above.
/// sort(), order(), factor()'s level derivation and the character
/// relational operators all share this comparison in GNU.
pub fn scollate_cmp_bytes(collate_locale: &str, left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    if collate_locale_is_c(collate_locale) {
        left.cmp(right)
    } else {
        locale_aware_cmp_bytes(left, right)
    }
}

/// Text convenience wrapper over `scollate_cmp_bytes`.
pub fn scollate_cmp_text(collate_locale: &str, left: &str, right: &str) -> std::cmp::Ordering {
    scollate_cmp_bytes(collate_locale, left.as_bytes(), right.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::scollate_cmp_text;
    use std::cmp::Ordering;

    const EN_US: &str = "en_US.UTF-8";

    // The expected orders below are what the host's strcoll answers under
    // en_US.UTF-8 (verified with `sort`), which is exactly what GNU R's
    // Scollate delegates to.
    #[test]
    fn utf8_family_orders_by_primary_then_tertiary_level() {
        assert_eq!(scollate_cmp_text(EN_US, "NA", "NaN"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "NaN", "NbN"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "a", "A"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "A", "b"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "ab", "aB"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "aB", "Ab"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "A", "ab"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "apple", "banana"), Ordering::Less);
        assert_eq!(scollate_cmp_text(EN_US, "same", "same"), Ordering::Equal);
    }

    #[test]
    fn c_locale_keeps_unsigned_byte_order() {
        assert_eq!(scollate_cmp_text("C", "A", "a"), Ordering::Less);
        assert_eq!(scollate_cmp_text("C", "NA", "NaN"), Ordering::Less);
        assert_eq!(scollate_cmp_text("POSIX", "a", "A"), Ordering::Greater);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn resolve_locale_obeys_posix_precedence() {
        let lookup = |name: &str| match name {
            "LC_ALL" => Some(String::new()),
            "LC_CTYPE" => Some("en_US.UTF-8".to_owned()),
            "LANG" => Some("C".to_owned()),
            _ => None,
        };
        assert_eq!(super::resolve_locale("LC_CTYPE", lookup), "en_US.UTF-8");
        assert_eq!(super::resolve_locale("LC_COLLATE", lookup), "C");
        assert_eq!(super::resolve_locale("LC_CTYPE", |_| None), "C");
    }
}
