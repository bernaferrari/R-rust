use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::locale::{NativeEncoding, decode_utf8_unit_strict, translate_char_to_native};
use crate::unicode_width::display_width;

use super::options::string_is_na;

pub(super) fn escape_print_string(text: &str, quote: bool) -> String {
    escape_character_text(text, quote.then_some('"'))
}

fn escape_character_text(text: &str, quote: Option<char>) -> String {
    if string_is_na(text) {
        return if quote.is_some() { "NA" } else { "<NA>" }.to_string();
    }
    let mut escaped = String::with_capacity(text.len());
    if let Some(quote) = quote {
        escaped.push(quote);
    }
    for ch in text.chars() {
        push_escaped_character(&mut escaped, ch, quote);
    }
    if let Some(quote) = quote {
        escaped.push(quote);
    }
    escaped
}

fn push_escaped_character(body: &mut impl std::fmt::Write, ch: char, quote: Option<char>) {
    let _ = match ch {
        '\\' => body.write_str("\\\\"),
        '\n' => body.write_str("\\n"),
        '\t' => body.write_str("\\t"),
        '\r' => body.write_str("\\r"),
        '\0' => body.write_str("\\0"),
        '\x07' => body.write_str("\\a"),
        '\x08' => body.write_str("\\b"),
        '\x0b' => body.write_str("\\v"),
        '\x0c' => body.write_str("\\f"),
        c if c.is_ascii_control() => write!(body, "\\{:03o}", c as u32),
        c => {
            if Some(c) == quote {
                let _ = body.write_char('\\');
            }
            body.write_char(c)
        }
    };
}

/// Strict UTF-8 unit decode for the byte-wise print path — the same
/// validation the converter arranges, rejecting overlongs, surrogates,
/// out-of-range values, and truncation.
fn decode_utf8_unit_print(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    decode_utf8_unit_strict(bytes, pos)
}

/// Bytes encoding's printable projection exactly as EncodeString arranges:
/// every byte outside printable ASCII first becomes the four ASCII bytes of
/// its `\xhh` spelling. Print escaping then doubles the introduced backslash
/// when the field is quoted — the intentionally visible bytes marker.
pub(super) fn bytes_print_projection(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if (0x20..0x80).contains(&byte) {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("\\x{byte:02x}").as_bytes());
        }
    }
    out
}

/// The printable half of GNU's internal wide-character classification for
/// the scalars the print path can encounter. The complete table is large;
/// the decisive nonprintable surface outside the Unicode-character database
/// ranges is the control and separator characters: C0/C1 controls, line and
/// paragraph separators, and the noncharacter terminal scalars. Format
/// characters such as U+200B and private-use scalars print literally in
/// GNU's table, so they remain printable here.
fn unicode_scalar_prints(scalar: u32) -> bool {
    !(scalar < 0x20
        || (0x7f..0xa0).contains(&scalar)
        || matches!(scalar, 0x2028 | 0x2029)
        || (scalar & 0xfffe) == 0xfffe)
}

fn push_unicode_escape(body: &mut impl std::fmt::Write, scalar: u32) {
    let _ = if scalar > 0xffff {
        write!(body, "\\U{{{:06x}}}", scalar)
    } else {
        write!(body, "\\u{:04x}", scalar)
    };
}

fn push_native_singlebyte_character(
    body: &mut impl std::fmt::Write,
    byte: u8,
    quote: Option<char>,
    native: NativeEncoding,
) {
    if byte < 0x80 {
        push_escaped_character(body, char::from(byte), quote);
    } else if native == NativeEncoding::Latin1 && byte >= 0xa0 {
        // ISO-8859-1's printable supplement. The pure output lane is UTF-8
        // text internally; keeping the scalar here preserves the character
        // for embedders even though a byte-faithful latin1 terminal lane is
        // outside the current print substrate.
        let _ = body.write_char(char::from(byte));
    } else {
        let _ = write!(body, "\\{byte:03o}");
    }
}

/// Encode already-native bytes exactly as EncodeString arranges: an MBCS
/// locale decodes strict UTF-8 and writes invalid bytes as `\xhh`, while a
/// single-byte locale writes nonprintable high bytes in octal. Printable
/// non-ASCII scalars pass through literally; nonprintable Unicode scalars
/// use GNU's `\u`/`\U{}` escapes.
fn render_native_print_bytes(
    bytes: &[u8],
    native: NativeEncoding,
    quote: Option<char>,
    escape_wide: bool,
) -> String {
    let mut body = String::new();
    if let Some(quote) = quote {
        body.push(quote);
    }
    write_native_print_bytes(&mut body, bytes, native, quote, escape_wide);
    if let Some(quote) = quote {
        body.push(quote);
    }
    body
}

pub(super) fn write_native_print_bytes(
    body: &mut impl std::fmt::Write,
    bytes: &[u8],
    native: NativeEncoding,
    quote: Option<char>,
    escape_wide: bool,
) {
    match native {
        NativeEncoding::Utf8 => {
            let mut pos = 0usize;
            while pos < bytes.len() {
                if let Some((scalar, len)) = decode_utf8_unit_print(bytes, pos) {
                    if scalar < 0x80 {
                        push_escaped_character(body, char::from(scalar as u8), quote);
                    } else if !escape_wide
                        && unicode_scalar_prints(scalar)
                        && let Some(ch) = char::from_u32(scalar)
                    {
                        let _ = body.write_char(ch);
                    } else {
                        push_unicode_escape(body, scalar);
                    }
                    pos += len;
                } else {
                    let _ = write!(body, "\\x{:02x}", bytes[pos]);
                    pos += 1;
                }
            }
        }
        NativeEncoding::Ascii | NativeEncoding::Latin1 => {
            for &byte in bytes {
                push_native_singlebyte_character(body, byte, quote, native);
            }
        }
    }
}

// Like EncodeElement for a quoted CHARSXP. The sink can count the literal
// before the deparser commits space for it. Each translated piece contains
// whole characters, including for a multibyte native locale.
pub(in crate::print) fn write_character_literal(
    body: &mut impl std::fmt::Write,
    interner: &SymbolInterner,
    id: InternedStr,
    native: NativeEncoding,
) {
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    let _ = body.write_char('"');
    if mark == EncMark::Bytes {
        // EncodeString projects high bytes and controls through \xhh first,
        // then escapes the introduced backslashes. Its quoted byte count
        // also includes one trailing NUL for each embedded double quote.
        let mut extra = 0;
        for &byte in bytes {
            if (0x20..0x80).contains(&byte) {
                push_escaped_character(body, char::from(byte), Some('"'));
                extra += usize::from(byte == b'"');
            } else {
                let _ = write!(body, "\\\\x{byte:02x}");
            }
        }
        for _ in 0..extra {
            let _ = body.write_str("\\0");
        }
    } else if crate::locale::visit_native_bytes(bytes, mark, native, |piece| {
        write_native_print_bytes(body, piece, native, Some('"'), false);
        true
    })
    .is_err()
    {
        for &byte in bytes {
            if (0x20..0x80).contains(&byte) {
                push_escaped_character(body, char::from(byte), Some('"'));
            } else {
                let _ = write!(body, "\\\\x{byte:02x}");
            }
        }
    }
    let _ = body.write_char('"');
}

/// Encode a character field and measure it in display columns. This is the
/// print-time composition of GNU's `translateChar` and `EncodeString`:
/// marked input first crosses into the session's native encoding, bytes
/// input projects through visible `\xhh` spellings, and unmarked native
/// input reaches the locale-sensitive byte renderer unchanged.
pub fn encode_character_field(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> (String, usize) {
    if string_is_na(interner.string_text(id)) {
        let body = escape_character_text(interner.string_text(id), quote);
        let width = display_width(&body);
        return (body, width);
    }
    let mark = interner.enc_mark(id);
    let original = interner.string_bytes(id);
    let native_bytes = if mark == EncMark::Bytes {
        bytes_print_projection(original)
    } else {
        translate_char_to_native(original, mark, native).unwrap_or_else(|_| original.to_vec())
    };
    let body = render_native_print_bytes(&native_bytes, native, quote, false);
    let width = if mark == EncMark::Utf8 && native == NativeEncoding::Utf8 {
        // In a UTF-8 locale no translation occurs for UTF-8-marked input,
        // and GNU measures the original bytes with its historical UTF-8
        // decoder rather than the strict renderer's byte-wise path.
        marked_utf8_width(original, quote, native, false)
    } else {
        display_width(&body)
    };
    (body, width)
}

/// encodeString returns character data rather than printing to a device.
/// UTF-8-marked strings keep their bytes and bypass native translation.
/// The second width is for Rstrlen's automatic field size, which can
/// differ from the padding applied to NA and byte-marked elements.
pub fn encode_string_field(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> (String, usize, usize) {
    let quotes = usize::from(quote.is_some()) * 2;
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    if mark == EncMark::Utf8 {
        let escape_wide =
            cfg!(all(target_os = "linux", target_env = "gnu")) && native == NativeEncoding::Ascii;
        let text = render_native_print_bytes(bytes, NativeEncoding::Utf8, quote, escape_wide);
        let width = marked_utf8_width(bytes, quote, native, true);
        return (text, width, width);
    }
    let (text, width) = encode_character_field(interner, id, quote, native);
    if bytes == b"\0NA" {
        return (text, width, 2 + quotes);
    }
    if mark == EncMark::Bytes {
        // Rstrlen counts the initial byte projection, before escaping its
        // backslashes. EncodeString also counts embedded double quotes.
        let measured = quotes
            + bytes
                .iter()
                .map(|&b| if (0x20..0x80).contains(&b) { 1 } else { 4 })
                .sum::<usize>();
        let extra = if quote.is_some() {
            bytes.iter().filter(|&&b| b == b'"').count()
        } else {
            0
        };
        return (text, measured + extra, measured);
    }
    (text, width, width)
}

/// The field-measurement half of GNU's character-vector layout. `formatString`
/// measures UTF-8-marked elements through `Rstrlen` before print translation,
/// so the original scalar widths decide the uniform field even when native
/// translation later renders longer `<U+....>` substitutions. Other encodings
/// measure through the same native rendering `EncodeString` pads against.
pub fn character_format_width(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> usize {
    if string_is_na(interner.string_text(id)) {
        return display_width(&escape_character_text(interner.string_text(id), quote));
    }
    if interner.enc_mark(id) == EncMark::Utf8 {
        marked_utf8_width(interner.string_bytes(id), quote, native, false)
    } else {
        encode_character_field(interner, id, quote, native).1
    }
}

fn marked_utf8_width(
    bytes: &[u8],
    quote: Option<char>,
    native: NativeEncoding,
    returned: bool,
) -> usize {
    let mut pos = 0;
    let mut width = usize::from(quote.is_some()) * 2;
    let mut unit = String::new();
    while let Some(&byte) = bytes.get(pos) {
        if let Some((scalar, len)) = decode_utf8_unit_print(bytes, pos)
            && let Some(ch) = char::from_u32(scalar)
        {
            // glibc's C locale treats non-ASCII wide characters as
            // unprintable. Rstrlen measures their Unicode escape before
            // translateChar emits its longer native substitution.
            if !ch.is_ascii()
                && ((returned && !unicode_scalar_prints(scalar))
                    || (cfg!(all(target_os = "linux", target_env = "gnu"))
                        && native == NativeEncoding::Ascii))
            {
                width += if scalar <= 0xffff { 6 } else { 10 };
            } else {
                unit.clear();
                push_escaped_character(&mut unit, ch, quote);
                width += display_width(&unit);
            }
            pos += len;
            continue;
        }
        // GNU measures UTF-8-marked fields with its historical decoder.
        // Legacy four-to-six-byte forms can contribute one escape width
        // even though the renderer must write their individual bytes.
        let remaining = &bytes[pos..];
        let len = match byte {
            0xf0..=0xf7
                if remaining.get(1..4).is_some_and(|continuations| {
                    continuations.iter().all(|b| b & 0xc0 == 0x80)
                }) =>
            {
                4
            }
            0xf8..=0xfb if remaining.len() >= 5 => 5,
            0xfc..=0xff if remaining.len() >= 6 => 6,
            _ => 1,
        };
        width += if len == 1 { 4 } else { 10 };
        pos += len;
    }
    width
}
