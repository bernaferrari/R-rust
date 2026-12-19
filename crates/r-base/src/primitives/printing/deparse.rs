use super::*;

/// GNU's .deparseOpts logic exactly as New-Internal.R arranges — the
/// control strings pmatch against the thirteen names in order, "all" and
/// "exact" expanding to their bit families with the mutual-exclusion
/// errors preserved, the final bitmap summing 2^(position - 2). The
/// .Internal integer form passes through directly.
pub(crate) fn deparse_control_bits(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
) -> Result<u32, RSignal> {
    match heap.object(control) {
        Some(RObject::Integer(vals))
            if vals.len() == 1 && vals[0] != r_core::object::NA_INTEGER =>
        {
            return Ok(vals[0] as u32);
        }
        Some(RObject::Real(vals)) if vals.len() == 1 && vals[0].is_finite() => {
            return Ok(vals[0] as u32);
        }
        Some(RObject::Nil) | None => return Ok(0),
        _ => {}
    }
    let words: Vec<String> = match heap.object(control) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => return Ok(r_core::print::DEFAULT_DEPARSE_OPTS),
    };
    if words.is_empty() {
        return Ok(0);
    }
    // The exact order GNU pins — the integer codes in Defn.h are
    // positions in this table.
    const NAMES: &[&str] = &[
        "all",
        "keepInteger",
        "quoteExpressions",
        "showAttributes",
        "useSource",
        "warnIncomplete",
        "delayPromises",
        "keepNA",
        "S_compatible",
        "hexNumeric",
        "digits17",
        "niceNames",
        "exact",
    ];
    // GNU's pmatch exactly — exact matches win outright, then unique
    // prefix matches; anything ambiguous or absent is NA.
    let mut positions: Vec<Option<usize>> = Vec::with_capacity(words.len());
    for word in &words {
        if let Some(exact) = NAMES.iter().position(|n| n == word) {
            positions.push(Some(exact + 1));
            continue;
        }
        let matches: Vec<usize> = NAMES
            .iter()
            .enumerate()
            .filter(|(_, n)| n.starts_with(word.as_str()) && !word.is_empty())
            .map(|(i, _)| i + 1)
            .collect();
        positions.push(if matches.len() == 1 {
            Some(matches[0])
        } else {
            None
        });
    }
    if positions.iter().any(|p| p.is_none()) {
        let bad: Vec<String> = words
            .iter()
            .zip(positions.iter())
            .filter(|(_, p)| p.is_none())
            .map(|(w, _)| format!("‘{w}’"))
            .collect();
        let joined = bad.join(", ");
        let message = if bad.len() == 1 {
            format!("deparse option {joined} is not recognized")
        } else {
            format!("deparse options {joined} are not recognized")
        };
        return Err(EvalError::Condition(message).into());
    }
    let mut opts: Vec<usize> = positions.into_iter().map(|p| p.unwrap()).collect();
    if opts.contains(&1) {
        if opts.contains(&13) {
            return Err(EvalError::Condition(
                "\"all\" and \"exact\" are mutually exclusive".to_string(),
            )
            .into());
        }
        let mut expanded: Vec<usize> = opts.iter().copied().filter(|&p| p != 1).collect();
        for p in [2usize, 3, 4, 5, 6, 8] {
            if !expanded.contains(&p) {
                expanded.push(p);
            }
        }
        if !opts.contains(&10) && !expanded.contains(&11) {
            expanded.push(11);
        }
        if !expanded.contains(&12) {
            expanded.push(12);
        }
        opts = expanded;
    } else if opts.contains(&13) {
        let mut expanded: Vec<usize> = opts.iter().copied().filter(|&p| p != 13).collect();
        for p in [2usize, 3, 4, 5, 6, 8, 10, 12] {
            if !expanded.contains(&p) {
                expanded.push(p);
            }
        }
        opts = expanded;
    }
    if opts.contains(&10) && opts.contains(&11) {
        return Err(EvalError::Condition(
            "\"hexNumeric\" and \"digits17\" are mutually exclusive".to_string(),
        )
        .into());
    }
    Ok(opts.iter().map(|p| 1u32 << (p - 2)).sum())
}

pub(in crate::primitives) fn deparse1_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's error handling exactly — argument evaluation errors
    // propagating unchanged exactly as the primitive arrangement
    // arranges, never swallowed into the arity cascade. The public
    // signature is (expr, width.cutoff, backtick, control); tags are
    // retained here because control= is the common call shape.
    let mut operands: Vec<ValueId> = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while operands.len() < 5 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        operands.push(force_if_promise(heap, interner, evaluated)?);
        tags.push(match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        });
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if operands.is_empty() {
        return Err(EvalError::TypeError("deparse requires an object").into());
    }
    if heap.is_dots(operands[0]) {
        return Err(EvalError::TypeError("unimplemented type '...' in 'deparse2buff'\n").into());
    }
    let tagged = |name: &str| tags.iter().position(|tag| tag.as_deref() == Some(name));
    let positional = |index: usize| {
        (index < operands.len() && tags.get(index).and_then(|t| t.as_deref()).is_none())
            .then_some(index)
    };
    let backtick_value = tagged("backtick")
        .or_else(|| positional(2))
        .map(|index| operands[index]);
    let control_value = tagged("control")
        .or_else(|| positional(3))
        .map(|index| operands[index]);
    // GNU's default is mode-dependent: bare symbols do not backtick,
    // while calls/expressions/functions do. The r-core renderer is
    // already quote-preserving for compound positions, so only the
    // bare-symbol surface needs the explicit mode bit.
    let default_backtick = !matches!(heap.object(operands[0]), Some(RObject::Symbol { .. }));
    let backtick = backtick_value
        .and_then(|value| match heap.object(value) {
            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => vals.first().copied(),
            _ => None,
        })
        .map(|v| v != 0 && v != r_core::object::NA_INTEGER)
        .unwrap_or(default_backtick);
    let cutoff = match tagged("width.cutoff").or_else(|| positional(1)) {
        None => 60,
        Some(i) => match coercion::first_as_integer(heap, operands[i]) {
            n @ 20..=500 => n as usize,
            _ => {
                signal_warning(
                    heap,
                    interner,
                    "invalid 'cutoff' value for 'deparse', using default",
                    caller_env,
                )?;
                60
            }
        },
    };
    // GNU's control handling exactly as .deparseOpts arranges — the
    // .Internal form carries the integer bitmap directly, the public
    // string form translating through the same logic here so direct
    // primitive calls keep their behavior. Missing control answers the
    // public default; explicit NULL or character(0) answers zero bits.
    let opts = match control_value {
        None => r_core::print::DEFAULT_DEPARSE_OPTS,
        Some(control) => deparse_control_bits(heap, interner, control)?,
    };
    let nlines = positional(4)
        .map(|index| coercion::first_as_integer(heap, operands[index]))
        .unwrap_or(-1);
    let text = r_core::print::try_deparse_with_width_control(
        heap,
        interner,
        operands[0],
        backtick,
        cutoff,
        opts,
    )?;
    // GNU's control handling exactly — the quoteExpressions bit wraps
    // non-atomic language objects in quote() exactly as deparse.c's
    // control arrangement arranges; "all" carries every bit.
    let quote_expressions = opts & r_core::print::QUOTEEXPRESSIONS != 0;
    let quote_wrap = quote_expressions
        && matches!(
            heap.object(operands[0]),
            Some(RObject::Language { .. })
                | Some(RObject::Pairlist { .. })
                | Some(RObject::Symbol { .. })
        );
    // GNU's brace formatting exactly — braced blocks deparse across
    // lines: the opening brace alone, each statement indented four
    // spaces, the closing brace alone; quoteExpressions wraps the
    // first and last lines exactly as deparse.c arranges.
    let is_brace = match heap.object(operands[0]) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
            _ => false,
        },
        _ => false,
    };
    // A deparsed native name must survive parse(text = deparse(x)).
    // Marking native bytes as UTF-8 in the C locale would cause the text
    // connection to translate them to <U+...> before parsing.
    let ascii = heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii;
    let intern_line = |interner: &mut SymbolInterner, line: &str| {
        if ascii && !line.is_ascii() {
            interner.intern_bytes_marked(line.as_bytes(), r_core::intern::EncMark::Unknown)
        } else {
            interner.intern_string(line)
        }
    };
    if is_brace {
        let mut lines: Vec<String> = vec!["{".to_string()];
        if let Some(RObject::Language { cdr, .. }) = heap.object(operands[0]) {
            let mut cursor = *cdr;
            let limit = heap.live_count();
            let mut steps = 0usize;
            while cursor != ValueId::NIL {
                let step = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
                    _ => None,
                };
                let Some((car, cdr)) = step else {
                    break;
                };
                if steps >= limit {
                    return Err(EvalError::TypeError("cannot deparse a cyclic object").into());
                }
                steps += 1;
                format_block_stmt(heap, interner, car, 1, "", &mut lines);
                cursor = cdr;
            }
        }
        lines.push("}".to_string());
        if quote_wrap {
            if let Some(first) = lines.first_mut() {
                *first = format!("quote({first}");
            }
            if let Some(last) = lines.last_mut() {
                *last = format!("{last})");
            }
        }
        // GNU's nlines truncation exactly as deparse1WithCutoff arranges.
        if nlines > 0 {
            lines.truncate(nlines as usize);
        }
        let interned: Vec<_> = lines.iter().map(|l| intern_line(interner, l)).collect();
        return Ok(heap.alloc(RObject::String(interned)));
    }
    let text = if quote_wrap {
        format!("quote({text})")
    } else {
        text
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    if nlines > 0 {
        lines.truncate(nlines as usize);
    }
    Ok(heap.alloc(RObject::String(
        lines
            .iter()
            .map(|line| intern_line(interner, line))
            .collect(),
    )))
}
