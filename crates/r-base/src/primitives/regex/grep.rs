use super::common::{STRING_ELEMENT_BYTES, result_attribute};
use super::gsub_bytes::regex_scalar_operand_id;
use super::positions::{WideSubstitution, tre_wide_substitution};
use super::*;

pub(super) fn regex_subject_ids(heap: &Heap, value: ValueId) -> &[r_core::intern::InternedStr] {
    match heap.object(value) {
        Some(RObject::String(ids)) => ids,
        _ => &[],
    }
}

pub(in crate::primitives) fn fixed_flags(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    fixed: bool,
    ignore_case: bool,
    perl: bool,
) -> Result<(bool, bool), RSignal> {
    if !fixed {
        return Ok((ignore_case, perl));
    }
    for (enabled, flag) in [(ignore_case, "ignore.case"), (perl, "perl")] {
        if enabled {
            signal_warning(
                heap,
                interner,
                &format!("argument '{flag} = TRUE' will be ignored"),
                caller_env,
            )?;
        }
    }
    Ok((false, false))
}

/// grep/grepl internal — positional exactly as GNU:
/// (pattern, x, ignore.case, value, perl, fixed, useBytes, invert).
pub fn grep_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    logical: bool,
) -> EvalResult {
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 8, &roots)?;
    let x_arg = operands[1];
    let ignore_case = gnu_boolean_scalar(heap, interner, operands[2]).map_err(RSignal::from)?;
    let value_mode = gnu_boolean_scalar(heap, interner, operands[3]).map_err(RSignal::from)?;
    let perl = gnu_boolean_scalar(heap, interner, operands[4]).map_err(RSignal::from)?;
    let fixed = gnu_boolean_scalar(heap, interner, operands[5]).map_err(RSignal::from)?;
    let use_bytes = gnu_boolean_scalar(heap, interner, operands[6]).map_err(RSignal::from)?;
    let invert = gnu_boolean_scalar(heap, interner, operands[7]).map_err(RSignal::from)?;
    let (ignore_case, perl) = fixed_flags(heap, interner, caller_env, fixed, ignore_case, perl)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    let (subjects, _subject_charge) = subject_snapshot(heap, x_arg)?;

    // GNU's NA-pattern rule: grep/grepl answer one missing value per
    // input element regardless of mode; value=TRUE is a character missing
    // vector rather than a selection.
    if interner.string_bytes(pattern_id) == b"\0NA" {
        heap.check_allocation(
            subjects.len(),
            if value_mode && !logical {
                STRING_ELEMENT_BYTES
            } else {
                size_of::<i32>()
            },
        )?;
        if logical {
            return Ok(heap.alloc(RObject::Logical(vec![
                r_core::object::NA_INTEGER;
                subjects.len()
            ])));
        }
        if value_mode {
            let sentinel = interner.intern_string("\0NA");
            let out = heap.alloc(RObject::String(vec![sentinel; subjects.len()]));
            if let Some(names) = get_attrib(heap, interner, x_arg, "names") {
                return result_attribute(heap, interner, out, "names", names)
                    .map_err(RSignal::from);
            }
            return Ok(out);
        }
        return Ok(heap.alloc(RObject::Integer(vec![
            r_core::object::NA_INTEGER;
            subjects.len()
        ])));
    }

    // GNU do_grep chooses an encoding for the entire input. Byte marks
    // suppress translation for all subjects. Validate before creating any
    // lossy display string, or a malformed suffix can still match a prefix.
    let native = heap.io.native_encoding;
    let all = std::iter::once(&pattern_id).chain(&subjects);
    let use_bytes = use_bytes
        || all
            .clone()
            .any(|&id| interner.enc_mark(id) == EncMark::Bytes);
    let utf8 = !use_bytes
        && ((!fixed && native == NativeEncoding::Utf8)
            || all.clone().any(|&id| {
                interner.enc_mark(id) == EncMark::Utf8
                    || (native != NativeEncoding::Latin1
                        && interner.enc_mark(id) == EncMark::Latin1)
            }));
    let wide = utf8 && !fixed && !perl;
    let reason = if wide {
        "invalid"
    } else if utf8 {
        "invalid UTF-8"
    } else {
        "invalid in this locale"
    };
    let invalid = |interner: &SymbolInterner, id| {
        !use_bytes
            && tre_wide_substitution(interner, id, native)
                .is_some_and(|mode| wide || matches!(mode, WideSubstitution::Utf8))
    };
    if invalid(interner, pattern_id) {
        if wide {
            invalid_wide_input(heap, interner, pattern_id, caller_env)?;
        }
        return Err(EvalError::Condition(format!("regular expression is {reason}")).into());
    }
    // Without a marked argument or multibyte locale, GNU calls
    // tre_regcompb/tre_regexecb on the original native bytes.
    let tre_bytes = !fixed && !perl && !wide;
    let (pattern, _pattern_charge) =
        position_text(heap, interner, pattern_id, use_bytes || tre_bytes)?;
    let has_refs = if !fixed && !perl {
        regex_workspace_guard(&pattern)?;
        validate_tre_pattern(heap, interner, &pattern, caller_env)?;
        matches!(
            r_core::regex::SessionPattern::validate(heap, &pattern)?,
            Ok(true)
        )
    } else {
        false
    };
    let mut backrefs = has_refs
        .then(|| r_core::regex::BackrefPattern::new(heap, &pattern, ignore_case, wide))
        .transpose()?;
    let extensions = !fixed
        && !perl
        && !has_refs
        && !r_core::regex::SessionPattern::supports_captures(heap, &pattern)?;
    let extended = if extensions {
        let _expanded = admission::scan(heap, &pattern)?;
        Delegate::build(
            heap,
            &r_core::regex::expand_posix_classes(&pattern),
            ignore_case,
            false,
        )?
        .ok()
    } else {
        None
    };
    let posix = (!fixed && !perl && !has_refs && extended.is_none())
        .then(|| r_core::regex::SessionPattern::search_with_case(heap, &pattern, ignore_case))
        .transpose()?;
    let compiled = if perl && !fixed {
        let pcre_bytes = use_bytes
            || (pattern.is_ascii()
                && subjects
                    .iter()
                    .all(|&id| interner.string_bytes(id).is_ascii()));
        Some(compile_perl_with_report(
            heap,
            interner,
            &pattern,
            ignore_case,
            pcre_bytes,
            caller_env,
        )?)
    } else {
        None
    };
    // A mandatory literal prefix can rule out anchored searches without
    // expanding every ASCII subject to wide characters. Keep alternatives
    // and potentially optional final characters with the regex engine.
    let prefix = pattern
        .strip_prefix('^')
        .filter(|_| !fixed && !perl && !ignore_case && !pattern.contains('|'))
        .and_then(|body| {
            let end = body
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            (end != 0 && !matches!(body.as_bytes().get(end), Some(b'*' | b'?' | b'{')))
                .then_some(&body[..end])
        });
    let mut warnings = 0;
    let (mut matches, match_charge) = workspace_vec::<i32>(heap, subjects.len())?;
    for (i, &id) in subjects.iter().enumerate() {
        if i.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        if invalid(interner, id) {
            if wide {
                invalid_wide_input(heap, interner, id, caller_env)?;
            }
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is {reason}", i + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            matches.push(0);
            continue;
        }
        if interner.string_bytes(id) == b"\0NA" {
            matches.push(i32::from(invert));
            continue;
        }
        // ASCII is identical in byte, native and wide modes.
        let converted;
        let ascii = interner.shared_ascii(id);
        let haystack = if let Some(text) = &ascii {
            text.as_ref()
        } else {
            converted = position_text(heap, interner, id, use_bytes || tre_bytes)?;
            converted.0.as_str()
        };
        let found = if ascii.is_some() && prefix.is_some_and(|prefix| !haystack.starts_with(prefix))
        {
            false
        } else if fixed {
            haystack.contains(&pattern)
        } else if let Some(re) = &compiled {
            re.reported(haystack, 0, i, heap, interner, caller_env)?
                .is_some()
        } else if let Some(re) = &mut backrefs {
            let (chars, _chars) = wide_chars(heap, haystack)?;
            re.find(heap, &chars, 0)?.is_some()
        } else if let Some(re) = &extended {
            re.find(haystack).ok().flatten().is_some()
        } else {
            let (chars, _chars) = wide_chars(heap, haystack)?;
            posix
                .as_ref()
                .is_some_and(|re| re.find(&chars, 0).is_some())
        };
        matches.push(i32::from(found != invert));
    }
    if logical {
        drop(match_charge);
        return Ok(heap.alloc(RObject::Logical(matches)));
    }
    // Compact the mask into one-based indices in its existing backing
    // storage. No second subject-sized Vec or string conversion is needed.
    let mut count = 0;
    for i in 0..matches.len() {
        if matches[i] != 0 {
            matches[count] = i32::try_from(i + 1)
                .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?;
            count += 1;
        }
    }
    matches.truncate(count);
    if !value_mode {
        drop(match_charge);
        return Ok(heap.alloc(RObject::Integer(matches)));
    }
    let (mut out, charge) = workspace_vec(heap, count)?;
    out.extend(matches.iter().map(|&i| subjects[i as usize - 1]));
    drop(charge);
    heap.check_allocation(out.len(), STRING_ELEMENT_BYTES)?;
    let result = roots.protect(heap.alloc(RObject::String(out)));
    if let Some(names) = get_attrib(heap, interner, x_arg, "names")
        && !regex_subject_ids(heap, names).is_empty()
    {
        let (mut selected, charge) = workspace_vec(heap, count)?;
        let input = regex_subject_ids(heap, names);
        let empty = interner.intern_string("");
        selected.extend(
            matches
                .iter()
                .map(|&i| input.get(i as usize - 1).copied().unwrap_or(empty)),
        );
        drop(charge);
        heap.check_allocation(selected.len(), STRING_ELEMENT_BYTES)?;
        let selected = roots.protect(heap.alloc(RObject::String(selected)));
        return result_attribute(heap, interner, result, "names", selected).map_err(RSignal::from);
    }
    Ok(result)
}
