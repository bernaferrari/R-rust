use super::common::STRING_ELEMENT_BYTES;
use super::grep::regex_subject_ids;
use super::gsub_bytes::{
    ByteReplacement, BytesReplacementMode, ReplacementOutput, SubstitutionEncoding,
    SubstitutionInput, bytes_regex_is_literal, escape_literal_bytes_regex,
    expand_tre_replacement_bytes, posix_bytes_substitute, regex_bytes_substitute,
    regex_scalar_operand_id, translate_posix_classes,
};
use super::*;

/// A single positive ASCII bracket expression needs no capture state.
/// Restrict ranges to one alphabet or digits. Leave escapes, negation,
/// collating elements and all other quantifiers to the regular engines.
struct AsciiClass {
    members: [bool; 128],
    repeat: bool,
}

impl AsciiClass {
    fn parse(pattern: &str) -> Option<Self> {
        let repeat = pattern.ends_with('+');
        let body = pattern
            .strip_suffix('+')
            .unwrap_or(pattern)
            .strip_prefix('[')?
            .strip_suffix(']')?;
        if body.is_empty() || !body.is_ascii() {
            return None;
        }
        let mut members = [false; 128];
        let mut bytes = body.bytes().peekable();
        while let Some(lo) = bytes.next() {
            if !lo.is_ascii_alphanumeric() && !matches!(lo, b'_' | b' ' | b'.' | b',') {
                return None;
            }
            let hi = if bytes.next_if_eq(&b'-').is_some() {
                let hi = bytes.next()?;
                if hi < lo
                    || !(lo.is_ascii_digit() && hi.is_ascii_digit()
                        || lo.is_ascii_lowercase() && hi.is_ascii_lowercase()
                        || lo.is_ascii_uppercase() && hi.is_ascii_uppercase())
                {
                    return None;
                }
                hi
            } else {
                lo
            };
            members[lo as usize..=hi as usize].fill(true);
        }
        Some(Self { members, repeat })
    }

    fn find(&self, text: &str, cursor: usize) -> Option<(usize, usize)> {
        let member = |b: &u8| self.members[*b as usize];
        let bytes = text.as_bytes();
        let start = cursor + bytes[cursor..].iter().position(member)?;
        let mut end = start + 1;
        if self.repeat {
            end += bytes[end..]
                .iter()
                .position(|b| !member(b))
                .unwrap_or(bytes.len() - end);
        }
        Some((start, end))
    }
}

pub fn gsub_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 7, &roots)?;
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let (ignore_case, perl) = fixed_flags(heap, interner, caller_env, fixed, ignore_case, perl)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    let replacement_id =
        regex_scalar_operand_id(heap, interner, operands[1], "replacement", caller_env)?;
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let subjects = regex_subject_ids(heap, operands[2]);
    heap.check_allocation(subjects.len(), STRING_ELEMENT_BYTES)?;
    if interner.string_bytes(pattern_id) == b"\0NA" {
        let value = heap.alloc(RObject::String(vec![pattern_id; subjects.len()]));
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    // GNU selects one encoding for pattern, replacement and all inputs.
    // Explicit byte matching preserves unmatched originals. A changed
    // result is marked as bytes only when some operand had that mark.
    let native = heap.io.native_encoding;
    let all = [pattern_id, replacement_id]
        .into_iter()
        .chain(subjects.iter().copied());
    let marked = all
        .clone()
        .any(|id| interner.enc_mark(id) == EncMark::Bytes);
    let ascii = all.clone().all(|id| interner.string_bytes(id).is_ascii());
    let utf8 = !fixed && native == NativeEncoding::Utf8
        || all.clone().any(|id| {
            interner.enc_mark(id) == EncMark::Utf8
                || (native != NativeEncoding::Latin1 && interner.enc_mark(id) == EncMark::Latin1)
        });
    let use_bytes = use_bytes || marked || (!ascii && !utf8 && native != NativeEncoding::Utf8);
    let encoding = if use_bytes {
        SubstitutionEncoding::Bytes
    } else if !utf8 {
        SubstitutionEncoding::Native
    } else if fixed || perl {
        SubstitutionEncoding::Utf8
    } else {
        SubstitutionEncoding::Wide
    };
    encoding.validate(
        heap,
        interner,
        pattern_id,
        SubstitutionInput::Pattern,
        caller_env,
    )?;
    encoding.validate(
        heap,
        interner,
        replacement_id,
        SubstitutionInput::Replacement,
        caller_env,
    )?;
    let (originals, _ids) = subject_snapshot(heap, operands[2])?;
    let output_ids =
        heap.reserve_workspace(originals.len().saturating_mul(STRING_ELEMENT_BYTES))?;
    let byte_replacement = ByteReplacement {
        id: replacement_id,
        mark: if marked {
            EncMark::Bytes
        } else {
            EncMark::Unknown
        },
    };
    let (pattern_raw, _pattern_raw_charge) = position_text(heap, interner, pattern_id, use_bytes)?;
    let (replacement, _replacement_charge) =
        position_text(heap, interner, replacement_id, use_bytes)?;
    if !fixed {
        regex_workspace_guard(&pattern_raw)?;
    }
    // GNU validates an empty fixed pattern before allocating the answer,
    // so even character(0) input and an NA replacement raise the same
    // zero-length error rather than propagating their usual result.
    if fixed && pattern_raw.is_empty() {
        return Err(EvalError::Condition("zero-length pattern".to_string()).into());
    }
    // GNU's useBytes path scans native bytes rather than translating
    // the subject through UTF-8. Literal fixed patterns — and regexes with
    // no ERE metacharacters, whose meaning is exactly the same literal —
    // can use the byte-mapped regex backend without changing the match
    // semantics. Invalid native bytes therefore survive substitution
    // byte-for-byte instead of becoming U+FFFD.
    if use_bytes && !perl {
        let pattern_bytes = interner.string_bytes(pattern_id);
        if fixed || (!ignore_case && bytes_regex_is_literal(pattern_bytes)) {
            let _literal_charge;
            let escaped;
            let regex_text = if fixed {
                _literal_charge = heap.reserve_workspace(pattern_bytes.len().saturating_mul(2))?;
                escaped = escape_literal_bytes_regex(pattern_bytes);
                &escaped
            } else {
                &pattern_raw
            };
            let re = compile_perl(heap, regex_text, ignore_case, true)?;
            let mode = if fixed {
                BytesReplacementMode::Fixed
            } else {
                BytesReplacementMode::Tre
            };
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                byte_replacement,
                &originals,
                op,
                mode,
            )?;
            drop(output_ids);
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        // Anchored/repeated EREs such as summary.data.frame's `^ +` are
        // not literals, yet GNU still scans them byte-wise under useBytes.
        // The tagged-NFA POSIX engine covers that subset directly in the
        // byte-mapped coordinate system, including case variants.
        if !fixed {
            validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
            if r_core::regex::SessionPattern::supports_captures(heap, &pattern_raw)? {
                let out = posix_bytes_substitute(
                    heap,
                    interner,
                    &pattern_raw,
                    ignore_case,
                    byte_replacement,
                    &originals,
                    op,
                )?;
                drop(output_ids);
                let value = heap.alloc(RObject::String(out));
                copy_shallow_attributes(heap, operands[2], value);
                return Ok(value);
            }
        }
    }
    if perl && !fixed {
        if use_bytes {
            let re = compile_perl_with_report(
                heap,
                interner,
                &pattern_raw,
                ignore_case,
                true,
                caller_env,
            )?;
            let out = regex_bytes_substitute(
                (heap, caller_env),
                interner,
                &re,
                byte_replacement,
                &originals,
                op,
                BytesReplacementMode::Perl,
            )?;
            drop(output_ids);
            let value = heap.alloc(RObject::String(out));
            copy_shallow_attributes(heap, operands[2], value);
            return Ok(value);
        }
        let re =
            compile_perl_with_report(heap, interner, &pattern_raw, ignore_case, ascii, caller_env)?;
        let mut out = Vec::with_capacity(originals.len());
        for (element, original) in originals.iter().enumerate() {
            encoding.validate(
                heap,
                interner,
                *original,
                SubstitutionInput::Subject(element),
                caller_env,
            )?;
            let (text, _text_charge) = position_text(heap, interner, *original, false)?;
            if text == "\0NA" {
                out.push(*original);
                continue;
            }
            let mut result = ReplacementOutput::default();
            let mut copied = 0;
            let mut cursor = 0;
            let mut last_end = None;
            let mut missing = false;
            while cursor <= text.len() {
                heap.check_numerical_limits()?;
                let Some(caps) =
                    re.reported(text.as_str(), cursor, element, heap, interner, caller_env)?
                else {
                    break;
                };
                let m = caps
                    .get(0)
                    .ok_or(EvalError::TypeError("invalid match offsets"))?;
                if Some(m.end()) != last_end {
                    if replacement == "\0NA" {
                        missing = true;
                        break;
                    }
                    result.append(heap, &text.as_bytes()[copied..m.start()])?;
                    result.expand(heap, &replacement, &caps)?;
                    copied = m.end();
                    last_end = Some(m.end());
                    if op == SUB_FN {
                        break;
                    }
                }
                if m.start() != m.end() {
                    cursor = m.end()
                } else if m.end() < text.len() {
                    cursor = text.ceil_char_boundary(m.end() + 1)
                } else {
                    break;
                }
            }
            result.append(heap, &text.as_bytes()[copied..])?;
            out.push(if missing {
                interner.intern_string("\0NA")
            } else if last_end.is_none() {
                *original
            } else {
                result.store(heap, interner, EncMark::Utf8)?
            });
        }
        drop(output_ids);
        let value = heap.alloc(RObject::String(out));
        copy_shallow_attributes(heap, operands[2], value);
        return Ok(value);
    }
    if !fixed {
        validate_tre_pattern(heap, interner, &pattern_raw, caller_env)?;
    }
    // Wide TRE and UTF-8 fixed replacements produce UTF-8 bytes. The
    // interner clears the mark for ASCII. Unchanged subjects keep their ID.
    let output_mark = match encoding {
        SubstitutionEncoding::Wide | SubstitutionEncoding::Utf8 => EncMark::Utf8,
        SubstitutionEncoding::Native => EncMark::Unknown,
        SubstitutionEncoding::Bytes => byte_replacement.mark,
    };
    let replacement_is_na = replacement == "\0NA";
    // Keep the full subject for every search. Starting a new regular
    // expression on each suffix would make ^ match after the first hit.
    // POSIX alternatives compete for the longest match at the first
    // matching position. Keep the tagged engine's capture boundaries for
    // replacement references, including when the prefix is multibyte.
    // The fallback engine uses Unicode decimal digits and whitespace.
    // TRE's class escapes follow GNU's locale-specific wctype tables.
    let class_escape = pattern_raw.as_bytes().windows(2).any(|pair| {
        matches!(
            pair,
            [
                b'\\',
                b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'<' | b'>' | b'b' | b'B'
            ]
        )
    });
    let tagged = !fixed
        && (pattern_raw.contains('|') || pattern_raw.contains("[:") || class_escape || ignore_case)
        && r_core::regex::SessionPattern::supports_captures(heap, &pattern_raw)?;
    let ascii_fold = ignore_case && use_bytes;
    let class = if ascii && !fixed && !ignore_case && !replacement.contains('\\') {
        AsciiClass::parse(&pattern_raw)
    } else {
        None
    };
    let fancy = if fixed || tagged || class.is_some() {
        None
    } else {
        let _pattern_fold;
        let folded;
        let _translation = admission::scan(heap, &pattern_raw)?;
        let source = translate_posix_classes(if ascii_fold {
            _pattern_fold = heap.reserve_workspace(pattern_raw.len())?;
            folded = pattern_raw.to_ascii_lowercase();
            &folded
        } else {
            &pattern_raw
        });
        Delegate::build(heap, &source, ignore_case && !use_bytes, false)?.ok()
    };
    let fallback = (!fixed && fancy.is_none() && class.is_none())
        .then(|| {
            if tagged {
                r_core::regex::SessionPattern::captures_with_case(heap, &pattern_raw, ignore_case)
            } else {
                r_core::regex::SessionPattern::search_with_case(heap, &pattern_raw, ignore_case)
            }
        })
        .transpose()?;
    // When replacement text has no escapes, only the whole match is
    // needed. Avoid constructing capture locations for every occurrence.
    let literal_replacement = !replacement.contains('\\');
    let mut result = ReplacementOutput::default();
    let mut out = Vec::with_capacity(originals.len());
    for (element, original) in originals.into_iter().enumerate() {
        encoding.validate(
            heap,
            interner,
            original,
            SubstitutionInput::Subject(element),
            caller_env,
        )?;
        let converted;
        let ascii = interner.shared_ascii(original);
        let text = if let Some(text) = &ascii {
            text.as_ref()
        } else {
            converted = position_text(heap, interner, original, use_bytes)?;
            converted.0.as_str()
        };
        if text == "\0NA" {
            out.push(original);
            continue;
        }
        let folded;
        let _folded;
        let hay = if ascii_fold {
            _folded = heap.reserve_workspace(text.len())?;
            folded = text.to_ascii_lowercase();
            folded.as_str()
        } else {
            text
        };
        let mapped = if fallback.is_some() {
            let (chars, chars_charge) = wide_chars(heap, text)?;
            let (mut offsets, offset_charge) = workspace_vec(heap, chars.len().saturating_add(1))?;
            offsets.extend(text.char_indices().map(|(i, _)| i));
            offsets.push(text.len());
            Some((chars, offsets, chars_charge, offset_charge))
        } else {
            None
        };
        result.reset();
        let mut cursor = 0usize;
        let mut last_end = None;
        while cursor <= text.len() {
            if (cursor != 0 || element.is_multiple_of(256)) && cursor.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let mut captures = [None; 10];
            let (start, end) = if let Some(class) = &class {
                let Some(span) = class.find(hay, cursor) else {
                    break;
                };
                span
            } else if let Some(re) = &fancy {
                if literal_replacement {
                    let Some(found) = re.find_from_pos(hay, cursor).map_err(|_| {
                        EvalError::Condition("regular expression is too complex".into())
                    })?
                    else {
                        break;
                    };
                    (found.start(), found.end())
                } else {
                    let Some(found) = re.captures_from_pos(hay, cursor).map_err(|_| {
                        EvalError::Condition("regular expression is too complex".into())
                    })?
                    else {
                        break;
                    };
                    for (i, slot) in captures.iter_mut().enumerate().take(found.len()) {
                        *slot = found.get(i).map(|m| (m.start(), m.end()));
                    }
                    let Some(bounds) = captures[0] else {
                        break;
                    };
                    bounds
                }
            } else if let (Some(re), Some((chars, offsets, _, _))) = (&fallback, &mapped) {
                let from = offsets.partition_point(|&x| x < cursor);
                let (start, end) = if tagged {
                    let Some(found) = re
                        .find_captures(chars, from)
                        .map_err(|_| EvalError::TypeError("regular expression is too complex"))?
                    else {
                        break;
                    };
                    for (slot, span) in captures.iter_mut().zip(found.captures) {
                        *slot = span.map(|(a, b)| (offsets[a], offsets[b]));
                    }
                    (found.start, found.end)
                } else if let Some(bounds) = re.find(chars, from) {
                    bounds
                } else {
                    break;
                };
                (offsets[start], offsets[end])
            } else {
                let Some(pos) = hay[cursor..].find(&pattern_raw) else {
                    break;
                };
                (cursor + pos, cursor + pos + pattern_raw.len())
            };
            result.append(heap, &text.as_bytes()[cursor..start])?;
            // GNU suppresses a second replacement for an empty match
            // immediately after a nonempty match, but still advances.
            if last_end != Some(end) {
                last_end = Some(end);
                if replacement_is_na {
                    break;
                }
                if fixed || literal_replacement {
                    result.append(heap, replacement.as_bytes())?;
                } else {
                    expand_tre_replacement_bytes(
                        heap,
                        replacement.as_bytes(),
                        text.as_bytes(),
                        &captures,
                        &mut result,
                    )?;
                }
            }
            cursor = end;
            if op == SUB_FN || cursor == text.len() {
                break;
            }
            if start == end
                && let Some(ch) = text[cursor..].chars().next()
            {
                let next = cursor + ch.len_utf8();
                result.append(heap, &text.as_bytes()[cursor..next])?;
                cursor = next;
            }
        }
        out.push(if last_end.is_none() {
            original
        } else if replacement_is_na {
            interner.intern_string("\0NA")
        } else {
            result.append(heap, &text.as_bytes()[cursor..])?;
            result.store(heap, interner, output_mark)?
        });
    }
    drop(output_ids);
    let value = heap.alloc(RObject::String(out));
    copy_shallow_attributes(heap, operands[2], value);
    Ok(value)
}
