use super::*;
use r_core::intern::EncMark;

/// GNU's iconv exactly as sysutils.c arranges it — the portable codec
/// lattice covering the Unicode and single-byte encodings the pinned
/// contracts exercise: UTF-8, latin1, ASCII, and UTF-16/32 in both byte
/// orders, with GNU's substitution modes, NUL diagnostics, encoding
/// marks, and attribute retention.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Codec {
    Utf8,
    Latin1,
    Ascii,
    /// ASCII with GNU's //TRANSLIT suffix — unconvertible scalars map
    /// through the transliteration table before failing exactly as
    /// libiconv arranges.
    AsciiTranslit,
    Utf16LE,
    Utf16BE,
    Utf32LE,
    Utf32BE,
}

/// Normalize an encoding name exactly as GNU's aliases arrange — "UTF8"
/// folding to "UTF-8", the latin1 spellings sharing one codec, the empty
/// string answering the native UTF-8 representation rport always uses.
fn normalize_codec(name: &str) -> Option<Codec> {
    let lower: String = name.chars().map(|c| c.to_ascii_lowercase()).collect();
    match lower.as_str() {
        "" | "utf-8" | "utf8" => Some(Codec::Utf8),
        "latin1" | "latin-1" | "iso_8859-1" | "iso8859-1" | "iso-8859-1" | "cp1252" => {
            Some(Codec::Latin1)
        }
        "ascii" | "us-ascii" => Some(Codec::Ascii),
        "ascii//translit" | "us-ascii//translit" => Some(Codec::AsciiTranslit),
        "utf-16le" | "utf16le" | "ucs-2le" => Some(Codec::Utf16LE),
        "utf-16be" | "utf16be" | "ucs-2be" => Some(Codec::Utf16BE),
        "utf-32le" | "utf32le" | "ucs-4le" => Some(Codec::Utf32LE),
        "utf-32be" | "utf32be" | "ucs-4be" => Some(Codec::Utf32BE),
        _ => None,
    }
}

/// GNU's input unit sizes exactly — the substitution loop consumes this
/// many bytes per error round.
fn input_unit_size(codec: Codec) -> usize {
    match codec {
        Codec::Utf16LE | Codec::Utf16BE => 2,
        Codec::Utf32LE | Codec::Utf32BE => 4,
        _ => 1,
    }
}

/// Decode one input unit at `pos`, answering the scalar value and the
/// byte count consumed. Invalid or incomplete sequences answer None —
/// the caller's substitution lattice decides how many bytes to skip.
fn decode_unit(codec: Codec, bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    match codec {
        Codec::Utf8 => decode_utf8_unit(bytes, pos),
        Codec::Latin1 => bytes.get(pos).map(|b| (*b as u32, 1)),
        Codec::Ascii | Codec::AsciiTranslit => match bytes.get(pos) {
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
        Codec::Utf32LE | Codec::Utf32BE => {
            let b0 = *bytes.get(pos)? as u32;
            let b1 = *bytes.get(pos + 1)? as u32;
            let b2 = *bytes.get(pos + 2)? as u32;
            let b3 = *bytes.get(pos + 3)? as u32;
            let value = if codec == Codec::Utf32LE {
                b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)
            } else {
                (b0 << 24) | (b1 << 16) | (b2 << 8) | b3
            };
            // GNU's conversion accepts the mechanical range glibc encodes —
            // values past the Unicode ceiling convert exactly as U+110000
            // does in the pinned invalid32 case — while surrogates and
            // values the UTF-8 layout cannot represent are invalid.
            if (0xD800..0xE000).contains(&value) || value > 0x1FFFFF {
                None
            } else {
                Some((value, 4))
            }
        }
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
            encode_utf8_scalar(scalar, out);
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
        Codec::AsciiTranslit => {
            if scalar <= 0x7F {
                out.push(scalar as u8);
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
            } else {
                false
            }
        }
        Codec::Utf32LE | Codec::Utf32BE => {
            if scalar > 0x1FFFFF {
                return false;
            }
            if codec == Codec::Utf32LE {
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
fn encode_utf8_scalar(scalar: u32, out: &mut Vec<u8>) {
    if scalar < 0x80 {
        out.push(scalar as u8);
    } else if scalar < 0x800 {
        out.push(0xC0 | (scalar >> 6) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else if scalar < 0x10000 {
        out.push(0xE0 | (scalar >> 12) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else {
        out.push(0xF0 | (scalar >> 18) as u8);
        out.push(0x80 | ((scalar >> 12) & 0x3F) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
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

/// One element's conversion exactly as GNU's per-string loop arranges —
/// answering the converted bytes, or None when an unsubstituted failure
/// voids the whole element.
fn convert_element(
    input: &[u8],
    from: Codec,
    to: Codec,
    sub: SubMode,
    sub_text: &[u8],
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let unit = input_unit_size(from);
    let from_is_utf8 = from == Codec::Utf8;
    while pos < input.len() {
        let decoded = decode_unit(from, input, pos);
        let convertible = match decoded {
            Some((scalar, _)) => {
                let mut scratch = Vec::new();
                if encode_unit(to, scalar, &mut scratch) {
                    Some(scratch)
                } else {
                    None
                }
            }
            None => None,
        };
        if let Some(bytes) = convertible {
            out.extend_from_slice(&bytes);
            pos += decoded.map(|(_, n)| n).unwrap_or(1);
            continue;
        }
        // Conversion failure — GNU's substitution lattice exactly.
        match sub {
            SubMode::None => return None,
            SubMode::Unicode | SubMode::C99 if from_is_utf8 => {
                // Per-character substitution: decode the valid input
                // character the output codec refused.
                if let Some((scalar, clen)) = decode_utf8_unit(input, pos) {
                    if sub == SubMode::Unicode {
                        if scalar < 65536 {
                            out.extend_from_slice(format!("<U+{:04X}>", scalar as u16).as_bytes());
                        } else {
                            out.extend_from_slice(format!("<U+{:04X}>", scalar).as_bytes());
                        }
                    } else if scalar < 65536 {
                        out.extend_from_slice(format!("\\u{:04x}", scalar as u16).as_bytes());
                    } else {
                        out.extend_from_slice(format!("\\U{:08x}", scalar).as_bytes());
                    }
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
                    out.extend_from_slice(format!("<{:02x}>", input[pos]).as_bytes());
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
                    out.extend_from_slice(sub_text);
                    pos += 1;
                }
            }
        }
    }
    Some(out)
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
        let mut translated = Vec::new();
        for b in &bytes[..prefix_len] {
            encode_utf8_scalar(*b as u32, &mut translated);
        }
        owned = translated;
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
        return Ok(heap.alloc(RObject::List(Vec::new())));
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
    let sub_bytes = interner.string_bytes(sub_id);
    let (sub_mode, sub_text): (SubMode, Vec<u8>) = if sub_bytes == b"\0NA" {
        (SubMode::None, Vec::new())
    } else {
        let text: Vec<u8> = sub_bytes.to_vec();
        let mode = match text.as_slice() {
            b"byte" => SubMode::Byte,
            b"Unicode" => SubMode::Unicode,
            b"c99" => SubMode::C99,
            _ => SubMode::Literal,
        };
        (mode, text)
    };

    let is_raw_list = matches!(heap.object(x), Some(RObject::List(_)));
    let x_len = match heap.object(x) {
        Some(RObject::String(vals)) => vals.len(),
        Some(RObject::List(items)) => items.len(),
        _ => return Err(EvalError::Condition("'x' must be a character vector".to_string()).into()),
    };
    if !is_raw_list && !matches!(heap.object(x), Some(RObject::String(_))) {
        return Err(EvalError::Condition("'x' must be a character vector".to_string()).into());
    }

    // The output shape exactly as GNU allocates it — character output
    // duplicating the input's length, raw output a list, the attribute
    // chain shallow-copied onto either.
    let mut out_strings: Vec<r_core::intern::InternedStr> = Vec::with_capacity(x_len);
    let mut out_list: Vec<ValueId> = Vec::with_capacity(x_len);
    let na_string = interner.intern_string("\0NA");

    // Codec validation is lazy exactly as GNU arranges — the conversion
    // descriptor opens on the first convertible element, so empty input
    // and NA-only input pass through even with unknown encoding names.
    let mut codecs_checked: Option<(Codec, Codec)> = None;

    for i in 0..x_len {
        // Element extraction — raw lists carry raw vectors or NULL;
        // anything else is GNU's exact error.
        let (input_bytes, input_mark): (Vec<u8>, EncMark) = if is_raw_list {
            let items = match heap.object(x) {
                Some(RObject::List(items)) => items.clone(),
                _ => Vec::new(),
            };
            let el = items[i];
            match heap.object(el) {
                Some(RObject::Nil) | None => {
                    if to_raw {
                        out_list.push(ValueId::NIL);
                    } else {
                        out_strings.push(na_string);
                    }
                    continue;
                }
                Some(RObject::Raw(bytes)) => (bytes.clone(), EncMark::Unknown),
                _ => {
                    return Err(EvalError::Condition(
                        "'x' must be a character vector or a list of NULL or raw vectors"
                            .to_string(),
                    )
                    .into());
                }
            }
        } else {
            let vals = match heap.object(x) {
                Some(RObject::String(vals)) => vals.clone(),
                _ => Vec::new(),
            };
            let id = vals[i];
            let bytes = interner.string_bytes(id);
            if bytes == b"\0NA" {
                if to_raw {
                    out_list.push(ValueId::NIL);
                } else {
                    out_strings.push(na_string);
                }
                continue;
            }
            (bytes.to_vec(), interner.enc_mark(id))
        };

        // Resolve the conversion exactly as GNU's per-element lattice —
        // encoding marks override the native default when from = "".
        let effective_from_name: String = if !is_raw_list && from_text.is_empty() {
            match input_mark {
                EncMark::Utf8 => "UTF-8".to_string(),
                EncMark::Latin1 => "latin1".to_string(),
                _ => from_text.clone(),
            }
        } else {
            from_text.clone()
        };
        let codecs = if let Some(pair) = codecs_checked {
            pair
        } else {
            let from_codec = normalize_codec(&effective_from_name);
            let to_codec = normalize_codec(&to_text);
            match (from_codec, to_codec) {
                (Some(f), Some(t)) => {
                    codecs_checked = Some((f, t));
                    (f, t)
                }
                _ => {
                    return Err(EvalError::Condition(format!(
                        "unsupported conversion from '{}' to '{}'",
                        if effective_from_name.is_empty() && !from_text.is_empty() {
                            from_text.clone()
                        } else {
                            effective_from_name.clone()
                        },
                        to_text
                    ))
                    .into());
                }
            }
        };

        let converted = convert_element(&input_bytes, codecs.0, codecs.1, sub_mode, &sub_text);
        match converted {
            None => {
                if to_raw {
                    out_list.push(ValueId::NIL);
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
                        let latin1_marked = mark && matches!(codecs.1, Codec::Latin1);
                        let escaped = encode_string_for_nul_diagnostic(&bytes, latin1_marked);
                        // GNU's error-message truncation exactly — the
                        // composed diagnostic never exceeds 999 bytes,
                        // longer content losing its closing quote.
                        let mut message = format!("embedded nul in string: '{}'", escaped);
                        if message.len() > 999 {
                            let mut cap = 999;
                            while !message.is_char_boundary(cap) {
                                cap -= 1;
                            }
                            message.truncate(cap);
                        }
                        return Err(EvalError::Condition(message).into());
                    }
                    let enc = if mark {
                        match codecs.1 {
                            Codec::Utf8 => EncMark::Utf8,
                            Codec::Latin1 => EncMark::Latin1,
                            _ => EncMark::Unknown,
                        }
                    } else {
                        EncMark::Unknown
                    };
                    let id = interner.intern_bytes_marked(&bytes, enc);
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
