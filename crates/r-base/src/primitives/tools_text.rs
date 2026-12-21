//! Native tools text routines ported from tools/src/text.c.

use super::*;
use r_core::locale::NativeEncoding;

/// GNU tools/src/text.c counts one column per UTF-8 lead byte. The
/// source offset applies to the first line only, and tab stops are eight
/// columns apart, independent of terminal display width.
fn tab_widths(input: &[u8], start: i32) -> impl Iterator<Item = (u8, usize)> + '_ {
    let mut column = (start & 7) as usize;
    input.iter().map(move |&b| {
        if b == b'\t' {
            let width = 8 - column;
            column = 0;
            (b' ', width)
        } else {
            match b {
                b'\n' => column = 0,
                0x80..=0xbf => (),
                _ => column = (column + 1) & 7,
            }
            (b, 1)
        }
    })
}

pub(super) fn tab_expand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let (Some(RObject::String(strings)), Some(RObject::Integer(starts))) =
        (heap.object(values[0]), heap.object(values[1]))
    else {
        return Err(EvalError::TypeError("invalid input").into());
    };
    if !strings.is_empty() && starts.len() != 1 && starts.len() != strings.len() {
        return Err(EvalError::TypeError("invalid starting columns").into());
    }
    heap.check_allocation(strings.len(), 8)?;
    let mut result = Vec::new();
    let too_large = |_| EvalError::TypeError("allocation is too large");
    result.try_reserve_exact(strings.len()).map_err(too_large)?;
    for (i, &id) in strings.iter().enumerate() {
        let input = interner.string_bytes(id);
        if input == b"\0NA" {
            result.push(interner.intern_string("NA"));
            continue;
        }
        if !input.contains(&b'\t') {
            result.push(id);
            continue;
        }
        let start = starts[if starts.len() == 1 { 0 } else { i }];
        let len = tab_widths(input, start)
            .try_fold(0usize, |n, (_, width)| n.checked_add(width))
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(len, 1)?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(len).map_err(too_large)?;
        for (b, width) in tab_widths(input, start) {
            buf.resize(buf.len() + width, b);
        }
        result.push(interner.intern_bytes_marked(&buf, interner.enc_mark(id)));
    }
    Ok(heap.alloc(RObject::String(result)))
}

fn input_bytes(interner: &SymbolInterner, id: r_core::intern::InternedStr) -> Vec<u8> {
    let bytes = interner.string_bytes(id);
    if bytes == b"\0NA" {
        b"NA".to_vec()
    } else {
        bytes.to_vec()
    }
}

fn utf8_advance(bytes: &[u8], pos: usize) -> Result<usize, String> {
    let b0 = bytes[pos];
    let len = match b0 {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    };
    let valid = len != 0
        && pos + len <= bytes.len()
        && bytes[pos + 1..pos + len].iter().all(|b| b & 0xC0 == 0x80);
    if valid {
        return Ok(len);
    }
    let mut shown = Vec::new();
    for &byte in &bytes[pos..] {
        if byte.is_ascii() {
            shown.push(byte);
        } else {
            shown.extend_from_slice(format!("<{byte:02x}>").as_bytes());
        }
    }
    Err(format!(
        "invalid multibyte string at '{}'",
        String::from_utf8_lossy(&shown)
    ))
}

fn advance_character(bytes: &[u8], pos: usize, mbcs: bool) -> Result<usize, String> {
    if mbcs {
        utf8_advance(bytes, pos)
    } else {
        Ok(1)
    }
}

fn translate_element(
    interner: &SymbolInterner,
    id: r_core::intern::InternedStr,
    native: NativeEncoding,
) -> Result<Vec<u8>, RSignal> {
    super::native_encoding::translate_char_to_native(
        &input_bytes(interner, id),
        interner.enc_mark(id),
        native,
    )
    .map_err(|message| EvalError::Condition(message.to_string()).into())
}

/// GNU tools::delim_match exactly as tools/src/text.c arranges: Rd escapes
/// and percent comments, nested delimiters, one- or multibyte-character
/// positions according to the session locale, and `-1/-1` for no match.
pub(super) fn tools_delim_match_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2
        || !matches!(heap.object(values[0]), Some(RObject::String(_)))
        || !matches!(heap.object(values[1]), Some(RObject::String(_)))
    {
        return Err(EvalError::Condition("invalid argument type".to_string()).into());
    }
    let xvals = match heap.object(values[0]) {
        Some(RObject::String(items)) => items.clone(),
        _ => Vec::new(),
    };
    let dvals = match heap.object(values[1]) {
        Some(RObject::String(items)) => items.clone(),
        _ => Vec::new(),
    };
    if dvals.len() != 2 {
        return Err(EvalError::Condition("invalid argument type".to_string()).into());
    }
    let native = heap.io.native_encoding;
    let delim_start = translate_element(interner, dvals[0], native)?;
    let delim_end = translate_element(interner, dvals[1], native)?;
    let equal_delims = delim_start == delim_end;
    let mbcs = native == NativeEncoding::Utf8;

    let mut starts = Vec::with_capacity(xvals.len());
    let mut lengths = Vec::with_capacity(xvals.len());
    for element in xvals {
        let bytes = translate_element(interner, element, native)?;
        let mut at = 0usize;
        let mut pos = 0i32;
        let mut depth = 0i32;
        let mut escaped = false;
        let mut start = -1i32;
        let mut end = -1i32;
        while at < bytes.len() {
            let c = bytes[at];
            if c == b'\n' {
                escaped = false;
            } else if c == b'\\' {
                escaped = !escaped;
            } else if escaped {
                escaped = false;
            } else if c == b'%' {
                while at < bytes.len() && bytes[at] != b'\n' {
                    let step = match advance_character(&bytes, at, mbcs) {
                        Ok(step) => step,
                        Err(e) => return Err(EvalError::Condition(e).into()),
                    };
                    at += step;
                    pos += 1;
                }
            } else if !delim_end.is_empty() && bytes[at..].starts_with(&delim_end) {
                if depth > 1 {
                    depth -= 1;
                } else if depth == 1 {
                    end = pos;
                    break;
                } else if equal_delims {
                    start = pos;
                    depth += 1;
                }
            } else if !delim_start.is_empty() && bytes[at..].starts_with(&delim_start) {
                if depth == 0 {
                    start = pos;
                }
                depth += 1;
            }
            if at >= bytes.len() {
                break;
            }
            let step = match advance_character(&bytes, at, mbcs) {
                Ok(step) => step,
                Err(e) => return Err(EvalError::Condition(e).into()),
            };
            at += step;
            pos += 1;
        }
        if end > -1 {
            starts.push(start + 1);
            lengths.push(end - start + 1);
        } else {
            starts.push(-1);
            lengths.push(-1);
        }
    }

    let ans = heap.alloc(RObject::Integer(starts));
    let matchlen = heap.alloc(RObject::Integer(lengths));
    copy_with_attrib(heap, interner, ans, "match.length", matchlen).map_err(RSignal::from)
}

#[cfg(test)]
mod tests {
    use r_core::locale::NativeEncoding;

    fn run(script: &str, native: NativeEncoding) -> crate::session::FullEval {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = native;
        session.eval_full(script)
    }

    #[test]
    fn delim_match_nesting_escapes_comments_and_failures() {
        let full = run(
            r#"require("tools", quietly = TRUE)
show <- function(x) { a <- delimMatch(x); cat(paste(a, collapse=","), "/", paste(attr(a, "match.length"), collapse=","), "\n") }
show("a{bc}d")
show("{a{bc}d}e")
show("a\\{bc}d")
show("a%comment{xx\n{bc}d")
show("abc")
{ a <- delimMatch("a|b|c", c("|", "|")); cat(paste(a, collapse=","), "/", paste(attr(a, "match.length"), collapse=","), "\n") }
"#,
            NativeEncoding::Ascii,
        );
        assert!(full.error.is_none(), "error: {:?}", full.error);
        assert_eq!(
            full.stdout,
            "2 / 4 \n1 / 8 \n-1 / -1 \n14 / 4 \n-1 / -1 \n2 / 3 \n"
        );
    }

    #[test]
    fn delim_match_counts_bytes_in_c_locale_and_characters_in_utf8() {
        let script = r#"require("tools", quietly = TRUE)
x <- "{a\xE7b}"
Encoding(x) <- "latin1"
xx <- iconv(x, "latin1", "UTF-8")
a <- delimMatch(xx)
cat(paste(a, collapse=","), "/", paste(attr(a, "match.length"), collapse=","), "\n")
"#;
        let ascii = run(script, NativeEncoding::Ascii);
        assert_eq!(ascii.stdout, "1 / 12 \n");
        let utf8 = run(script, NativeEncoding::Utf8);
        assert_eq!(utf8.stdout, "1 / 5 \n");
    }
}
