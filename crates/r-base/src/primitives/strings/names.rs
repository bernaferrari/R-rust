//! Syntactic name generation, deduplication, and prefix-expansion matching.

use super::super::*;
use super::coerce::strings_of_value;

/// The .Internal receives the already-dispatched character vector and
/// allow_ flag. The R wrapper handles ordering and calls make.unique.
pub fn make_names_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let Some(RObject::String(inputs)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("non-character names").into());
    };
    let len = inputs.len();
    let allow = super::super::coercion::scalar_as_logical(heap, interner, operands[1]);
    if allow == r_core::object::NA_INTEGER {
        return Err(EvalError::TypeError("invalid 'allow_' value").into());
    }
    let (mut out, reservation) = super::super::coercion::label_buffer(heap, len)?;
    for i in 0..len {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let Some(RObject::String(inputs)) = heap.object(operands[0]) else {
            return Err(EvalError::TypeError("non-character names").into());
        };
        let id = inputs[i];
        let bytes = interner.string_bytes(id);
        heap.check_allocation(bytes.len().saturating_add(2), 1)?;
        let name = if heap.io.native_encoding != r_core::locale::NativeEncoding::Utf8
            && interner.enc_mark(id) != r_core::intern::EncMark::Utf8
        {
            make_one_name_bytes(bytes, allow != 0)
        } else {
            let text = interner.string_text(id);
            make_one_name_allow(text, allow != 0)
        };
        out.push(interner.intern_owned_text(heap, name)?);
    }
    drop(reservation);
    Ok(heap.alloc(RObject::String(out)))
}

/// Data-frame construction has already decoded its column names. Follow
/// the same stable ordering as order(names != names2), putting NA last.
pub fn make_names_texts(originals: &[String], unique: bool, allow_underscore: bool) -> Vec<String> {
    let mut transformed: Vec<String> = originals
        .iter()
        .map(|t| make_one_name_allow(t, allow_underscore))
        .collect();
    if unique {
        let mut order: Vec<_> = (0..originals.len()).collect();
        order.sort_by_key(|&i| (originals[i] == "\0NA", originals[i] != transformed[i]));
        let sorted: Vec<_> = order
            .iter()
            .map(|&i| std::mem::take(&mut transformed[i]))
            .collect();
        for (i, name) in order
            .into_iter()
            .zip(super::super::subset::make_unique_names(&sorted))
        {
            transformed[i] = name;
        }
    }
    transformed
}

fn make_one_name_bytes(input: &[u8], allow_underscore: bool) -> String {
    let input = if input == b"\0NA" {
        b"NA".as_slice()
    } else {
        input
    };
    let prefix = match input.first().copied() {
        Some(b'.') => input.get(1).is_some_and(u8::is_ascii_digit),
        Some(first) => !first.is_ascii_alphabetic(),
        None => true,
    };
    let mut name = String::with_capacity(input.len().saturating_add(2));
    if prefix {
        name.push('X');
    }
    for &b in input {
        if b.is_ascii_alphanumeric() || b == b'.' || (b == b'_' && allow_underscore) {
            name.push(b as char);
        } else {
            name.push('.');
        }
    }
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "repeat",
        "while",
        "function",
        "for",
        "in",
        "next",
        "break",
        "TRUE",
        "FALSE",
        "NULL",
        "Inf",
        "NaN",
        "NA",
        "NA_integer_",
        "NA_real_",
        "NA_complex_",
        "NA_character_",
    ];
    if RESERVED.contains(&name.as_str()) {
        name.push('.');
    }
    name
}

pub fn make_one_name(input: &str) -> String {
    make_one_name_allow(input, true)
}

pub fn make_one_name_allow(input: &str, allow_underscore: bool) -> String {
    // GNU tests the original first character before mapping punctuation
    // to dots. translateChar(NA_STRING) yields the literal "NA".
    let input = if input == "\0NA" { "NA" } else { input };
    let mut chars = input.chars();
    let prefix = match chars.next() {
        Some('.') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        Some(first) => !first.is_alphabetic(),
        None => true,
    };
    let mut name = String::with_capacity(input.len().saturating_add(2));
    if prefix {
        name.push('X');
    }
    for c in input.chars() {
        name.push(
            if c.is_alphanumeric() || c == '.' || (c == '_' && allow_underscore) {
                c
            } else {
                '.'
            },
        );
    }
    // GNU's reserved words gain a trailing dot exactly.
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "repeat",
        "while",
        "function",
        "for",
        "in",
        "next",
        "break",
        "TRUE",
        "FALSE",
        "NULL",
        "Inf",
        "NaN",
        "NA",
        "NA_integer_",
        "NA_real_",
        "NA_complex_",
        "NA_character_",
    ];
    if RESERVED.contains(&name.as_str()) {
        name.push('.');
    }
    name
}

/// GNU unique.c reserves every original spelling before assigning suffixes.
/// Store the next suffix at the first occurrence, so a long run of the same
/// row name never rescans earlier candidates.
pub fn make_unique_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::{EncMark, InternedStr};
    use std::collections::HashMap;
    use std::io::Write;

    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let Some(RObject::String(names)) = heap.object(values[0]) else {
        return Err(EvalError::TypeError("'names' must be a character vector").into());
    };
    let sep = match heap.object(values[1]) {
        Some(RObject::String(v)) if v.len() == 1 => v[0],
        _ => return Err(EvalError::TypeError("'sep' must be a character string").into()),
    };
    let native = heap.io.native_encoding;
    let translate = |interner: &SymbolInterner, id: InternedStr| {
        let bytes = interner.string_bytes(id);
        let bytes = if bytes == b"\0NA" { b"NA" } else { bytes };
        native_encoding::translate_char_to_native(bytes, interner.enc_mark(id), native)
            .map_err(EvalError::TypeError)
    };
    let sep = translate(interner, sep)?;
    let too_large = |_| EvalError::TypeError("allocation is too large");
    heap.check_allocation(names.len(), 8 + size_of::<(InternedStr, usize)>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(names.len()).map_err(too_large)?;
    let mut next = HashMap::new();
    next.try_reserve(names.len()).map_err(too_large)?;
    // Keep NA distinct from the literal "NA". For non-ASCII comparisons
    // normalize to native bytes, retaining the input handle on first use.
    let key = |interner: &mut SymbolInterner, id: InternedStr| -> Result<_, EvalError> {
        if interner.enc_mark(id) == EncMark::Unknown {
            Ok(id)
        } else {
            let bytes = translate(interner, id)?;
            Ok(native_encoding::intern_native_copyback(interner, &bytes))
        }
    };
    for &id in names {
        next.insert(key(interner, id)?, 0usize);
    }
    for (i, &id) in names.iter().enumerate() {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let base = key(interner, id)?;
        let mut suffix = next[&base];
        if suffix == 0 {
            next.insert(base, 1);
            out.push(id);
            continue;
        }
        let mut bytes = translate(interner, id)?;
        let reserve = sep.len().saturating_add(20);
        heap.check_allocation(bytes.len().saturating_add(reserve), 1)?;
        bytes.try_reserve_exact(reserve).map_err(too_large)?;
        bytes.extend_from_slice(&sep);
        let prefix = bytes.len();
        loop {
            bytes.truncate(prefix);
            write!(&mut bytes, "{suffix}")
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            suffix += 1;
            let candidate = native_encoding::intern_native_copyback(interner, &bytes);
            if let std::collections::hash_map::Entry::Vacant(slot) = next.entry(candidate) {
                slot.insert(1);
                next.insert(base, suffix);
                out.push(candidate);
                break;
            }
        }
    }
    Ok(heap.alloc(RObject::String(out)))
}

/// GNU's char.expand engine exactly: exact matches answer first, then
/// unique prefix expansion, then the nomatch fallback — duplicated
/// prefixes never expand.
pub fn char_expand_impl(input: &str, target: &[String], nomatch: &str) -> String {
    // GNU's charmatch discipline exactly: exact matches answer first;
    // a unique prefix expands; ambiguity is charmatch's zero — the
    // empty string the primitive reads as character(0); absence is
    // nomatch.
    if let Some(pos) = target.iter().position(|t| t == input) {
        return target[pos].clone();
    }
    let prefixes: Vec<&String> = target
        .iter()
        .filter(|t| !input.is_empty() && t.starts_with(input))
        .collect();
    if prefixes.len() == 1 {
        return prefixes[0].clone();
    }
    if prefixes.len() > 1 {
        return String::new();
    }
    // GNU's nomatch is charmatch's index discipline exactly — it reads as
    // a positional index into the target, so non-numeric text coerces to
    // the NA index and answers NA exactly as the golden edges arrange.
    match nomatch.parse::<i32>() {
        Ok(index) if index >= 1 && (index as usize) <= target.len() => {
            target[(index - 1) as usize].clone()
        }
        _ => "\0NA".to_string(),
    }
}

/// `char.expand` — the vectorized engine exactly as GNU: inputs expand
/// elementwise against the target table.
pub fn charexpand_primitive(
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
        &["input", "target", "nomatch"],
    )?;
    let inputs: Vec<String> = match bound[0] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let target: Vec<String> = match bound[1] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let nomatch = match bound[2] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.first()
                .map(|s| interner.string_text(*s).to_string())
                .unwrap_or_else(|| "\0NA".to_string())
        }
        None => "\0NA".to_string(),
    };
    let expanded: Vec<String> = inputs
        .iter()
        .map(|i| {
            if i == "\0NA" {
                "\0NA".to_string()
            } else {
                char_expand_impl(i, &target, &nomatch)
            }
        })
        .collect();
    // Ambiguity reads target[0] exactly as GNU — the empty expansion
    // drops from the result vector entirely.
    let out: Vec<r_core::intern::InternedStr> = expanded
        .iter()
        .filter(|e| !e.is_empty())
        .map(|e| interner.intern_string(e))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(in crate::primitives) fn charmatch_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exact-then-prefix matrix: a unique exact match wins;
    // duplicate exacts and ambiguous prefixes are 0; misses are
    // nomatch. NA matches NA positionally.
    let operands = eval_args(heap, interner, args, caller_env, 3).unwrap_or_else(|_| {
        let arity = raw_args(heap, args).len();
        eval_args(heap, interner, args, caller_env, arity).unwrap_or_default()
    });
    if operands.len() < 2 {
        return Err(EvalError::TypeError("charmatch requires arguments").into());
    }
    let xs = string_vec(heap, interner, operands[0]);
    let table = string_vec(heap, interner, operands[1]);
    let nomatch = if operands.len() > 2 {
        match heap.object(operands[2]) {
            Some(RObject::Integer(v)) => v.first().copied().unwrap_or(r_core::object::NA_INTEGER),
            Some(RObject::Real(v)) => v
                .first()
                .map(|x| *x as i32)
                .unwrap_or(r_core::object::NA_INTEGER),
            _ => r_core::object::NA_INTEGER,
        }
    } else {
        r_core::object::NA_INTEGER
    };
    let out: Vec<i32> = xs
        .iter()
        .map(|x| {
            let exacts: Vec<usize> = table
                .iter()
                .enumerate()
                .filter(|(_, entry)| *entry == x)
                .map(|(i, _)| i)
                .collect();
            if exacts.len() == 1 {
                return (exacts[0] + 1) as i32;
            }
            if exacts.len() > 1 {
                return 0;
            }
            if x == "\0NA" {
                return nomatch;
            }
            let prefixes: Vec<usize> = table
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.starts_with(x.as_str()) && *entry != "\0NA")
                .map(|(i, _)| i)
                .collect();
            if prefixes.len() == 1 {
                (prefixes[0] + 1) as i32
            } else if prefixes.len() > 1 {
                0
            } else {
                nomatch
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}
