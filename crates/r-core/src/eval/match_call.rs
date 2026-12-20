//! Structural argument matching shared by closure application and match.call.
use super::*;

pub(super) struct ArgumentMatches {
    pub(super) matched: Vec<Option<usize>>,
    pub(super) used_args: Vec<u8>,
    pub(super) dots_position: Option<usize>,
}

pub(super) fn match_arguments(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formal_list: &[(SymId, ValueId)],
    arg_list: &[(Option<SymId>, ValueId)],
    caller_env: ValueId,
    call: ValueId,
) -> Result<ArgumentMatches, RSignal> {
    // GNU's dots split: formals before `...` match exactly then
    // positionally; formals after it match exact-name only; every argument
    // unconsumed lands in the dots pairlist in supplied order.
    let dots_sym = interner.intern_symbol("...");
    let dots_position = formal_list.iter().position(|(sym, _)| *sym == dots_sym);
    let pre_formals = &formal_list[..dots_position.unwrap_or(formal_list.len())];
    // GNU match.c's three passes exactly: exact tags first across every
    // non-dots formal, partial prefix matching over unmatched pre-dots
    // formals only, positional filling last. No evaluation happens during
    // matching — a malformed invocation errors before any promise runs.
    // used_args: 0 unused, 1 partial/positional, 2 exact.
    let mut used_args = vec![0u8; arg_list.len()];
    let mut matched: Vec<Option<usize>> = vec![None; formal_list.len()];

    // Pass 1 — exact tags. A second exact actual for the same formal is
    // the multiple-actual error even when dots would otherwise absorb it.
    for (fpos, (sym, _)) in formal_list.iter().enumerate() {
        if Some(fpos) == dots_position {
            continue;
        }
        let mut found: Option<usize> = None;
        for (ai, (name, _)) in arg_list.iter().enumerate() {
            if name == &Some(*sym) {
                if found.is_some() {
                    return Err(RSignal::error(EvalError::Condition(format!(
                        "formal argument \"{}\" matched by multiple actual arguments",
                        interner.symbol_name(*sym)
                    ))));
                }
                found = Some(ai);
            }
        }
        if let Some(ai) = found {
            used_args[ai] = 2;
            matched[fpos] = Some(ai);
        }
    }

    // Pass 2 — partial prefix matching, unmatched pre-dots formals only:
    // formals after dots are exact-only exactly as match.c arranges.
    for (fpos, (sym, _)) in pre_formals.iter().enumerate() {
        if matched[fpos].is_some() {
            continue;
        }
        let formal_name = interner.symbol_name(*sym).to_string();
        let mut found: Option<usize> = None;
        for (ai, (name, _)) in arg_list.iter().enumerate() {
            if used_args[ai] == 2 {
                continue;
            }
            let Some(tag_sym) = name else { continue };
            let tag = interner.symbol_name(*tag_sym);
            if tag.is_empty() || !formal_name.starts_with(tag) {
                continue;
            }
            if used_args[ai] == 1 {
                return Err(RSignal::error(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    ai + 1
                ))));
            }
            if found.is_some() {
                return Err(RSignal::error(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    interner.symbol_name(*sym)
                ))));
            }
            let tag = tag.to_owned();
            heap.warn_partial_argument(interner, &tag, &formal_name, caller_env, call)?;
            found = Some(ai);
        }
        if let Some(ai) = found {
            used_args[ai] = 1;
            matched[fpos] = Some(ai);
        }
    }

    // Pass 3 — positional filling over unmatched pre-dots formals with
    // the untagged unused actuals in supplied order.
    let mut positional = arg_list
        .iter()
        .enumerate()
        .filter(|(index, (name, _))| used_args[*index] == 0 && name.is_none())
        .map(|(index, _)| index)
        .collect::<Vec<_>>()
        .into_iter();
    for (fpos, (_, _)) in pre_formals.iter().enumerate() {
        if matched[fpos].is_some() {
            continue;
        }
        if let Some(ai) = positional.next() {
            used_args[ai] = 1;
            matched[fpos] = Some(ai);
        }
    }

    // GNU's unused-argument check exactly as match.c — with no dots
    // formal consuming leftovers, every unconsumed argument errors at
    // match time before the body runs: singular with one, plural with
    // several, named entries rendering tag = deparsed-expression exactly
    // as the deparse arrangement arranges.
    if dots_position.is_none() {
        let leftover: Vec<_> = arg_list
            .iter()
            .zip(&used_args)
            .filter(|(_, used)| **used == 0)
            .map(|(&(tag, expr), _)| (tag, expression(heap, expr)))
            .collect();
        if !leftover.is_empty() {
            // GNU match.c runs deparse1line on the whole pairlist, not
            // each operand. The initial "pairlist" counts toward the
            // 500-column cutoff even though the message starts at '('.
            let unused = pairlist(heap, &leftover);
            let text =
                crate::print::try_deparse_with_width_control(heap, interner, unused, true, 500, 0)?;
            let args = &text[text.find('(').unwrap_or(0)..];
            let word = if leftover.len() == 1 {
                "unused argument"
            } else {
                "unused arguments"
            };
            return Err(EvalError::Condition(format!("{word} {args}")).into());
        }
    }

    Ok(ArgumentMatches {
        matched,
        used_args,
        dots_position,
    })
}

/// Dynamic wrappers use the closure matcher too. This preserves formal
/// order for warnings, including those preceding an unused-argument error.
/// A trailing ellipsis accepts leftover actuals without forcing them.
pub fn match_raw_args_with_warnings(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    names: &[&str],
) -> Result<Vec<Option<ValueId>>, RSignal> {
    let formals: Vec<_> = names
        .iter()
        .map(|name| (interner.intern_symbol(name), ValueId::MISSING))
        .collect();
    let actuals = collect_args(heap, args);
    let matches = match_arguments(
        heap,
        interner,
        &formals,
        &actuals,
        caller_env,
        heap.eval.primitive_call,
    )?;
    Ok(matches
        .matched
        .into_iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != matches.dots_position)
        .map(|(_, index)| index.map(|i| actuals[i].1))
        .collect())
}

/// Match arguments to fixed formal names before evaluating any of them.
/// An optional `...` slot receives a pairlist of the remaining unevaluated
/// arguments in call order. Protect it before evaluating other operands.
pub fn match_fixed_arguments<const N: usize>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    names: [&str; N],
) -> Result<[Option<ValueId>; N], RSignal> {
    let formals = names.map(|name| (interner.intern_symbol(name), ValueId::MISSING));
    let actuals = collect_args(heap, args);
    let env = heap
        .eval
        .contexts
        .last()
        .map(|ctx| ctx.frame)
        .or(heap.packages.global_env_id)
        .unwrap_or(ValueId::NIL);
    let origin = heap.eval.primitive_call;
    let matches = match_arguments(heap, interner, &formals, &actuals, env, origin)?;
    Ok(std::array::from_fn(|i| {
        if matches.dots_position == Some(i) {
            let rest: Vec<_> = actuals
                .iter()
                .zip(&matches.used_args)
                .filter_map(|(&entry, &used)| (used == 0).then_some(entry))
                .collect();
            return Some(pairlist(heap, &rest));
        }
        matches.matched[i]
            .map(|index| actuals[index].1)
            .filter(|value| *value != ValueId::MISSING)
    }))
}

pub(crate) fn expression(heap: &Heap, mut value: ValueId) -> ValueId {
    while let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        value = crate::eval::unwrap_bytecode_expr(heap, *expr);
    }
    value
}

fn symbol(heap: &mut Heap, name: SymId) -> ValueId {
    heap.alloc(RObject::Symbol {
        name,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    })
}

fn pairlist(heap: &mut Heap, entries: &[(Option<SymId>, ValueId)]) -> ValueId {
    let mut tail = ValueId::NIL;
    for &(name, car) in entries.iter().rev() {
        let tag = name.map_or(ValueId::NIL, |name| symbol(heap, name));
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag,
        });
    }
    tail
}

pub const MATCH_CALL_FORMALS: [&str; 4] = ["definition", "call", "expand.dots", "envir"];

/// Reconstruct the source call from the supplied expressions. No argument
/// promises are forced. GNU's subDots represents forwarded expressions as ..N.
pub fn reconstruct_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    definition: ValueId,
    call: ValueId,
    expand: bool,
    env: ValueId,
) -> EvalResult {
    let call = match heap.object(call) {
        Some(RObject::Expression(items)) => items.first().copied().unwrap_or(ValueId::NIL),
        _ => call,
    };
    let Some(&RObject::Language {
        car: head,
        cdr: args,
        ..
    }) = heap.object(call)
    else {
        return Err(EvalError::TypeError("invalid 'call' argument").into());
    };
    let formals = match heap.object(definition) {
        Some(RObject::Closure { formals, .. }) => collect_formals(heap, *formals),
        Some(RObject::Primitive(crate::primitive_ids::MATCHCALL)) => MATCH_CALL_FORMALS
            .into_iter()
            .map(|name| (interner.intern_symbol(name), ValueId::MISSING))
            .collect(),
        _ => return Err(EvalError::TypeError("invalid 'definition' argument").into()),
    };
    if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("'envir' must be an environment").into());
    }

    let dots = interner.intern_symbol("...");
    let mut actuals = collect_args(heap, args);
    let is_dots = |heap: &Heap, value| matches!(heap.object(value), Some(RObject::Symbol {name, ..}) if *name == dots);
    if let Some(index) = actuals.iter().position(|&(_, value)| is_dots(heap, value)) {
        let cells = dots_cells(heap, interner, env).ok_or(EvalError::TypeError(
            "... used in a situation where it does not exist",
        ))?;
        let mut replacement = Vec::with_capacity(cells.len());
        for (i, (promise, tag)) in cells.into_iter().enumerate() {
            let name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(*name),
                _ => None,
            };
            let mut value = expression(heap, promise);
            if value == ValueId::MISSING
                || matches!(
                    heap.object(value),
                    Some(RObject::Language { .. } | RObject::Symbol { .. })
                )
            {
                value = symbol(heap, interner.intern_symbol(&format!("..{}", i + 1)));
            }
            replacement.push((name, value));
        }
        actuals.splice(index..=index, replacement);
    }
    let origin = heap.eval.primitive_call;
    let matches = match_arguments(heap, interner, &formals, &actuals, env, origin)?;
    let mut entries = Vec::new();
    for (i, (name, _)) in formals.iter().enumerate() {
        if Some(i) == matches.dots_position {
            let rest: Vec<_> = actuals
                .iter()
                .zip(&matches.used_args)
                .filter(|(_, used)| **used == 0)
                .map(|(&(tag, value), _)| (tag, expression(heap, value)))
                .collect();
            if expand {
                entries.extend(rest.into_iter().filter(|&(_, value)| !is_dots(heap, value)));
            } else if !rest.is_empty() {
                entries.push((Some(dots), pairlist(heap, &rest)));
            }
        } else if let Some(arg) = matches.matched[i] {
            let value = expression(heap, actuals[arg].1);
            if value != ValueId::MISSING && !is_dots(heap, value) {
                entries.push((Some(*name), value));
            }
        }
    }
    let cdr = pairlist(heap, &entries);
    Ok(heap.alloc(RObject::Language {
        car: head,
        cdr,
        tag: ValueId::NIL,
    }))
}
