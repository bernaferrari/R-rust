//! Character counting, non-empty checks, prefix/suffix probes, and `strsplit`.

use super::super::*;
use super::coerce::{gnu_boolean_scalar, strings_of_value, transform_strings};
use super::strwrap::text_columns;

/// `nchar(x)` — character counts per element, integer output exactly GNU.
pub fn nchar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Internal contract: positional nchar(x, type, allowNA, keepNA).
    // The R wrapper supplies defaults; this primitive handles type resolution,
    // scalar validation, and keepNA behavior. nchar is an internal generic.
    if let Some(result) = try_method_dispatch(heap, interner, "nchar", args, caller_env)? {
        return Ok(result);
    }
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    if is_factor(heap, interner, operands[0]) {
        return Err(EvalError::TypeError("'nchar()' requires a character vector").into());
    }
    let type_len = match heap.object(operands[1]) {
        Some(RObject::String(vals)) => vals.len(),
        _ => 0,
    };
    if type_len != 1 {
        return Err(EvalError::TypeError("invalid 'type' argument").into());
    }
    let raw_type =
        string_operand(heap, interner, operands[1]).unwrap_or_else(|| "chars".to_string());
    // GNU's partial matching exactly — unique non-empty prefixes of the
    // three arrangements resolve, anything else the invalid-type error.
    let type_name = match raw_type.as_str() {
        t if !t.is_empty() && "chars".starts_with(t) => "chars",
        t if !t.is_empty() && "bytes".starts_with(t) => "bytes",
        t if !t.is_empty() && "width".starts_with(t) => "width",
        _ => return Err(EvalError::TypeError("invalid 'type' argument").into()),
    }
    .to_string();
    let allow_na = logical_or_na(heap, operands[2]).unwrap_or(false);
    let keep_raw = logical_or_na(heap, operands[3]);
    // GNU's default NA means TRUE for chars/bytes and FALSE for width;
    // explicit TRUE always preserves the missing count as NA, explicit
    // FALSE counts the two printed letters. NULL follows the type default.
    let keep_na = keep_raw.unwrap_or(type_name != "width");
    let mut strings = strings_of_value(heap, interner, operands[0]).map_err(RSignal::from)?;
    // Preserve NA positions from logical, integer, and real inputs as the
    // missing-value sentinel instead of the two-letter string "NA".
    let na_positions: Vec<bool> = match heap.object(operands[0]) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| v == r_core::object::NA_INTEGER)
            .collect(),
        Some(RObject::Real(vals)) => vals.iter().map(|v| v.is_nan()).collect(),
        _ => Vec::new(),
    };
    if !na_positions.is_empty() {
        let sentinel = interner.intern_string("\0NA");
        for (i, is_na) in na_positions.iter().enumerate() {
            if *is_na && i < strings.len() {
                strings[i] = sentinel;
            }
        }
    }
    // GNU's bytes barrier errors exactly — scanning first since the
    // count closure cannot propagate, the message naming the count or
    // width arrangement with the one-based element index.
    if type_name != "bytes" && !allow_na {
        for (ei, s) in strings.iter().enumerate() {
            if interner.string_text(*s) == "\0NA" {
                continue;
            }
            let is_bytes = matches!(interner.enc_mark(*s), r_core::intern::EncMark::Bytes);
            if is_bytes {
                let what = if type_name == "width" {
                    "width is not computable"
                } else {
                    "number of characters is not computable"
                };
                return Err(EvalError::Condition(format!(
                    "{} in \"bytes\" encoding, element {}",
                    what,
                    ei + 1
                ))
                .into());
            }
            // Unmarked strings containing invalid UTF-8 cannot be counted for
            // chars or width (allowNA returns NA instead). Latin-1 strings are
            // always countable because each byte represents one character.
            if !interner.string_is_valid_utf8(*s)
                && interner.enc_mark(*s) != r_core::intern::EncMark::Latin1
            {
                return Err(EvalError::Condition(format!(
                    "invalid multibyte string, element {}",
                    ei + 1
                ))
                .into());
            }
        }
    }
    let counts: Vec<i32> = strings
        .iter()
        .map(|s| {
            let text = interner.string_text(*s);
            // GNU: nchar of NA is NA in the character counts exactly as
            // the sentinel marks it, width answering the printed width
            // of the two letters exactly as GNU's width arrangement.
            if text == "\0NA" {
                return if keep_na {
                    r_core::object::NA_INTEGER
                } else {
                    2
                };
            }
            // GNU's bytes barrier exactly — bytes-encoded elements cannot
            // count characters or width, NA answering when allowNA
            // permits.
            let is_bytes = matches!(interner.enc_mark(*s), r_core::intern::EncMark::Bytes);
            if is_bytes && type_name != "bytes" {
                if allow_na {
                    return r_core::object::NA_INTEGER;
                }
                // GNU's bytes barrier errors exactly — the message naming
                // the count or width arrangement with the element index.
                return r_core::object::NA_INTEGER;
            }
            if type_name != "bytes"
                && !interner.string_is_valid_utf8(*s)
                && interner.enc_mark(*s) != r_core::intern::EncMark::Latin1
            {
                // allowNA reaching here exactly as GNU — the barrier
                // already errored otherwise.
                return r_core::object::NA_INTEGER;
            }
            // In Latin-1 encoding, each byte counts as one character of width 1
            // (for example, 0xFF is 'ÿ').
            if type_name != "bytes" && interner.enc_mark(*s) == r_core::intern::EncMark::Latin1 {
                return interner.string_bytes(*s).len() as i32;
            }
            match type_name.as_str() {
                "bytes" => interner.string_bytes(*s).len() as i32,
                "width" => text_columns(text, heap.io.native_encoding) as i32,
                _ => text.chars().count() as i32,
            }
        })
        .collect();
    let mut result = heap.alloc(RObject::Integer(counts));
    // GNU's attribute propagation exactly — names, dimensions and
    // dimnames ride the integer result untouched.
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, operands[0], attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

/// startsWith/endsWith — vectorized prefix and suffix probes.
pub fn startsendswith_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let (Some(RObject::String(xs)), Some(RObject::String(affixes))) =
        (heap.object(operands[0]), heap.object(operands[1]))
    else {
        return Err(EvalError::TypeError("non-character object(s)").into());
    };
    if xs.is_empty() || affixes.is_empty() {
        return Ok(heap.alloc(RObject::Logical(Vec::new())));
    }
    if xs
        .iter()
        .chain(affixes)
        .any(|&id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
    {
        return Err(EvalError::TypeError(
            "translating strings with \"bytes\" encoding is not allowed",
        )
        .into());
    }
    // Neither side has priority. Recycle both, translating Latin-1
    // before comparing against an equivalent UTF-8 prefix or suffix.
    let len = xs.len().max(affixes.len());
    heap.check_allocation(len, size_of::<i32>())?;
    let out = (0..len)
        .map(|i| {
            let text = interner.utf8_text(xs[i % xs.len()]);
            let affix = interner.utf8_text(affixes[i % affixes.len()]);
            if text == "\0NA" || affix == "\0NA" {
                return r_core::object::NA_INTEGER;
            }
            i32::from(if op == STARTSWITH {
                text.starts_with(affix.as_ref())
            } else {
                text.ends_with(affix.as_ref())
            })
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

/// strsplit(x, split, fixed) — GNU's list-of-pieces exactly: empty
/// split explodes into characters, fixed splits literally, otherwise
/// successive non-overlapping regex matches delimit the pieces.
pub fn strsplit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "split", "fixed", "perl", "useBytes"],
    )?;
    use r_core::intern::EncMark;
    let roots = heap.eval.eval_roots.frame();
    for &id in slots.iter().flatten() {
        roots.protect(id);
    }
    let flag = |slot: Option<ValueId>| {
        slot.map(|v| gnu_boolean_scalar(heap, interner, v))
            .transpose()
            .map(|v| v.unwrap_or(false))
    };
    let fixed = flag(slots[2])?;
    let perl = flag(slots[3])?;
    let use_bytes = flag(slots[4])?;
    let (_, perl) = regex::fixed_flags(heap, interner, caller_env, fixed, false, perl)?;
    let x = slots[0].unwrap_or(ValueId::NIL);
    if !matches!(heap.object(x), Some(RObject::String(_))) {
        return Err(EvalError::TypeError("non-character argument").into());
    }
    let (originals, _original_charge) = regex::subject_snapshot(heap, x)?;
    // The public wrapper coerces split to character, including logical NA.
    let delimiter = slots[1].unwrap_or(ValueId::NIL);
    let count = vector_length(heap, delimiter).unwrap_or(0);
    let _delimiter_charge = heap.reserve_workspace(
        count
            .max(4)
            .saturating_mul(size_of::<r_core::intern::InternedStr>()),
    )?;
    let mut delimiters = transform_strings(heap, interner, delimiter)?;
    if delimiters.is_empty() {
        delimiters.push(interner.intern_string(""));
    }
    let have_bytes = originals
        .iter()
        .chain(&delimiters)
        .any(|&id| interner.enc_mark(id) == EncMark::Bytes);
    use r_core::locale::NativeEncoding;
    let native = heap.io.native_encoding;
    // GNU chooses one encoding for the entire call, including delimiters.
    // A single-byte native locale must not decode unknown bytes as UTF-8.
    let utf8 = (!fixed && native == NativeEncoding::Utf8)
        || originals
            .iter()
            .chain(&delimiters)
            .any(|&id| match interner.enc_mark(id) {
                EncMark::Utf8 => true,
                EncMark::Latin1 => native != NativeEncoding::Latin1,
                _ => false,
            });
    let use_bytes = use_bytes || have_bytes || (!utf8 && native != NativeEncoding::Utf8);
    let wide = !use_bytes && !fixed && !perl;
    let mut warnings = 0;
    if !use_bytes {
        for (index, &id) in delimiters.iter().enumerate() {
            if interner.enc_mark(id) == EncMark::Latin1 || interner.string_is_valid_utf8(id) {
                continue;
            }
            let reason = if wide {
                regex::invalid_wide_input(heap, interner, id, caller_env)?;
                "invalid"
            } else if utf8 {
                "invalid UTF-8"
            } else {
                "invalid in this locale"
            };
            return Err(
                EvalError::Condition(format!("'split' string {} is {reason}", index + 1)).into(),
            );
        }
    }
    let (mut splits, _split_charge) = regex::workspace_vec(heap, delimiters.len())?;
    for &id in &delimiters {
        heap.check_numerical_limits()?;
        splits.push(regex::position_text(heap, interner, id, use_bytes)?);
    }
    if !fixed && !perl {
        // GNU compiles every delimiter, including a delimiter recycled
        // against no text or a missing text. Preserve warning order.
        for (split, _) in &splits {
            if !split.is_empty() && split != "\0NA" {
                regex_workspace_guard(split)?;
                regex::validate_tre_pattern(heap, interner, split, caller_env)?;
            }
        }
    }
    let pcre_bytes = use_bytes
        || (splits.iter().all(|(s, _)| s.is_ascii())
            && originals
                .iter()
                .all(|&id| interner.string_bytes(id).is_ascii()));
    let (mut regexes, _regex_charge) =
        regex::workspace_vec(heap, if perl && !fixed { splits.len() } else { 0 })?;
    if perl && !fixed {
        for (s, _) in &splits {
            regexes.push(if s == "\0NA" {
                None
            } else {
                Some(regex::compile_perl_with_report(
                    heap, interner, s, false, pcre_bytes, caller_env,
                )?)
            });
        }
    }
    let (mut elements, element_charge) = regex::workspace_vec(heap, originals.len())?;
    let mark = if use_bytes {
        if have_bytes {
            EncMark::Bytes
        } else {
            EncMark::Unknown
        }
    } else if utf8 {
        EncMark::Utf8
    } else {
        EncMark::Unknown
    };
    // Repeated short fields are common in delimited text. Verify the
    // entire field on every hit. Collisions only evict a cached handle.
    let mut recent = [None; 128];
    for (i, &original) in originals.iter().enumerate() {
        if i.is_multiple_of(256) {
            heap.check_numerical_limits()?;
        }
        let split = &splits[i % splits.len()].0;
        // A single ASCII separator cannot split a multibyte character.
        // Share the source and reserve the exact field count once.
        if fixed
            && split.len() == 1
            && let Some(text) = interner.shared_ascii(original)
            && text.as_ref() != "\0NA"
        {
            let sep = split.as_bytes()[0];
            // A short input has at most one field per byte. Collect its
            // handles on the stack, then allocate exactly the final length.
            // Long strings retain the checked, charged workspace path.
            let mut small = [original; 64];
            let mut used = 0;
            let wide = text.len() > small.len();
            let (mut ids, charge) = if wide {
                let count = text.bytes().filter(|&b| b == sep).count()
                    + usize::from(!text.ends_with(sep as char));
                let (ids, charge) = regex::workspace_vec(heap, count)?;
                (ids, Some(charge))
            } else {
                (Vec::new(), None)
            };
            let mut start = 0;
            for end in 0..=text.len() {
                if end != 0 && end.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                if end == text.len() {
                    if start == end {
                        break;
                    }
                } else if text.as_bytes()[end] != sep {
                    continue;
                }
                let field = &text[start..end];
                let key = field.as_bytes().first().copied().unwrap_or(0) as usize * 31
                    + field.as_bytes().last().copied().unwrap_or(0) as usize
                    + field.len();
                let slot = &mut recent[key % 128];
                let id = match *slot {
                    Some(id) if interner.string_bytes(id) == field.as_bytes() => id,
                    _ => {
                        let id = interner.intern_borrowed_text(heap, field)?;
                        *slot = Some(id);
                        id
                    }
                };
                if wide {
                    ids.push(id);
                } else {
                    small[used] = id;
                }
                used += 1;
                start = end + 1;
            }
            drop(charge);
            heap.check_allocation(used, regex::STRING_ELEMENT_BYTES)?;
            if !wide {
                ids = small[..used].to_vec();
            }
            elements.push(roots.protect(heap.alloc(RObject::String(ids))));
            continue;
        }
        let (text, _text_charge) = regex::position_text(heap, interner, original, use_bytes)?;
        if text == "\0NA" || split == "\0NA" {
            elements.push(roots.protect(heap.alloc(RObject::String(vec![originals[i]]))));
            continue;
        }
        if !use_bytes
            && interner.enc_mark(originals[i]) != EncMark::Latin1
            && !interner.string_is_valid_utf8(originals[i])
        {
            let reason = if wide && !split.is_empty() {
                regex::invalid_wide_input(heap, interner, originals[i], caller_env)?;
                "invalid"
            } else if utf8 {
                "invalid UTF-8"
            } else {
                "invalid in this locale"
            };
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is {reason}", i + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            let missing = interner.intern_string("\0NA");
            elements.push(roots.protect(heap.alloc(RObject::String(vec![missing]))));
            continue;
        }
        let mut pieces = regex::SplitPieces::default();
        if split.is_empty() {
            for (at, ch) in text.char_indices() {
                pieces.push(
                    heap,
                    interner,
                    &text[at..at + ch.len_utf8()],
                    use_bytes,
                    mark,
                )?;
            }
        } else if let Some(Some(re)) = regexes.get(i % splits.len()) {
            if let Some(ids) = re.split_code_units(&text, i, heap, interner, caller_env)? {
                elements.push(roots.protect(heap.alloc(RObject::String(ids))));
                continue;
            }
            // A lookbehind cannot inspect bytes consumed by a previous match.
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let (stop, next) = match re.find_delimiter(rest, i, heap, interner, caller_env)? {
                    None => (rest.len(), rest.len()),
                    Some(m) if m.end() == 0 => {
                        let size = rest.ceil_char_boundary(1);
                        (size, size)
                    }
                    Some(m) => (m.start(), m.end()),
                };
                pieces.push(heap, interner, &rest[..stop], use_bytes, mark)?;
                rest = &rest[next..];
            }
        } else if fixed {
            for field in text.split_terminator(split.as_str()) {
                pieces.push(heap, interner, field, use_bytes, mark)?;
            }
        } else {
            // Each suffix is a fresh input for ^. Project disjoint character
            // spans back to borrowed UTF-8 slices without an offset table.
            let pattern = r_core::regex::SessionPattern::search(heap, split)?;
            let (chars, _wide_charge) = regex::wide_chars(heap, &text)?;
            let mut rest = chars.as_slice();
            let mut source = text.as_str();
            while !rest.is_empty() {
                let (start, end) = match pattern.find(rest, 0) {
                    Some((0, 0)) => (1, 1),
                    Some(span) => span,
                    None => (rest.len(), rest.len()),
                };
                let stop = rest[..start].iter().map(|c| c.len_utf8()).sum::<usize>();
                let next = stop + rest[start..end].iter().map(|c| c.len_utf8()).sum::<usize>();
                pieces.push(heap, interner, &source[..stop], use_bytes, mark)?;
                source = &source[next..];
                rest = &rest[end..];
            }
        }
        let ids = pieces.finish(heap)?;
        elements.push(roots.protect(heap.alloc(RObject::String(ids))));
    }
    drop(element_charge);
    heap.check_allocation(elements.len(), 8)?;
    let result = roots.protect(heap.alloc(RObject::List(elements)));
    if let Some(names) = slots[0].and_then(|x| get_attrib(heap, interner, x, "names")) {
        arithmetic::install_attribute_in_place(heap, interner, result, "names", names);
    }
    Ok(result)
}

pub(in crate::primitives) fn nzchar_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_nzchar: factors are rejected, other vectors coerce to
    // character (lists elementwise), names are dropped, and NA answers TRUE
    // unless keepNA = TRUE, which keeps it NA.
    let tagged = raw_args_tagged(heap, args);
    let mut x = ValueId::NIL;
    let mut keep_na = false;
    let mut position = 0usize;
    for (expr, tag) in tagged {
        let value = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let tag_name = pairlist_tag_text(heap, interner, tag);
        if tag_name == "keepNA" || (tag_name.is_empty() && position == 1) {
            keep_na =
                matches!(heap.object(value), Some(RObject::Logical(v)) if v.first() == Some(&1));
        } else if tag_name.is_empty() || tag_name == "x" {
            x = value;
        }
        if tag_name.is_empty() {
            position += 1;
        }
    }
    if class_contains(heap, interner, x, "factor") {
        return Err(
            EvalError::Condition("'nzchar()' requires a character vector".to_string()).into(),
        );
    }
    let texts: Vec<Option<bool>> = match heap.object(x).cloned() {
        Some(RObject::List(items)) => items
            .iter()
            .map(|&item| {
                strings_of_value(heap, interner, item)
                    .ok()
                    .and_then(|v| v.first().copied())
                    .map(|s| {
                        let bytes = interner.string_bytes(s);
                        (bytes != b"\0NA").then_some(!bytes.is_empty())
                    })
                    .unwrap_or(Some(true))
            })
            .collect(),
        Some(RObject::Nil) | None => Vec::new(),
        // Atomic NA coerces to NA_STRING (NaN stays the text "NaN").
        Some(RObject::Logical(v) | RObject::Integer(v)) => v
            .iter()
            .map(|&x| (x != r_core::object::NA_INTEGER).then_some(true))
            .collect(),
        Some(RObject::Real(v)) => v
            .iter()
            .map(|&x| (x.to_bits() != r_core::object::NA_REAL_BITS).then_some(true))
            .collect(),
        _ => strings_of_value(heap, interner, x)
            .map_err(RSignal::from)?
            .iter()
            .map(|&s| {
                let bytes = interner.string_bytes(s);
                (bytes != b"\0NA").then_some(!bytes.is_empty())
            })
            .collect(),
    };
    let out: Vec<i32> = texts
        .into_iter()
        .map(|t| match t {
            Some(nonempty) => nonempty as i32,
            None if keep_na => r_core::object::NA_INTEGER,
            None => 1,
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}
