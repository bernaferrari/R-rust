//! Case conversion, character translation, trimming, abbreviation, and substring ops.

use super::super::*;
use super::coerce::transform_strings;

pub fn substr_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let x = operands[0];
    if !matches!(heap.object(x), Some(RObject::String(_))) {
        return Err(EvalError::Condition(
            "replacing substrings in a non-character object".to_string(),
        )
        .into());
    }
    if !matches!(heap.object(operands[3]), Some(RObject::String(_)))
        || vector_length(heap, operands[3]).unwrap_or(0) == 0
    {
        return Err(EvalError::Condition("invalid value".to_string()).into());
    }
    let starts = numerics_of(heap, operands[1]).map_err(RSignal::from)?;
    let stops = if operands[2] != ValueId::NIL {
        numerics_of(heap, operands[2]).map_err(RSignal::from)?
    } else {
        vec![i32::MAX as f64]
    };
    if starts.is_empty() || stops.is_empty() {
        return Err(EvalError::Condition("invalid substring arguments".to_string()).into());
    }
    let texts = string_vec(heap, interner, x);
    let values = string_vec(heap, interner, operands[3]);
    let target_ids: Vec<r_core::intern::InternedStr> = match heap.object(x) {
        Some(RObject::String(ids)) => ids.clone(),
        _ => Vec::new(),
    };
    let value_ids: Vec<r_core::intern::InternedStr> = match heap.object(operands[3]) {
        Some(RObject::String(ids)) => ids.clone(),
        _ => Vec::new(),
    };
    let na_str = interner.intern_string("\0NA");
    let mut out = Vec::with_capacity(texts.len());
    for (i, text) in texts.iter().enumerate() {
        let start = starts[i % starts.len()];
        let stop = stops[i % stops.len()];
        let value = values[i % values.len()].clone();
        if text == "\0NA" || value == "\0NA" || start.is_nan() || stop.is_nan() {
            out.push(na_str);
            continue;
        }
        let target_id = target_ids.get(i).copied();
        let value_id = value_ids.get(i % values.len()).copied();
        let target_bytes = target_id
            .map(|id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
            .unwrap_or(false);
        let replacement_bytes = value_id
            .map(|id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
            .unwrap_or(false);
        let replacement_nonascii = value_id
            .map(|id| interner.string_bytes(id).iter().any(|b| *b >= 128))
            .unwrap_or_else(|| !value.is_ascii());
        // Match GNU R's encoding check: a bytes-encoded target rejects non-ASCII
        // native replacements, and a native target rejects non-ASCII bytes
        // replacements. ASCII text is valid in both encodings.
        if (target_bytes && !replacement_bytes && replacement_nonascii)
            || (!target_bytes && replacement_bytes && replacement_nonascii)
        {
            return Err(EvalError::Condition(
                "translating strings with \"bytes\" encoding is not allowed".to_string(),
            )
            .into());
        }
        if target_bytes {
            // Byte positions are selected by the target string's encoding,
            // never by the replacement's. Replacement bytes overwrite the
            // target slice directly without changing its length.
            let mut bytes = target_id
                .map(|id| interner.string_bytes(id).to_vec())
                .unwrap_or_else(|| text.as_bytes().to_vec());
            let vbytes: Vec<u8> = value_id
                .map(|id| interner.string_bytes(id).to_vec())
                .unwrap_or_else(|| value.as_bytes().to_vec());
            let lo = (start as isize).max(1) as usize;
            if lo <= bytes.len() {
                let width = (stop as isize - lo as isize + 1).max(0) as usize;
                let nrepl = width.min(vbytes.len());
                for j in 0..nrepl.min(bytes.len() - lo + 1) {
                    bytes[lo - 1 + j] = vbytes[j];
                }
            }
            out.push(interner.intern_bytes_marked(&bytes, r_core::intern::EncMark::Bytes));
            continue;
        }
        let mut chars: Vec<char> = text.chars().collect();
        let vchars: Vec<char> = value.chars().collect();
        let lo = (start as isize).max(1) as usize;
        if lo <= chars.len() {
            let width = (stop as isize - lo as isize + 1).max(0) as usize;
            let nrepl = width.min(vchars.len());
            for j in 0..nrepl.min(chars.len() - lo + 1) {
                chars[lo - 1 + j] = vchars[j];
            }
        }
        out.push(interner.intern_string(&chars.into_iter().collect::<String>()));
    }
    let mut result = heap.alloc(RObject::String(out));
    // GNU's shallow attribute copy — names and other attributes ride the
    // replacement result exactly as the extraction primitive arranges.
    let source_chain = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    let mut entries = Vec::new();
    let mut cursor = source_chain;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    for (name, value) in entries {
        result = copy_with_attrib(heap, interner, result, &name, value).map_err(RSignal::from)?;
    }
    Ok(result)
}

// A handler can see at most warning.length - 1 bytes. Keep the overflow
// byte so the existing condition formatter still knows when to back up
// over an incomplete final scalar. Avoid copying an unbounded input.
pub(in crate::primitives) fn casing_message(
    heap: &Heap,
    input: &[u8],
) -> Result<Vec<u8>, EvalError> {
    let parts: [&[u8]; 3] = [b"invalid input '", input, b"' in 'utf8towcs'"];
    let size = parts
        .iter()
        .fold(0usize, |n, part| n.saturating_add(part.len()))
        .min(8170);
    heap.check_allocation(size, 1)?;
    let mut message = Vec::new();
    message
        .try_reserve_exact(size)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for part in parts {
        message.extend_from_slice(&part[..part.len().min(size - message.len())]);
    }
    Ok(message)
}

/// toupper/tolower — GNU's simple Unicode case transform. The public
/// closure owns as.character coercion; the internal entry point requires
/// an already-character vector. UTF-8 and latin1 elements translate into
/// Unicode, map one-to-one through GNU's Ri18n tables, and answer UTF-8;
/// bytes-marked elements are a hard translation barrier exactly as GNU.
pub fn case_transform_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::EncMark;
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let input = operands[0];
    let vals = match heap.object(input) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => return Err(EvalError::Condition("non-character argument".to_string()).into()),
    };
    let upper = op == TOUPPER;
    let mut out = Vec::with_capacity(vals.len());
    for id in vals {
        if interner.enc_mark(id) == EncMark::Bytes {
            return Err(EvalError::Condition(
                "translating strings with \"bytes\" encoding is not allowed".to_string(),
            )
            .into());
        }
        if interner.string_bytes(id) == b"\0NA" {
            out.push(id);
            continue;
        }
        let text = if interner.enc_mark(id) == EncMark::Latin1 {
            interner.utf8_text(id).into_owned()
        } else {
            let bytes = interner.string_bytes(id);
            match std::str::from_utf8(bytes) {
                Ok(valid) => valid.to_owned(),
                Err(_) => {
                    // utf8towcs formats the offending input with `%s` —
                    // the bytes ride the condition verbatim, including the
                    // invalid sequence itself.
                    return Err(EvalError::ByteCondition(casing_message(heap, bytes)?).into());
                }
            }
        };
        let transformed = r_core::unicode_case::simple_case_text(&text, upper);
        out.push(interner.intern_string(&transformed));
    }
    let value = heap.alloc(RObject::String(out));
    copy_shallow_attributes(heap, input, value);
    Ok(value)
}

/// chartr(old, new, x) — character-by-character translation exactly as
/// GNU: each old character maps to its positional new partner.
/// GNU's tr_build_spec: `a-z` ranges expand, a leading or trailing `-` is
/// literal, and a decreasing range is an error.
fn chartr_spec(text: &str) -> Result<Vec<char>, RSignal> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if i + 2 < chars.len() && chars[i + 1] == '-' {
            let (lo, hi) = (chars[i], chars[i + 2]);
            if lo > hi {
                return Err(EvalError::Condition(format!(
                    "decreasing range specification ('{lo}-{hi}')"
                ))
                .into());
            }
            out.extend((lo as u32..=hi as u32).filter_map(char::from_u32));
            i += 3;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    Ok(out)
}

pub fn chartr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let mut spec = |value, label| -> Result<_, RSignal> {
        let Some(RObject::String(values)) = heap.object(value) else {
            return Err(EvalError::Condition(format!("invalid '{label}' argument")).into());
        };
        let Some(&id) = values
            .first()
            .filter(|&&id| interner.string_bytes(id) != b"\0NA")
        else {
            return Err(EvalError::Condition(format!("invalid '{label}' argument")).into());
        };
        if values.len() > 1 {
            signal_warning(
                heap,
                interner,
                &format!(
                    "argument '{label}' has length > 1 and only the first element will be used"
                ),
                caller_env,
            )?;
        }
        Ok(id)
    };
    let old = spec(operands[0], "old")?;
    let new = spec(operands[1], "new")?;
    let old_chars = chartr_spec(&interner.utf8_text(old))?;
    let new_chars = chartr_spec(&interner.utf8_text(new))?;
    if old_chars.len() > new_chars.len() {
        return Err(EvalError::Condition("'old' is longer than 'new'".to_string()).into());
    }
    // GNU fills its translation table in spec order, so a repeated `old`
    // character maps to its last partner.
    let mut table: std::collections::HashMap<char, char> = std::collections::HashMap::new();
    for (o, n) in old_chars.iter().zip(&new_chars) {
        table.insert(*o, *n);
    }
    let vals = transform_strings(heap, interner, operands[2]).map_err(RSignal::from)?;
    let out: Vec<_> = vals
        .iter()
        .map(|v| {
            let bytes = interner.string_bytes(*v);
            if bytes == b"\0NA" {
                return *v;
            }
            // A latin1-marked input translates its decoded characters and
            // answers UTF-8, exactly as GNU's chartr translates through
            // the UTF-8 lane in a UTF-8 session.
            if interner.enc_mark(*v) == r_core::intern::EncMark::Latin1 {
                let text: String = bytes
                    .iter()
                    .map(|&b| {
                        let c = b as char;
                        table.get(&c).copied().unwrap_or(c)
                    })
                    .collect();
                return interner.intern_string_marked(&text, r_core::intern::EncMark::Utf8);
            }
            let mark = interner.enc_mark(*v);
            let text = interner.string_text(*v).to_string();
            let translated: String = text
                .chars()
                .map(|c| table.get(&c).copied().unwrap_or(c))
                .collect();
            if mark == r_core::intern::EncMark::Utf8 {
                interner.intern_string_marked(&translated, mark)
            } else {
                interner.intern_string(&translated)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// trimws — whitespace stripping at both margins, NA propagating.
pub fn trimws_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let vals = transform_strings(heap, interner, operands[0]).map_err(RSignal::from)?;
    let out: Vec<_> = vals
        .iter()
        .map(|v| {
            let text = interner.string_text(*v).to_string();
            if text == "\0NA" {
                interner.intern_string("\0NA")
            } else {
                interner.intern_string(text.trim())
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

// Match character.c's five right-to-left passes. Keep word boundaries
// until the final pass, even when they no longer count toward the width.
fn abbreviate_text(text: &str, width: usize, classes: bool) -> String {
    const VOWELS: &str = "aeiouàáâãäåèéêëìíîïòóôõöøùúûüýāăąēĕėęěĩīĭįıōŏőũūŭůűų";
    let mut chars: Vec<_> = text.chars().collect();
    let mut needed = chars
        .iter()
        .filter(|c| !c.is_whitespace())
        .count()
        .saturating_sub(width);
    for pass in (if classes { 0 } else { 4 })..5 {
        if needed == 0 {
            break;
        }
        let mut word_end = true;
        // Compact each pass once. Removing characters individually can
        // move a long suffix once per character.
        let mut write = chars.len();
        for i in (0..chars.len()).rev() {
            let c = chars[i];
            let initial = i == 0 || chars[i - 1].is_whitespace();
            let remove = needed > 0
                && !initial
                && !c.is_whitespace()
                && match pass {
                    0 => word_end && VOWELS.contains(c),
                    1 => VOWELS.contains(c),
                    2 => word_end && c.is_lowercase(),
                    3 => c.is_lowercase(),
                    _ => true,
                };
            if remove {
                needed -= 1;
            } else {
                write -= 1;
                chars[write] = c;
                word_end = c.is_whitespace();
            }
        }
        chars.drain(..write);
    }
    if chars.len() > width {
        let mut first = true;
        chars.retain(|c| std::mem::take(&mut first) || !c.is_whitespace());
    }
    chars.into_iter().collect()
}

pub fn abbreviate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let input = operands[0];
    let Some(RObject::String(values)) = heap.object(input) else {
        return Err(EvalError::TypeError("the first argument must be a character vector").into());
    };
    let width = coercion::first_as_integer(heap, operands[1]);
    if width == r_core::object::NA_INTEGER {
        return Err(EvalError::TypeError("invalid 'minlength' argument").into());
    }
    let width = width.max(0) as usize;
    let classes = logical_or_na(heap, operands[2])
        .ok_or(EvalError::TypeError("invalid 'use.classes' argument"))?;
    let mut warn = false;
    let mut out = Vec::with_capacity(values.len());
    for &id in values {
        let text = interner.utf8_text(id);
        if text == "\0NA" || text.chars().count() <= width {
            out.push(id);
        } else {
            warn |= !text.is_ascii();
            out.push(interner.intern_string(&abbreviate_text(&text, width, classes)));
        }
    }
    if warn && classes {
        signal_warning(
            heap,
            interner,
            "abbreviate used with non-ASCII chars",
            caller_env,
        )?;
    }
    let result = heap.alloc(RObject::String(out));
    copy_shallow_attributes(heap, input, result);
    Ok(result)
}

pub(in crate::primitives) fn substr_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() < 2 || raw.len() > 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    use r_core::intern::{EncMark, InternedStr};
    use r_core::locale::NativeEncoding;
    let roots = heap.eval.eval_roots.frame();
    let mut operands = Vec::new();
    for expr in &raw {
        let v = roots.protect(eval(heap, interner, *expr, caller_env)?);
        operands.push(roots.protect(force_if_promise(heap, interner, v)?));
    }
    let count = match heap.object(operands[0]) {
        Some(RObject::String(ids)) => ids.len(),
        _ => 0,
    };
    let starts = numerics_of(heap, operands[1]).map_err(RSignal::from)?;
    // GNU drops a NULL stop in the closure; the two-argument
    // internal form uses INT_MAX as the end exactly as do_substr.
    let stops = if operands.len() == 3 && operands[2] != ValueId::NIL {
        numerics_of(heap, operands[2]).map_err(RSignal::from)?
    } else {
        vec![i32::MAX as f64]
    };
    if starts.is_empty() || stops.is_empty() {
        return Err(EvalError::TypeError("invalid substring arguments").into());
    }
    let too_large = |_| EvalError::TypeError("allocation is too large");
    heap.check_allocation(count, size_of::<InternedStr>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(too_large)?;
    let shape = heap.reserve_diagnostic(out.capacity() * size_of::<InternedStr>())?;
    let na = interner.intern_string("\0NA");
    let limit = lookup_option(heap, interner, "warning.length")
        .and_then(|v| match heap.object(v) {
            Some(RObject::Integer(v)) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(1000)
        .clamp(100, 8170) as usize
        - 1;
    for index in 0..count {
        let Some(RObject::String(ids)) = heap.object(operands[0]) else {
            unreachable!()
        };
        let id = ids[index];
        let start = starts[index % starts.len()];
        let stop = stops[index % stops.len()];
        if id == na || start.is_nan() || stop.is_nan() {
            out.push(na);
            continue;
        }
        let lo = (start as usize).saturating_sub(1);
        let hi = stop as usize;
        if lo >= hi {
            out.push(interner.intern_string(""));
            continue;
        }
        let mark = interner.enc_mark(id);
        let bytes = interner.string_bytes(id);
        // regmatches uses these offsets to feed gregexec. In a single-byte
        // locale an unmarked native string is indexed by byte even when its
        // storage also happens to be valid UTF-8.
        let multibyte = mark == EncMark::Utf8
            || (mark == EncMark::Unknown && heap.io.native_encoding == NativeEncoding::Utf8);
        let slice = if multibyte {
            let text = match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) if mark == EncMark::Utf8 => {
                    return Err(EvalError::Condition(format!(
                        "invalid multibyte string, element {}",
                        index + 1
                    ))
                    .into());
                }
                Err(_) => {
                    let first = bytes
                        .utf8_chunks()
                        .next()
                        .expect("invalid UTF-8 has a chunk")
                        .valid();
                    if first.chars().count() < hi {
                        return Err(strtrim::malformed(heap, &bytes[first.len()..], limit).into());
                    }
                    first
                }
            };
            let boundary = |n| {
                text.char_indices()
                    .nth(n)
                    .map_or(text.len(), |(offset, _)| offset)
            };
            &bytes[boundary(lo)..boundary(hi)]
        } else {
            &bytes[lo.min(bytes.len())..hi.min(bytes.len())]
        };
        if slice.len() == bytes.len() {
            out.push(id);
            continue;
        }
        // Only copy the selected span, never the whole source or a vector
        // of every character. Admit the copy while the interner retains it.
        heap.check_allocation(slice.len(), 1)?;
        let mut piece = Vec::new();
        piece.try_reserve_exact(slice.len()).map_err(too_large)?;
        piece.extend_from_slice(slice);
        out.push(interner.intern_bytes_marked_checked(heap, &piece, mark, piece.capacity())?);
    }
    drop(shape);
    let mut result = heap.alloc(RObject::String(out));
    // GNU's attribute propagation exactly — the whole attribute
    // chain rides the extraction untouched, the encoding marks
    // carried per-element on the CHARSXPs themselves.
    let source_chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut chain_entries: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = source_chain;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    chain_entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    for (attr_name, av) in chain_entries {
        result = copy_with_attrib(heap, interner, result, &attr_name, av).map_err(RSignal::from)?;
    }
    Ok(result)
}

#[cfg(test)]
mod casing_tests {
    use super::*;

    #[test]
    fn malformed_input_only_allocates_the_visible_diagnostic_and_overflow_byte() {
        let mut session = crate::session::Session::new();
        let input = [0xff; 32_768];
        let base = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(base + 8169);
        assert!(casing_message(&session.heap, &input).is_err());
        session.heap.limits.memory_cap_bytes = Some(base + 8170);
        let msg = casing_message(&session.heap, &input).unwrap();
        assert_eq!(msg.len(), 8170);
        assert!(msg.starts_with(b"invalid input '"));
        assert_eq!(msg.last(), Some(&0xff));
        assert_eq!(
            casing_message(&session.heap, b"a\xff").unwrap(),
            b"invalid input 'a\xff' in 'utf8towcs'"
        );
    }
}
