use super::*;
use r_core::intern::EncMark;
use r_core::locale::NativeEncoding;

mod mappings;
mod single_byte;

use single_byte::CodePage;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Codec {
    Utf8,
    Latin1,
    SingleByte(CodePage),
    Ascii,
    /// ASCII with GNU's //TRANSLIT suffix — unconvertible scalars map
    /// through the transliteration table before failing exactly as
    /// libiconv arranges.
    AsciiTranslit,
    AsciiTranslitC,
    Utf16LE,
    Utf16BE,
    Utf32LE,
    Utf32BE,
    Ucs4LE,
    Ucs4BE,
}

/// Normalize an encoding name exactly as GNU's aliases arrange — "UTF8"
/// folding to "UTF-8", the latin1 spellings sharing one codec, the empty
/// string selecting the current session encoding.
fn normalize_codec(name: &str, native: NativeEncoding) -> Option<Codec> {
    let lower: String = name.chars().map(|c| c.to_ascii_lowercase()).collect();
    match lower.as_str() {
        "" => Some(match native {
            NativeEncoding::Ascii => Codec::Ascii,
            NativeEncoding::Latin1 => Codec::Latin1,
            NativeEncoding::Utf8 => Codec::Utf8,
        }),
        "utf-8" | "utf8" => Some(Codec::Utf8),
        "latin1" | "latin-1" | "iso_8859-1" | "iso8859-1" | "iso-8859-1" => Some(Codec::Latin1),
        "ascii" | "us-ascii" | "ansi_x3.4-1968" => Some(Codec::Ascii),
        "ascii//translit" | "us-ascii//translit"
            if cfg!(all(target_os = "linux", target_env = "gnu"))
                && native == NativeEncoding::Ascii =>
        {
            Some(Codec::AsciiTranslitC)
        }
        "ascii//translit" | "us-ascii//translit" => Some(Codec::AsciiTranslit),
        "utf-16le" | "utf16le" | "ucs-2le" => Some(Codec::Utf16LE),
        "utf-16be" | "utf16be" | "ucs-2be" => Some(Codec::Utf16BE),
        "utf-32le" | "utf32le" => Some(Codec::Utf32LE),
        "utf-32be" | "utf32be" => Some(Codec::Utf32BE),
        "ucs-4le" => Some(Codec::Ucs4LE),
        "ucs-4be" => Some(Codec::Ucs4BE),
        _ => CodePage::lookup(&lower).map(Codec::SingleByte),
    }
}

/// Unmarked strings in a version-3 serialization use the declared source
/// encoding. Explicit string marks and native UTF-8 bytes bypass conversion.
pub(super) fn translate_stream_string(heap: &Heap, encoding: &str, bytes: &[u8]) -> Option<String> {
    if encoding.is_empty() || encoding.eq_ignore_ascii_case("UTF-8") {
        return None;
    }
    let codec = normalize_codec(encoding, heap.io.native_encoding)?;
    if !matches!(codec, Codec::Latin1 | Codec::SingleByte(_)) {
        return None;
    }
    let capacity = bytes.len().checked_mul(4)?;
    heap.check_allocation(capacity, 1).ok()?;
    let mut text = String::new();
    text.try_reserve_exact(capacity).ok()?;
    for index in 0..bytes.len() {
        text.push(char::from_u32(decode_unit(codec, bytes, index)?.0)?);
    }
    Some(text)
}

/// GNU's input unit sizes exactly — the substitution loop consumes this
/// many bytes per error round.
fn input_unit_size(codec: Codec) -> usize {
    match codec {
        Codec::Utf16LE | Codec::Utf16BE => 2,
        Codec::Utf32LE | Codec::Utf32BE | Codec::Ucs4LE | Codec::Ucs4BE => 4,
        _ => 1,
    }
}

const EXTENDED_UTF32: bool = cfg!(any(target_os = "macos", target_arch = "wasm32"));

/// Decode one input unit at `pos`, answering the scalar value and the
/// byte count consumed. Invalid or incomplete sequences answer None —
/// the caller's substitution lattice decides how many bytes to skip.
fn decode_unit(codec: Codec, bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    match codec {
        Codec::Utf8 => decode_utf8_unit(bytes, pos),
        Codec::SingleByte(page) => page.decode(*bytes.get(pos)?).map(|c| (c, 1)),
        Codec::Latin1 => bytes.get(pos).map(|b| (*b as u32, 1)),
        Codec::Ascii | Codec::AsciiTranslit | Codec::AsciiTranslitC => match bytes.get(pos) {
            Some(b) if *b < 0x80 => Some((*b as u32, 1)),
            _ => None,
        },
        Codec::Utf16LE | Codec::Utf16BE => {
            let unit = |p: usize| -> Option<u32> {
                let (a, b) = (*bytes.get(p)?, *bytes.get(p + 1)?);
                Some(if codec == Codec::Utf16LE {
                    (a as u32) | ((b as u32) << 8)
                } else {
                    ((a as u32) << 8) | (b as u32)
                })
            };
            let first = unit(pos)?;
            if (0xD800..0xDC00).contains(&first) {
                let second = unit(pos + 2)?;
                if (0xDC00..0xE000).contains(&second) {
                    Some((0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00), 4))
                } else {
                    None
                }
            } else if (0xDC00..0xE000).contains(&first) {
                None
            } else {
                Some((first, 2))
            }
        }
        Codec::Utf32LE | Codec::Utf32BE | Codec::Ucs4LE | Codec::Ucs4BE => {
            let b0 = *bytes.get(pos)? as u32;
            let b1 = *bytes.get(pos + 1)? as u32;
            let b2 = *bytes.get(pos + 2)? as u32;
            let b3 = *bytes.get(pos + 3)? as u32;
            let value = if matches!(codec, Codec::Utf32LE | Codec::Ucs4LE) {
                b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)
            } else {
                (b0 << 24) | (b1 << 16) | (b2 << 8) | b3
            };
            // The pinned glibc converter rejects non-scalars on UTF-32
            // input, even for a UTF-32 destination. Preserve the previous
            // UCS-4 range separately. Browser contracts follow the pinned
            // macOS oracle's extended wire forms, represented as integers.
            let ceiling = match codec {
                Codec::Utf32LE | Codec::Utf32BE
                    if cfg!(all(target_os = "linux", target_env = "gnu")) =>
                {
                    0x10FFFF
                }
                _ if EXTENDED_UTF32 => u32::MAX,
                _ => 0x1FFFFF,
            };
            if (0xD800..0xE000).contains(&value) || value > ceiling {
                None
            } else {
                Some((value, 4))
            }
        }
    }
}

/// The Latin-1 subset of glibc's locale/C-translit.h.in. The C locale
/// uses a question mark when the scalar has no transliteration.
fn c_locale_translit(scalar: u32) -> &'static str {
    match scalar {
        0xA0 => " ",
        0xA9 => "(C)",
        0xAB => "<<",
        0xAD => "-",
        0xAE => "(R)",
        0xB5 => "u",
        0xB8 => ",",
        0xBB => ">>",
        0xBC => " 1/4 ",
        0xBD => " 1/2 ",
        0xBE => " 3/4 ",
        0xC6 => "AE",
        0xD7 => "x",
        0xDF => "ss",
        0xE6 => "ae",
        _ => "?",
    }
}

/// GNU libiconv's latin1-supplement transliteration exactly as the
/// oracle renders it — accent prefixes and all, unmapped scalars
/// failing exactly as the untransliterable lattice arranges.
fn translit_latin1(scalar: u32) -> Option<&'static str> {
    Some(match scalar {
        0xA0 => " ",
        0xA1 => "!",
        0xA2 => "c",
        0xA3 => "lb",
        0xA5 => "yen",
        0xA6 => "|",
        0xA7 => "SS",
        0xA8 => "\"",
        0xA9 => "(c)",
        0xAA => "a",
        0xAB => "<<",
        0xAC => "not",
        0xAD => "-",
        0xAE => "(R)",
        0xB0 => "^0",
        0xB1 => "+/-",
        0xB2 => "^2",
        0xB3 => "^3",
        0xB4 => "'",
        0xB5 => "u",
        0xB6 => "P",
        0xB7 => ".",
        0xB8 => ",",
        0xB9 => "^1",
        0xBA => "o",
        0xBB => ">>",
        0xC0 => "`A",
        0xC1 => "'A",
        0xC2 => "^A",
        0xC3 => "~A",
        0xC4 => "\"A",
        0xC5 => "A",
        0xC6 => "AE",
        0xC7 => "C",
        0xC8 => "`E",
        0xC9 => "'E",
        0xCA => "^E",
        0xCB => "\"E",
        0xCC => "`I",
        0xCD => "'I",
        0xCE => "^I",
        0xCF => "\"I",
        0xD0 => "D",
        0xD1 => "~N",
        0xD2 => "`O",
        0xD3 => "'O",
        0xD4 => "^O",
        0xD5 => "~O",
        0xD6 => "\"O",
        0xD7 => "x",
        0xD8 => "O",
        0xD9 => "`U",
        0xDA => "'U",
        0xDB => "^U",
        0xDC => "\"U",
        0xDD => "'Y",
        0xDE => "Th",
        0xDF => "ss",
        0xE0 => "`a",
        0xE1 => "'a",
        0xE2 => "^a",
        0xE3 => "~a",
        0xE4 => "\"a",
        0xE5 => "a",
        0xE6 => "ae",
        0xE7 => "c",
        0xE8 => "`e",
        0xE9 => "'e",
        0xEA => "^e",
        0xEB => "\"e",
        0xEC => "`i",
        0xED => "'i",
        0xEE => "^i",
        0xEF => "\"i",
        0xF0 => "d",
        0xF1 => "~n",
        0xF2 => "`o",
        0xF3 => "'o",
        0xF4 => "^o",
        0xF5 => "~o",
        0xF6 => "\"o",
        0xF7 => ":",
        0xF8 => "o",
        0xF9 => "`u",
        0xFA => "'u",
        0xFB => "^u",
        0xFC => "\"u",
        0xFD => "'y",
        0xFE => "th",
        0xFF => "\"y",
        _ => return None,
    })
}

/// Strict UTF-8 unit decode — rejecting overlongs, surrogates, and
/// truncation exactly as a validating converter arranges.
fn decode_utf8_unit(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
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

/// Encode one scalar into the output codec. Unconvertible scalars —
/// past ASCII or latin1 ceilings, or past the UTF-16 layout — answer
/// None exactly as iconv's EILSEQ-on-output arranges.
fn encode_unit(codec: Codec, scalar: u32, out: &mut Vec<u8>) -> bool {
    match codec {
        Codec::Utf8 => {
            encode_utf8_wire(scalar, out);
            true
        }
        Codec::SingleByte(page) => {
            let Some(byte) = page.encode(scalar) else {
                return false;
            };
            out.push(byte);
            true
        }
        Codec::Latin1 => {
            if scalar <= 0xFF {
                out.push(scalar as u8);
                true
            } else {
                false
            }
        }
        Codec::Ascii => {
            if scalar <= 0x7F {
                out.push(scalar as u8);
                true
            } else {
                false
            }
        }
        Codec::AsciiTranslit | Codec::AsciiTranslitC => {
            if scalar <= 0x7F {
                out.push(scalar as u8);
                true
            } else if codec == Codec::AsciiTranslitC {
                out.extend_from_slice(c_locale_translit(scalar).as_bytes());
                true
            } else if let Some(mapped) = translit_latin1(scalar) {
                out.extend_from_slice(mapped.as_bytes());
                true
            } else {
                false
            }
        }
        Codec::Utf16LE | Codec::Utf16BE => {
            let push16 = |unit: u16, out: &mut Vec<u8>| {
                if codec == Codec::Utf16LE {
                    out.push((unit & 0xFF) as u8);
                    out.push((unit >> 8) as u8);
                } else {
                    out.push((unit >> 8) as u8);
                    out.push((unit & 0xFF) as u8);
                }
            };
            if scalar < 0x10000 {
                if (0xD800..0xE000).contains(&scalar) {
                    return false;
                }
                push16(scalar as u16, out);
                true
            } else if scalar <= 0x10FFFF {
                let v = scalar - 0x10000;
                push16(0xD800 + ((v >> 10) as u16), out);
                push16(0xDC00 + ((v & 0x3FF) as u16), out);
                true
            } else if EXTENDED_UTF32 {
                // The pinned Apple converter replaces positive out-of-range
                // values and writes the low word for signed-negative input.
                let unit = if scalar > i32::MAX as u32 {
                    scalar as u16
                } else {
                    u16::from(b'?')
                };
                push16(unit, out);
                true
            } else {
                false
            }
        }
        Codec::Utf32LE | Codec::Utf32BE | Codec::Ucs4LE | Codec::Ucs4BE => {
            if matches!(codec, Codec::Utf32LE | Codec::Ucs4LE) {
                out.extend_from_slice(&scalar.to_le_bytes());
            } else {
                out.extend_from_slice(&scalar.to_be_bytes());
            }
            true
        }
    }
}

/// Mechanical UTF-8 encoding — covering the extended range GNU's
/// conversion lattice accepts for UTF-32 input past the Unicode ceiling.
fn encode_utf8_wire(scalar: u32, out: &mut Vec<u8>) {
    if scalar < 0x80 {
        out.push(scalar as u8);
    } else if scalar < 0x800 {
        out.push(0xC0 | (scalar >> 6) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else if scalar < 0x10000 {
        out.push(0xE0 | (scalar >> 12) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else if scalar <= 0x1FFFFF {
        out.push(0xF0 | (scalar >> 18) as u8);
        out.push(0x80 | ((scalar >> 12) & 0x3F) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else if scalar <= i32::MAX as u32 {
        // Historical five- and six-byte forms from UTF-32 input only.
        let (lead, count) = if scalar < 0x4000000 {
            (0xF8, 4)
        } else {
            (0xFC, 5)
        };
        out.push(lead | (scalar >> (6 * count)) as u8);
        for shift in (0..count).rev() {
            out.push(0x80 | ((scalar >> (6 * shift)) & 0x3F) as u8);
        }
    } else {
        out.push(b'?');
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubMode {
    /// sub = NA — conversion failure answers NA for the whole element.
    None,
    /// sub = "" or a literal string — written per input byte consumed.
    Literal,
    /// sub = "byte" — `<xx>` lowercase hex per input byte.
    Byte,
    /// sub = "Unicode" — `<U+XXXX>` per character, UTF-8 input only.
    Unicode,
    /// sub = "c99" — `\uxxxx`/`\Uxxxxxxxx` per character, UTF-8 input only.
    C99,
}

fn reserve_shape<T>(heap: &Heap, values: &mut Vec<T>, len: usize) -> Result<usize, EvalError> {
    heap.check_allocation(len, size_of::<T>())?;
    values
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(values.capacity(), size_of::<T>())?;
    Ok(values.capacity() * size_of::<T>())
}

struct Conversion<'a> {
    from: Codec,
    to: Codec,
    sub: SubMode,
    sub_text: &'a [u8],
}

impl Conversion<'_> {
    /// Count and write using the same substitution rules. A late unconverted
    /// unit with sub=NA discards the whole prefix, so admit only a successful
    /// conversion. The final list or character vector is still live off-heap.
    fn element(
        &self,
        heap: &Heap,
        shape_bytes: usize,
        input: &[u8],
        scratch: &mut Vec<u8>,
    ) -> Result<Option<Vec<u8>>, EvalError> {
        let mut len = 0usize;
        if !self.emit(input, scratch, |bytes| {
            len = len.saturating_add(bytes.len())
        }) {
            return Ok(None);
        }
        heap.check_allocation(shape_bytes.saturating_add(len), 1)?;
        let mut out = Vec::new();
        out.try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(shape_bytes.saturating_add(out.capacity()), 1)?;
        self.emit(input, scratch, |bytes| out.extend_from_slice(bytes));
        debug_assert_eq!(out.len(), len);
        Ok(Some(out))
    }

    fn emit(&self, input: &[u8], scratch: &mut Vec<u8>, mut emit: impl FnMut(&[u8])) -> bool {
        use std::io::Write as _;
        let Self {
            from,
            to,
            sub,
            sub_text,
        } = *self;
        let mut pos = 0usize;
        let unit = input_unit_size(from);
        let from_is_utf8 = from == Codec::Utf8;
        while pos < input.len() {
            scratch.clear();
            if let Some((scalar, width)) = decode_unit(from, input, pos)
                && encode_unit(to, scalar, scratch)
            {
                emit(scratch);
                pos += width;
                continue;
            }
            // Conversion failure — GNU's substitution lattice exactly.
            match sub {
                SubMode::None => return false,
                SubMode::Unicode | SubMode::C99 if from_is_utf8 => {
                    // Per-character substitution: decode the valid input
                    // character the output codec refused.
                    if let Some((scalar, clen)) = decode_utf8_unit(input, pos) {
                        if sub == SubMode::Unicode {
                            write!(scratch, "<U+{scalar:04X}>")
                        } else if scalar < 65536 {
                            write!(scratch, "\\u{scalar:04x}")
                        } else {
                            write!(scratch, "\\U{scalar:08x}")
                        }
                        .expect("writing to a Vec is infallible");
                        emit(scratch);
                        pos += clen;
                    } else {
                        // Invalid input where a character was expected — the
                        // byte loop's granularity exactly, emitting nothing.
                        pos += 1;
                    }
                }
                SubMode::Byte => {
                    for _ in 0..unit {
                        if pos >= input.len() {
                            break;
                        }
                        let byte = input[pos];
                        let hex = b"0123456789abcdef";
                        emit(&[
                            b'<',
                            hex[usize::from(byte >> 4)],
                            hex[usize::from(byte & 15)],
                            b'>',
                        ]);
                        pos += 1;
                    }
                }
                _ => {
                    // Literal substitution written per input byte exactly as
                    // GNU's loop arranges — "" dropping the bytes entirely.
                    for _ in 0..unit {
                        if pos >= input.len() {
                            break;
                        }
                        emit(sub_text);
                        pos += 1;
                    }
                }
            }
        }
        true
    }
}

/// GNU's EncodeString escaping exactly as the embedded-NUL diagnostic
/// renders it — latin1-marked content translating to UTF-8 with the
/// C-string truncation at the first NUL, other content scanning bytes
/// with valid UTF-8 sequences passing literally and the escape lattice
/// covering the rest.
pub(crate) fn encode_string_for_nul_diagnostic(bytes: &[u8], latin1_marked: bool) -> String {
    let owned;
    let scan: &[u8] = if latin1_marked {
        // The latin1 translation treats the content as a C string —
        // everything past the first NUL never reaches the diagnostic.
        let prefix_len = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        owned = r_core::intern::latin1_bytes_text(&bytes[..prefix_len]).into_bytes();
        &owned
    } else {
        bytes
    };
    let mut out = String::new();
    let mut pos = 0usize;
    while pos < scan.len() {
        let b = scan[pos];
        if b >= 0x80 {
            if let Some((scalar, len)) = decode_utf8_unit(scan, pos)
                && len >= 2
                && scalar >= 0x80
            {
                out.push_str(std::str::from_utf8(&scan[pos..pos + len]).unwrap_or(""));
                pos += len;
                continue;
            }
            out.push_str(&format!("\\x{:02x}", b));
            pos += 1;
            continue;
        }
        match b {
            0 => out.push_str("\\0"),
            7 => out.push_str("\\a"),
            8 => out.push_str("\\b"),
            9 => out.push_str("\\t"),
            10 => out.push_str("\\n"),
            11 => out.push_str("\\v"),
            12 => out.push_str("\\f"),
            13 => out.push_str("\\r"),
            b'\\' => out.push_str("\\\\"),
            32..=126 => out.push(b as char),
            _ => out.push_str(&format!("\\{:03o}", b)),
        }
        pos += 1;
    }
    out
}

/// The primitive's argument exactly as GNU's do_iconv validates and
/// converts it.
pub(super) fn iconv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    let arity = raw.len();
    let operands = eval_args(heap, interner, args, caller_env, arity)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("invalid 'x' argument").into());
    }
    let x = operands[0];

    // GNU's iconvlist path — NULL x lists the portable codec catalog.
    if x == ValueId::NIL {
        let catalog = [
            "ASCII",
            "US-ASCII",
            "UTF-8",
            "UTF-16LE",
            "UTF-16BE",
            "UTF-32LE",
            "UTF-32BE",
            "ISO-8859-1",
            "latin1",
        ];
        let mut names: Vec<_> = catalog
            .iter()
            .map(|name| interner.intern_string(name))
            .collect();
        for (name, _) in mappings::MAPPINGS {
            names.push(interner.intern_string(name));
            if let Some(number) = name.strip_prefix("CP") {
                names.push(interner.intern_string(&format!("WINDOWS-{number}")));
            }
        }
        return Ok(heap.alloc(RObject::String(names)));
    }

    let scalar_string =
        |heap: &Heap, v: ValueId, name: &str| -> Result<r_core::intern::InternedStr, RSignal> {
            match heap.object(v) {
                Some(RObject::String(vals)) if vals.len() == 1 => Ok(vals[0]),
                _ => Err(EvalError::Condition(format!("invalid '{}' argument", name)).into()),
            }
        };
    if operands.len() < 6 {
        return Err(EvalError::TypeError("iconv requires six arguments").into());
    }
    let from_id = scalar_string(heap, operands[1], "from")?;
    let to_id = scalar_string(heap, operands[2], "to")?;
    let sub_id = scalar_string(heap, operands[3], "sub")?;
    let mark = logicals_of_value(heap, operands[4])
        .map(|v| v.first().copied().unwrap_or(r_core::object::NA_INTEGER))
        .unwrap_or(r_core::object::NA_INTEGER);
    if mark == r_core::object::NA_INTEGER {
        return Err(EvalError::Condition("invalid 'mark' argument".to_string()).into());
    }
    let to_raw = logicals_of_value(heap, operands[5])
        .map(|v| v.first().copied().unwrap_or(r_core::object::NA_INTEGER))
        .unwrap_or(r_core::object::NA_INTEGER);
    if to_raw == r_core::object::NA_INTEGER {
        return Err(EvalError::Condition("invalid 'toRaw' argument".to_string()).into());
    }
    let mark = mark != 0;
    let to_raw = to_raw != 0;

    let from_text = interner.utf8_text(from_id).to_string();
    let to_text = interner.utf8_text(to_id).to_string();
    // sysutils.c assigns the result mark from the requested spelling.
    // CP1252 and WINDOWS-1252 convert alike but only the former sets CE_LATIN1.
    let result_mark = if !mark {
        EncMark::Unknown
    } else if to_text.eq_ignore_ascii_case("latin1")
        || to_text.eq_ignore_ascii_case("ISO_8859-1")
        || to_text.eq_ignore_ascii_case("CP1252")
        || (to_text.is_empty() && heap.io.native_encoding == NativeEncoding::Latin1)
    {
        EncMark::Latin1
    } else if to_text == "UTF-8"
        || to_text.eq_ignore_ascii_case("UTF8")
        || (to_text.is_empty() && heap.io.native_encoding == NativeEncoding::Utf8)
    {
        EncMark::Utf8
    } else {
        EncMark::Unknown
    };
    let sub_mode = match interner.string_bytes(sub_id) {
        b"\0NA" => SubMode::None,
        b"byte" => SubMode::Byte,
        b"Unicode" => SubMode::Unicode,
        b"c99" => SubMode::C99,
        _ => SubMode::Literal,
    };

    let x_len = match heap.object(x) {
        Some(RObject::String(vals)) => vals.len(),
        Some(RObject::List(items)) => items.len(),
        _ => return Err(EvalError::Condition("'x' must be a character vector".to_string()).into()),
    };

    // The output shape exactly as GNU allocates it — character output
    // duplicating the input's length, raw output a list, the attribute
    // chain shallow-copied onto either.
    let mut out_strings: Vec<r_core::intern::InternedStr> = Vec::new();
    let mut out_list: Vec<ValueId> = Vec::new();
    let shape_bytes = if to_raw {
        reserve_shape(heap, &mut out_list, x_len)?
    } else {
        reserve_shape(heap, &mut out_strings, x_len)?
    };
    // A single buffer for all elements and both passes. The longest
    // individual escape is the ten-byte C99 form.
    let mut scratch = Vec::with_capacity(10);
    let na_string = interner.intern_string("\0NA");

    // Parse the caller's names once but defer errors until a nonmissing
    // element needs conversion. Only explicit 'from' overrides every mark.
    let from = normalize_codec(&from_text, heap.io.native_encoding);
    let to = normalize_codec(&to_text, heap.io.native_encoding);
    for i in 0..x_len {
        let (input, mark_in, raw_input) = match heap.object(x) {
            Some(RObject::List(items)) => {
                let element = items[i];
                match heap.object(element) {
                    Some(RObject::Nil) | None => (None, EncMark::Unknown, ValueId::NIL),
                    Some(RObject::Raw(bytes)) => {
                        (Some(bytes.as_slice()), EncMark::Unknown, element)
                    }
                    _ => {
                        return Err(EvalError::Condition(
                            "'x' must be a character vector or a list of NULL or raw vectors"
                                .to_string(),
                        )
                        .into());
                    }
                }
            }
            Some(RObject::String(values)) => {
                let id = values[i];
                let bytes = interner.string_bytes(id);
                (
                    (bytes != b"\0NA").then_some(bytes),
                    interner.enc_mark(id),
                    ValueId::NIL,
                )
            }
            _ => unreachable!(),
        };
        let Some(input) = input else {
            if to_raw {
                out_list.push(ValueId::NIL);
            } else {
                out_strings.push(na_string);
            }
            continue;
        };
        let (source, source_name) = match (from_text.is_empty(), mark_in) {
            (true, EncMark::Utf8) => (Some(Codec::Utf8), "UTF-8"),
            (true, EncMark::Latin1) => (Some(Codec::Latin1), "latin1"),
            _ => (from, from_text.as_str()),
        };
        let (Some(source), Some(target)) = (source, to) else {
            return Err(EvalError::Condition(format!(
                "unsupported conversion from '{source_name}' to '{to_text}'"
            ))
            .into());
        };
        let conversion = Conversion {
            from: source,
            to: target,
            sub: sub_mode,
            sub_text: interner.string_bytes(sub_id),
        };
        match conversion.element(heap, shape_bytes, input, &mut scratch)? {
            None => {
                if to_raw {
                    // GNU duplicates a raw list before conversion, leaving
                    // failed entries unchanged. Character input starts NULL.
                    out_list.push(raw_input);
                } else {
                    out_strings.push(na_string);
                }
            }
            Some(bytes) => {
                if to_raw {
                    let raw_obj = heap.alloc(RObject::Raw(bytes));
                    out_list.push(raw_obj);
                } else {
                    // GNU's embedded-NUL refusal exactly — character output
                    // can never carry NUL bytes, the diagnostic escaping
                    // the content as EncodeString arranges.
                    if bytes.contains(&0) {
                        let latin1_marked = result_mark == EncMark::Latin1;
                        let escaped = encode_string_for_nul_diagnostic(&bytes, latin1_marked);
                        return Err(EvalError::ByteCondition(
                            format!("embedded nul in string: '{}'", escaped).into_bytes(),
                        )
                        .into());
                    }
                    let id = interner.intern_bytes_marked_checked(
                        heap,
                        &bytes,
                        result_mark,
                        shape_bytes.saturating_add(bytes.capacity()),
                    )?;
                    out_strings.push(id);
                }
            }
        }
    }

    let result = if to_raw {
        heap.alloc(RObject::List(out_list))
    } else {
        heap.alloc(RObject::String(out_strings))
    };
    // GNU's SHALLOW_DUPLICATE_ATTRIB exactly — the input's attribute
    // chain carries onto the output unchanged.
    let chain = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    Ok(result)
}
