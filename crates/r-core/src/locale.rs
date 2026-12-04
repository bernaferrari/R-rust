#![forbid(unsafe_code)]
//! Session locale detection and native character translation for the portable runtime.
//!
//! GNU R initializes its C locale from the process environment at session
//! startup. The pure runtime needs the same answer in data rather than a
//! hard-coded platform assumption: the character-translation lattice cares
//! about LC_CTYPE's codeset, while the reporting primitives expose the
//! locale categories separately.

use crate::intern::EncMark;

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
/// lattice rather than Rust's lossy decoder.
pub(crate) fn decode_utf8_unit_strict(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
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
    if mark == EncMark::Bytes {
        return Err("translating strings with \"bytes\" encoding is not allowed");
    }
    if mark == EncMark::Utf8 && native == NativeEncoding::Utf8
        || mark == EncMark::Latin1 && native == NativeEncoding::Latin1
    {
        return Ok(bytes.to_vec());
    }

    match mark {
        EncMark::Latin1 => {
            let mut out = Vec::with_capacity(bytes.len());
            for &byte in bytes {
                match latin1_input_scalar(byte) {
                    Some(scalar) if encode_native_scalar(native, scalar, &mut out) => {}
                    _ => push_byte_substitution(byte, &mut out),
                }
            }
            Ok(out)
        }
        EncMark::Utf8 => {
            let mut out = Vec::with_capacity(bytes.len());
            let mut pos = 0usize;
            while pos < bytes.len() {
                if let Some((scalar, len)) = decode_utf8_unit_strict(bytes, pos) {
                    if encode_native_scalar(native, scalar, &mut out) {
                        pos += len;
                        continue;
                    }
                    push_unicode_substitution(scalar, &mut out);
                    pos += len;
                } else {
                    push_byte_substitution(bytes[pos], &mut out);
                    pos += 1;
                }
            }
            Ok(out)
        }
        _ => Ok(bytes.to_vec()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The LC_CTYPE locale selected at process startup, following POSIX
/// precedence exactly: nonempty LC_ALL, then LC_CTYPE, then LANG, then C.
#[cfg(not(target_arch = "wasm32"))]
pub fn initial_ctype_locale() -> String {
    non_empty_env("LC_ALL")
        .or_else(|| non_empty_env("LC_CTYPE"))
        .or_else(|| non_empty_env("LANG"))
        .unwrap_or_else(|| "C".to_owned())
}

/// Browser sessions have no host locale; the portable runtime's native
/// encoding contract is UTF-8 there.
#[cfg(target_arch = "wasm32")]
pub fn initial_ctype_locale() -> String {
    "UTF-8".to_owned()
}
