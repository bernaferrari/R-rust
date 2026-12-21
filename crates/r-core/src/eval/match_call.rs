//! Structural argument matching shared by closures, primitives and match.call.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArgumentUse {
    Unused,
    Exact,
    Partial,
    Positional,
}

impl ArgumentUse {
    pub(crate) fn is_unused(self) -> bool {
        self == Self::Unused
    }
}

pub(crate) struct ArgumentMatches {
    pub(crate) matched: Vec<Option<usize>>,
    pub(crate) used_args: Vec<ArgumentUse>,
    pub(super) dots_position: Option<usize>,
}

/// Closure formals already have interned symbols. Native wrappers use
/// string literals and should not need to intern them on every invocation.
pub(crate) trait FormalName {
    fn name<'a>(&'a self, interner: &'a SymbolInterner) -> &'a str;
    fn matches(&self, interner: &SymbolInterner, tag: SymId) -> bool;
}

impl FormalName for (SymId, ValueId) {
    fn name<'a>(&'a self, interner: &'a SymbolInterner) -> &'a str {
        interner.symbol_name(self.0)
    }

    fn matches(&self, _: &SymbolInterner, tag: SymId) -> bool {
        self.0 == tag
    }
}

impl FormalName for &str {
    fn name<'a>(&'a self, _: &'a SymbolInterner) -> &'a str {
        self
    }

    fn matches(&self, interner: &SymbolInterner, tag: SymId) -> bool {
        interner.symbol_name(tag) == *self
    }
}

/// Match by argument position, never by expression identity. Two supplied
/// arguments can refer to the same expression but have different values.
/// Partial matches are reported as they occur, including before a later error.
pub(crate) fn match_positions(
    interner: &SymbolInterner,
    names: &[impl FormalName],
    args: &[(Option<SymId>, ValueId)],
    mut partial: impl FnMut(SymId, usize),
) -> Result<ArgumentMatches, RSignal> {
    let dots_position = names
        .iter()
        .position(|formal| formal.name(interner) == "...");
    let pre_dots = dots_position.unwrap_or(names.len());
    let mut matched = vec![None; names.len()];
    let mut used_args = vec![ArgumentUse::Unused; args.len()];
    let duplicate = |name: &str| {
        EvalError::Condition(format!(
            "formal argument \"{name}\" matched by multiple actual arguments"
        ))
    };

    // Exact tags take precedence even on the far side of the ellipsis.
    for (slot, formal) in names.iter().enumerate() {
        if Some(slot) == dots_position {
            continue;
        }
        for (i, &(tag, _)) in args.iter().enumerate() {
            if tag.is_some_and(|sym| formal.matches(interner, sym)) {
                if matched[slot].is_some() {
                    return Err(duplicate(formal.name(interner)).into());
                }
                matched[slot] = Some(i);
                used_args[i] = ArgumentUse::Exact;
            }
        }
    }

    // A partial match must remain visible to the next formal so an
    // ambiguous prefix is diagnosed even when unused arguments go to dots.
    for (slot, formal) in names[..pre_dots].iter().enumerate() {
        if matched[slot].is_some() {
            continue;
        }
        let name = formal.name(interner);
        for (i, &(tag, _)) in args.iter().enumerate() {
            let Some(sym) = tag else { continue };
            if used_args[i] == ArgumentUse::Exact {
                continue;
            }
            let prefix = interner.symbol_name(sym);
            if prefix.is_empty() || !name.starts_with(prefix) {
                continue;
            }
            if used_args[i] == ArgumentUse::Partial {
                return Err(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    i + 1
                ))
                .into());
            }
            if matched[slot].is_some() {
                return Err(duplicate(name).into());
            }
            partial(sym, slot);
            matched[slot] = Some(i);
            used_args[i] = ArgumentUse::Partial;
        }
    }

    // A named blank consumes its tag but leaves the formal available
    // for positional matching. An untagged blank consumes its position.
    let open = matched[..pre_dots]
        .iter_mut()
        .filter(|slot| slot.is_none_or(|i| args[i].1 == ValueId::MISSING));
    let positional = args
        .iter()
        .enumerate()
        .filter(|(_, (tag, _))| tag.is_none());
    for (slot, (i, _)) in open.zip(positional) {
        *slot = Some(i);
        used_args[i] = ArgumentUse::Positional;
    }
    Ok(ArgumentMatches {
        matched,
        used_args,
        dots_position,
    })
}

pub(super) fn match_arguments(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    formal_list: &[impl FormalName],
    arg_list: &[(Option<SymId>, ValueId)],
    caller_env: ValueId,
    call: ValueId,
) -> Result<ArgumentMatches, RSignal> {
    // Handlers can intern symbols. Queue indices during the immutable
    // scan, then deliver warnings in order before any matching error.
    let mut warnings = Vec::new();
    let result = match_positions(interner, formal_list, arg_list, |tag, slot| {
        warnings.push((tag, slot));
    });
    for (tag, slot) in warnings {
        let prefix = interner.shared_symbol_name(tag);
        let name = formal_list[slot].name(interner).to_owned();
        heap.warn_partial_argument(interner, &prefix, &name, caller_env, call)?;
    }
    let matches = result?;
    // Unused arguments are diagnosed before forcing any promises.
    if matches.dots_position.is_none() {
        let leftover: Vec<_> = arg_list
            .iter()
            .zip(&matches.used_args)
            .filter(|(_, used)| used.is_unused())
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

    Ok(matches)
}

/// Primitives receive one slot per fixed formal. A trailing ellipsis
/// accepts the remaining arguments, which stay in supplied order.
pub(crate) fn match_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    actuals: &[(Option<SymId>, ValueId)],
    caller_env: ValueId,
    names: &[&str],
) -> Result<ArgumentMatches, RSignal> {
    let mut matches = match_arguments(
        heap,
        interner,
        names,
        actuals,
        caller_env,
        heap.eval.primitive_call,
    )?;
    if let Some(i) = matches.dots_position.take() {
        matches.matched.remove(i);
    }
    Ok(matches)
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
    let actuals = collect_args(heap, args);
    let indices = match_primitive(heap, interner, &actuals, caller_env, names)?;
    Ok(indices
        .matched
        .into_iter()
        .map(|index| index.map(|i| actuals[i].1))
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
    let actuals = collect_args(heap, args);
    let env = heap
        .eval
        .contexts
        .last()
        .map(|ctx| ctx.frame)
        .or(heap.packages.global_env_id)
        .unwrap_or(ValueId::NIL);
    let origin = heap.eval.primitive_call;
    let matches = match_arguments(heap, interner, &names, &actuals, env, origin)?;
    Ok(std::array::from_fn(|i| {
        if matches.dots_position == Some(i) {
            let rest: Vec<_> = actuals
                .iter()
                .zip(&matches.used_args)
                .filter_map(|(&entry, &used)| used.is_unused().then_some(entry))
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
                .filter(|(_, used)| used.is_unused())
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
