use super::common::STRING_ELEMENT_BYTES;
use super::grep::regex_subject_ids;
use super::gsub_bytes::regex_scalar_operand_id;
use super::positions::{MatchRows, tre_wide_substitution};
use super::*;

fn agrep_buffer<T>(heap: &Heap, len: usize) -> Result<Vec<T>, EvalError> {
    heap.check_allocation(len, size_of::<T>())?;
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok(buffer)
}

pub(in crate::primitives) fn agrep_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // base/grep.R matches the public formals and expands named costs and
    // bounds. Each operand can invoke R (including a collection) on force.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 8, &roots)?;
    let pattern_id = regex_scalar_operand_id(heap, interner, operands[0], "pattern", caller_env)?;
    // agrep.c takes the first logical value and applies the per-flag
    // default to NA, including fixed = TRUE.
    let flag = |slot: usize, default| {
        let value = operands[slot];
        match heap.object(value) {
            Some(RObject::String(strings)) => {
                strings
                    .first()
                    .and_then(|s| match interner.string_text(*s) {
                        "T" | "TRUE" | "True" | "true" => Some(true),
                        "F" | "FALSE" | "False" | "false" => Some(false),
                        _ => None,
                    })
            }
            _ => first_as_logical(heap, value)
                .filter(|n| *n != r_core::object::NA_INTEGER)
                .map(|n| n != 0),
        }
        .unwrap_or(default)
    };
    let ignore_case = flag(2, false);
    let value_form = flag(3, false);
    let fixed = flag(7, true);
    let Some(RObject::String(texts)) = heap.object(operands[1]) else {
        return Err(EvalError::TypeError("invalid 'x' argument").into());
    };
    let use_bytes = flag(6, false)
        || std::iter::once(&pattern_id)
            .chain(texts)
            .any(|&id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes);
    if interner.string_bytes(pattern_id) == b"\0NA" {
        // GNU returns integer NA even for agrepl when the pattern is missing.
        if !value_form {
            let mut missing = agrep_buffer(heap, texts.len())?;
            missing.resize(texts.len(), r_core::object::NA_INTEGER);
            return Ok(heap.alloc(RObject::Integer(missing)));
        }
        heap.check_allocation(texts.len(), STRING_ELEMENT_BYTES)?;
        let mut missing = agrep_buffer(heap, texts.len())?;
        missing.resize(texts.len(), pattern_id);
        let out = roots.protect(heap.alloc(RObject::String(missing)));
        return if let Some(names) = get_attrib(heap, interner, operands[1], "names") {
            heap.check_allocation(vector_length(heap, out).unwrap_or(0), STRING_ELEMENT_BYTES)?;
            copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)
        } else {
            Ok(out)
        };
    }
    let costs = match heap.object(operands[4]) {
        Some(RObject::Integer(v)) if v.len() == 3 && v.iter().all(|&n| n >= 0) => {
            [v[0] as u32, v[1] as u32, v[2] as u32]
        }
        _ => return Err(EvalError::TypeError("invalid 'costs' argument").into()),
    };
    if vector_length(heap, operands[5]) != Some(5) {
        return Err(EvalError::TypeError("invalid 'bounds' argument").into());
    }
    let bounds = reals_of_value(heap, operands[5])?
        .try_into()
        .map_err(|_| EvalError::TypeError("invalid 'bounds' argument"))?;
    use r_core::intern::EncMark;
    use r_core::regex::ApproxPattern;
    ApproxPattern::check_encoded_size(
        interner.string_bytes(pattern_id).len(),
        use_bytes || interner.enc_mark(pattern_id) == EncMark::Latin1,
    )
    .map_err(EvalError::TypeError)?;
    let decode = |heap: &mut Heap, id| {
        use std::borrow::Cow;
        let bytes = interner.string_bytes(id);
        if use_bytes || interner.enc_mark(id) == EncMark::Latin1 {
            let (text, charge) = position_text(heap, interner, id, use_bytes)?;
            return Ok::<_, EvalError>((Cow::Owned(text), Some(charge)));
        }
        if let Some(substitute) = tre_wide_substitution(interner, id, heap.io.native_encoding) {
            // At most four bytes per input byte, with both old and new
            // buffers live during geometric String growth.
            let charge = heap.reserve_workspace(bytes.len().saturating_mul(12).max(8))?;
            return Ok((Cow::Owned(substitute.render(bytes)), Some(charge)));
        }
        Ok((interner.utf8_text(id), None))
    };
    let (pattern, _pattern_charge) = decode(heap, pattern_id)?;
    let (mut matcher, _graph) =
        ApproxPattern::new_in_session(heap, &pattern, fixed, ignore_case, costs, bounds)
            .map_err(EvalError::Condition)?;
    let exact = if matcher.needs_exact_captures() {
        Some(compile_perl(heap, &pattern, ignore_case, use_bytes)?)
    } else {
        None
    };
    let count = regex_subject_ids(heap, operands[1]).len();
    let names = if id != AGREPL && value_form {
        get_attrib(heap, interner, operands[1], "names")
    } else {
        None
    };
    // Return indices directly, or retain the selected string IDs alongside
    // their optional names. No intermediate Vec<usize> or second scan.
    let values = value_form && id != AGREPL;
    let (mut integers, initial) = workspace_vec(heap, if id == AGREPL { count } else { 0 })?;
    let mut integer_charge = Some(initial);
    let mut string_charge = None;
    let mut name_charge = None;
    let mut strings = Vec::new();
    let mut kept_names = Vec::new();
    for i in 0..count {
        let text = regex_subject_ids(heap, operands[1])[i];
        heap.check_numerical_limits()?;
        let bytes = interner.string_bytes(text);
        let matched = if bytes == b"\0NA" {
            false
        } else if let Some(regex) = &exact {
            let (subject, _subject_charge) = decode(heap, text)?;
            regex.is_match(heap, &subject)?
        } else if use_bytes {
            matcher
                .is_match_bytes(bytes)
                .map_err(EvalError::TypeError)?
        } else {
            let (subject, _subject_charge) = decode(heap, text)?;
            matcher.is_match(&subject).map_err(EvalError::TypeError)?
        };
        if id == AGREPL {
            integers.push(i32::from(matched));
        } else if matched && values {
            let needed = strings.len() + 1;
            MatchRows::grow(heap, &mut strings, &mut string_charge, needed)?;
            strings.push(text);
            if let Some(&name) = names.and_then(|n| regex_subject_ids(heap, n).get(i)) {
                let needed = kept_names.len() + 1;
                MatchRows::grow(heap, &mut kept_names, &mut name_charge, needed)?;
                kept_names.push(name);
            }
        } else if matched {
            let needed = integers.len() + 1;
            MatchRows::grow(heap, &mut integers, &mut integer_charge, needed)?;
            integers.push(
                i32::try_from(i + 1)
                    .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?,
            );
        }
    }
    let has_names = names.is_some();
    drop(integer_charge);
    if id == AGREPL {
        return Ok(heap.alloc(RObject::Logical(integers)));
    }
    if !values {
        return Ok(heap.alloc(RObject::Integer(integers)));
    }
    drop(string_charge);
    heap.check_allocation(strings.len(), STRING_ELEMENT_BYTES)?;
    let out = roots.protect(heap.alloc(RObject::String(strings)));
    if has_names {
        drop(name_charge);
        heap.check_allocation(kept_names.len(), STRING_ELEMENT_BYTES)?;
        let kept = roots.protect(heap.alloc(RObject::String(kept_names)));
        heap.check_allocation(vector_length(heap, out).unwrap_or(0), STRING_ELEMENT_BYTES)?;
        return copy_with_attrib(heap, interner, out, "names", kept).map_err(RSignal::from);
    }
    Ok(out)
}
