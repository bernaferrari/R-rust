//! `strwrap` line wrapping, paragraph tokenization, and display-width helpers.

use super::super::*;
use super::coerce::strings_of_value;

/// Decode one strictly valid UTF-8 scalar at `pos`. Invalid bytes answer
/// None so strwrap's invalid-input lane can spell GNU's `<xx>` byte
/// substitution instead of losing the offending byte to U+FFFD.
fn strwrap_decode_utf8(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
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

/// GNU's `iconv(..., sub = "byte")` rendering for invalid UTF-8 input:
/// valid sequences pass through unchanged while every invalid input byte
/// appears as lowercase hexadecimal in angle brackets.
pub(in crate::primitives) fn utf8_byte_substitute(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while pos < bytes.len() {
        if let Some((scalar, width)) = strwrap_decode_utf8(bytes, pos)
            && let Some(ch) = char::from_u32(scalar)
        {
            out.push(ch);
            pos += width;
            continue;
        }
        out.push_str(&format!("<{:02x}>", bytes[pos]));
        pos += 1;
    }
    out
}

/// The UTF-8 text strwrap tokenizes exactly as GNU's enc2utf8 plus
/// byte-substitution lane arranges. Latin1 marks decode through the shared
/// CHARSXP translation; invalid native input renders its bytes explicitly.
fn strwrap_input_text(interner: &SymbolInterner, id: r_core::intern::InternedStr) -> String {
    if interner.enc_mark(id) == r_core::intern::EncMark::Latin1 {
        return interner.utf8_text(id).into_owned();
    }
    if interner.string_is_valid_utf8(id) {
        interner.string_text(id).to_string()
    } else {
        utf8_byte_substitute(interner.string_bytes(id))
    }
}

/// Split into paragraphs on GNU strwrap's `\n[ \t\n]*\n` blank-line
/// separator. The greedy character class consumes a contiguous blank run
/// and backtracks to its final newline exactly as the PCRE pattern does.
fn strwrap_split_paragraphs(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let mut piece_start = 0usize;
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] != b'\n' {
            pos += 1;
            continue;
        }
        let run_start = pos;
        let mut scan = pos;
        let mut newline_count = 0usize;
        let mut last_newline = None;
        while scan < bytes.len() && matches!(bytes[scan], b' ' | b'\t' | b'\n') {
            if bytes[scan] == b'\n' {
                newline_count += 1;
                last_newline = Some(scan);
            }
            scan += 1;
        }
        if newline_count >= 2
            && let Some(end_newline) = last_newline
        {
            pieces.push(text[piece_start..run_start].to_string());
            piece_start = end_newline + 1;
            pos = end_newline + 1;
        } else {
            pos = scan.max(run_start + 1);
        }
    }
    if piece_start < text.len() {
        pieces.push(text[piece_start..].to_string());
    }
    pieces
}

/// Split one paragraph on single-byte `[ \t\n]` delimiters to match
/// GNU R's Perl `strsplit`: keep leading and interior empty fields,
/// drop trailing empty fields, and return an empty vector for empty input.
fn strwrap_split_words(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut pieces = Vec::new();
    let mut start = 0usize;
    for (index, ch) in text.char_indices() {
        if matches!(ch, ' ' | '\t' | '\n') {
            pieces.push(text[start..index].to_string());
            start = index + ch.len_utf8();
        }
    }
    pieces.push(text[start..].to_string());
    while pieces.last().is_some_and(String::is_empty) {
        pieces.pop();
    }
    pieces
}

/// The sentence-closing probe behind GNU strwrap's extra-whitespace rule:
/// `.`, `?`, or `!` at the end, with one optional closing parenthesis or
/// quote. Empty words immediately after those tokens survive removal and
/// therefore preserve the double space when the paragraph is rejoined.
fn strwrap_sentence_end(word: &str) -> bool {
    let mut chars: Vec<char> = word.chars().collect();
    if matches!(chars.last(), Some(')' | '"' | '\'')) {
        chars.pop();
    }
    matches!(chars.last(), Some('.' | '?' | '!'))
}

/// GNU counts native ASCII one byte per column in single-byte
/// locales, including control bytes such as print.htest's tab prefix.
/// In UTF-8 those controls occupy zero display columns.
pub(super) fn text_columns(text: &str, native: r_core::locale::NativeEncoding) -> usize {
    if native != r_core::locale::NativeEncoding::Utf8 && text.is_ascii() {
        text.len()
    } else {
        r_core::unicode_width::display_width(text)
    }
}

/// Wrap the filtered words of one paragraph through GNU strwrap's block
/// index recursion. `initial` and `indent` apply only to the first output
/// line; `prefix` and `exdent` apply to continuation lines.
fn strwrap_wrap_words(
    native: r_core::locale::NativeEncoding,
    words: &[String],
    width: f64,
    indent: usize,
    exdent: usize,
    initial: &str,
    prefix: &str,
) -> Vec<String> {
    let mut nc: Vec<f64> = words
        .iter()
        .map(|word| text_columns(word, native) as f64)
        .collect();
    let mut filtered = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let preserve_after_sentence = index > 0 && strwrap_sentence_end(&words[index - 1]);
        if nc[index] == 0.0 && !preserve_after_sentence {
            continue;
        }
        filtered.push((word.clone(), nc[index]));
    }
    if filtered.is_empty() {
        return Vec::new();
    }
    let words: Vec<String> = filtered.iter().map(|(word, _)| word.clone()).collect();
    nc = filtered.iter().map(|(_, width)| *width).collect();

    let mut lens: Vec<f64> = Vec::with_capacity(nc.len());
    let mut cumulative = 0.0;
    for width in &nc {
        cumulative += width + 1.0;
        lens.push(cumulative);
    }

    let mut current_index = 0usize; // Count consumed; also GNU's 1-based currentIndex.
    let mut lower_block_index = vec![0usize];
    let mut upper_block_index = Vec::new();
    let mut first = true;
    let mut max_length = width - text_columns(initial, native) as f64 - indent as f64;

    while !lens.is_empty() {
        let fitting = lens.iter().take_while(|len| **len <= max_length).count();
        let mut k = fitting.max(1);
        if first {
            first = false;
            max_length = width - text_columns(prefix, native) as f64 - exdent as f64;
        }
        current_index += k;
        let current_zero = current_index - 1;
        if nc[current_zero] == 0.0 {
            upper_block_index.push(current_zero.saturating_sub(1));
        } else {
            upper_block_index.push(current_zero);
        }
        if lens.len() > k {
            if current_index < nc.len() && nc[current_index] == 0.0 {
                current_index += 1;
                k += 1;
            }
            lower_block_index.push(current_index);
        }
        if lens.len() > k {
            let consumed = lens[k - 1];
            lens = lens[k..].iter().map(|len| len - consumed).collect();
        } else {
            lens.clear();
        }
    }

    let indent_string = " ".repeat(indent);
    let exdent_string = " ".repeat(exdent);
    let mut out = Vec::with_capacity(upper_block_index.len());
    for block in 0..upper_block_index.len() {
        let mut line = String::new();
        if block == 0 {
            line.push_str(initial);
            line.push_str(&indent_string);
        } else {
            line.push_str(prefix);
            line.push_str(&exdent_string);
        }
        let lower = lower_block_index[block];
        let upper = upper_block_index[block];
        if lower <= upper && upper < words.len() {
            line.push_str(&words[lower..=upper].join(" "));
        }
        out.push(line);
    }
    out
}

/// Encode one wrapped latin1 element back to its original byte encoding.
/// The CP1252 supplement reverses the shared decode table; content that
/// cannot have come from latin1 uses GNU-style byte markup as a conservative
/// fallback rather than silently changing character identity.
fn strwrap_encode_latin1(text: &str) -> Vec<u8> {
    fn cp1252_inverse(ch: char) -> Option<u8> {
        Some(match ch {
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8a,
            '‹' => 0x8b,
            'Œ' => 0x8c,
            'Ž' => 0x8e,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9a,
            '›' => 0x9b,
            'œ' => 0x9c,
            'ž' => 0x9e,
            'Ÿ' => 0x9f,
            _ => return None,
        })
    }
    let mut out = Vec::new();
    for ch in text.chars() {
        let scalar = ch as u32;
        if scalar <= 0xff {
            out.push(scalar as u8);
        } else if let Some(byte) = cp1252_inverse(ch) {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("<U+{scalar:04X}>").as_bytes());
        }
    }
    out
}

/// `strwrap(x, width, indent, exdent, prefix, simplify, initial)` —
/// paragraph tokenization, sentence-space preservation, cumulative-width
/// line breaking, initial/prefix handling, and simplify behavior.
/// Implemented here because bootstrap exposes `strwrap` as a primitive,
/// following `src/library/base/R/strwrap.R`.
pub fn strwrap_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x", "width", "indent", "exdent", "prefix", "simplify", "initial",
        ],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))
        .map_err(RSignal::from)?;

    let default_width = lookup_option(heap, interner, "width")
        .and_then(|value| first_real(heap, value).ok())
        .unwrap_or(80.0)
        * 0.9;
    let width = match bound[1] {
        Some(value) => first_real(heap, value).map_err(RSignal::from)?,
        None => default_width,
    };
    if width.is_nan() {
        return Err(
            EvalError::Condition("missing value where TRUE/FALSE needed".to_string()).into(),
        );
    }
    let numeric_indent = |value: Option<ValueId>| -> Result<usize, RSignal> {
        let raw = match value {
            Some(value) => first_real(heap, value).map_err(RSignal::from)?,
            None => 0.0,
        };
        if raw < 0.0 || raw.is_nan() {
            return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
        }
        Ok(raw as usize)
    };
    let indent = numeric_indent(bound[2])?;
    let exdent = numeric_indent(bound[3])?;

    let mut character_scalar = |value: Option<ValueId>, default: &str| -> Result<String, RSignal> {
        let Some(value) = value else {
            return Ok(default.to_string());
        };
        let vals = strings_of_value(heap, interner, value).map_err(RSignal::from)?;
        let Some(first) = vals.first() else {
            return Ok(String::new());
        };
        let text = strwrap_input_text(interner, *first);
        Ok(if text == "\0NA" {
            "NA".to_string()
        } else {
            text
        })
    };
    let prefix = character_scalar(bound[4], "")?;
    let initial = character_scalar(bound[6], &prefix)?;

    let simplify = match bound[5] {
        Some(value) => match heap.object(value) {
            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                let first = vals.first().copied().unwrap_or(r_core::object::NA_INTEGER);
                if first == r_core::object::NA_INTEGER {
                    return Err(EvalError::Condition(
                        "missing value where TRUE/FALSE needed".to_string(),
                    )
                    .into());
                }
                first != 0
            }
            Some(RObject::Real(vals)) => {
                let first = vals.first().copied().unwrap_or(f64::NAN);
                if first.is_nan() {
                    return Err(EvalError::Condition(
                        "missing value where TRUE/FALSE needed".to_string(),
                    )
                    .into());
                }
                first != 0.0
            }
            _ => true,
        },
        None => true,
    };

    let vals = strings_of_value(heap, interner, x).map_err(RSignal::from)?;
    let mut elements: Vec<Vec<String>> = Vec::with_capacity(vals.len());
    let mut latin1_elements = Vec::with_capacity(vals.len());
    let mut initial_for_stream = initial;
    for id in &vals {
        let original_latin1 = interner.enc_mark(*id) == r_core::intern::EncMark::Latin1;
        latin1_elements.push(original_latin1);
        let raw_text = strwrap_input_text(interner, *id);
        let text = if raw_text == "\0NA" {
            "NA".to_string()
        } else {
            raw_text
        };
        let paragraphs = strwrap_split_paragraphs(&text);
        let mut yi: Vec<String> = Vec::new();
        for paragraph in &paragraphs {
            let words = strwrap_split_words(paragraph);
            if words.is_empty() {
                yi.push(String::new());
                yi.push(initial_for_stream.clone());
                continue;
            }
            let lines = strwrap_wrap_words(
                heap.io.native_encoding,
                &words,
                width,
                indent,
                exdent,
                &initial_for_stream,
                &prefix,
            );
            if lines.is_empty() {
                yi.push(String::new());
                yi.push(initial_for_stream.clone());
            } else {
                yi.extend(lines);
                yi.push(prefix.clone());
            }
            initial_for_stream = prefix.clone();
        }
        let element = if yi.is_empty() {
            vec![String::new()]
        } else {
            yi.pop();
            yi
        };
        elements.push(element);
    }

    let intern_element =
        |heap: &mut Heap, interner: &mut SymbolInterner, lines: &[String], latin1: bool| {
            let ids: Vec<r_core::intern::InternedStr> = lines
                .iter()
                .map(|line| {
                    if latin1 {
                        interner.intern_bytes_marked(
                            &strwrap_encode_latin1(line),
                            r_core::intern::EncMark::Latin1,
                        )
                    } else {
                        interner.intern_string(line)
                    }
                })
                .collect();
            heap.alloc(RObject::String(ids))
        };

    if simplify {
        let mut out = Vec::new();
        for (index, element) in elements.iter().enumerate() {
            for line in element {
                if latin1_elements[index] {
                    out.push(interner.intern_bytes_marked(
                        &strwrap_encode_latin1(line),
                        r_core::intern::EncMark::Latin1,
                    ));
                } else {
                    out.push(interner.intern_string(line));
                }
            }
        }
        return Ok(heap.alloc(RObject::String(out)));
    }

    let items: Vec<ValueId> = elements
        .iter()
        .enumerate()
        .map(|(index, element)| intern_element(heap, interner, element, latin1_elements[index]))
        .collect();
    Ok(heap.alloc(RObject::List(items)))
}
