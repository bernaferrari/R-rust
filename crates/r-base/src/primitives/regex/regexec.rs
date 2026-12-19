use super::positions::{MatchRows, PositionInputs, position_inputs};
use super::*;

/// regexec(pattern, text) — the list form of regexpr: one integer vector
/// per text element, each carrying match.length/index.type/useBytes
/// attributes exactly as GNU.
pub fn regexec_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 5, &roots)?;
    // Unlike regexpr, do_regexec treats NA logical controls as false.
    let flag = |arg| {
        !matches!(
            coercion::scalar_as_logical(heap, interner, arg),
            0 | r_core::object::NA_INTEGER
        )
    };
    let ignore = flag(operands[2]);
    let fixed = flag(operands[3]);
    let bytes = flag(operands[4]);
    let (ignore, _) = fixed_flags(heap, interner, caller_env, fixed, ignore, false)?;
    let PositionInputs {
        pattern,
        _pattern_charge,
        _subject_charge,
        subjects,
        bytes,
        wide,
        label,
    } = position_inputs(
        heap,
        interner,
        operands[0],
        operands[1],
        bytes,
        !fixed,
        caller_env,
    )?;
    if !fixed && let Err(error) = r_core::regex::SessionPattern::validate(heap, &pattern)? {
        return Err(EvalError::Condition(format!("regcomp error: '{}'", error.reason())).into());
    }
    let posix = (!fixed && r_core::regex::SessionPattern::supports_captures(heap, &pattern)?)
        .then(|| r_core::regex::SessionPattern::captures_with_case(heap, &pattern, ignore))
        .transpose()?;
    let mut compiled = None;
    let (mut entries, entry_charge) = workspace_vec(heap, subjects.len())?;
    for (element, id) in subjects.into_iter().enumerate() {
        if element.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        if wide && invalid_wide_input(heap, interner, id, caller_env)? {
            return Err(EvalError::Condition(format!(
                "input string {} is invalid in this locale",
                element + 1
            ))
            .into());
        }
        let mut rows = MatchRows::default();
        let missing = interner.string_bytes(id) == b"\0NA";
        if !missing {
            let (text, _text_charge) = position_text(heap, interner, id, bytes)?;
            // Each matcher reports in the units of the mapped subject.
            // Only the literal and extension paths return UTF-8 offsets.
            let span = |start: usize, end: usize| {
                (text[..start].chars().count(), text[..end].chars().count())
            };
            let mut push = |heap: &mut Heap, matched: Option<(usize, usize)>| {
                let (position, len) = matched.map_or((0, 0), |(start, end)| {
                    (start as i32 + 1, (end - start) as i32)
                });
                rows.push(heap, position, len, 0)
            };
            if fixed {
                if let Some(start) = text.find(&pattern) {
                    push(heap, Some(span(start, start + pattern.len())))?;
                }
            } else {
                let fallback = if let Some(re) = &posix {
                    let (chars, _chars) = wide_chars(heap, &text)?;
                    match re.find_captures(&chars, 0) {
                        Ok(Some(found)) => {
                            for capture in found.captures {
                                push(heap, capture)?;
                            }
                            false
                        }
                        Ok(None) => false,
                        Err(_) => true,
                    }
                } else {
                    true
                };
                if fallback {
                    let re = match &mut compiled {
                        Some(re) => re,
                        None => {
                            compiled.insert(Delegate::build(heap, &pattern, ignore, false)?.ok())
                        }
                    };
                    if let Some(caps) = re.as_ref().and_then(|r| r.captures(&text).ok().flatten()) {
                        for capture in caps.iter() {
                            push(heap, capture.map(|m| span(m.start(), m.end())))?;
                        }
                    }
                }
            }
        }
        if rows.positions.is_empty() {
            let value = if missing {
                r_core::object::NA_INTEGER
            } else {
                -1
            };
            rows.push(heap, value, value, 0)?;
        }
        entries.push(roots.protect(rows.into_value(
            heap,
            interner,
            &[],
            if missing { None } else { label },
        )?));
    }
    drop(entry_charge);
    Ok(heap.alloc(RObject::List(entries)))
}
