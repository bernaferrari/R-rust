use super::super::*;

pub(in crate::primitives) fn missing_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // An omitted default is missing in its own frame. A caller forwarding
    // that default supplies a promise, which may itself point to a missing
    // argument. Inspect the chain without forcing it.
    let raw = raw_args(heap, args);
    let [first] = raw.as_slice() else {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to 'missing' which requires 1",
            raw.len()
        ))
        .into());
    };
    let sym = match heap.object(*first) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(values)) if values.len() == 1 => {
            if interner.string_text(values[0]).is_empty() {
                let call = r_core::apply::condition_call(heap, interner);
                r_core::eval::set_error_call(heap, interner, call);
                return Err(
                    EvalError::TypeError("attempt to use zero-length variable name").into(),
                );
            }
            interner.intern_native_symbol(values[0])
        }
        _ => return Err(EvalError::TypeError("invalid use of 'missing'").into()),
    };
    let dots = interner.intern_symbol("...");
    let lookup = if r_core::eval::parse_dotdot_index(interner.symbol_name(sym)).is_some() {
        dots
    } else {
        sym
    };
    if r_core::env::lookup_in_frame(heap, caller_env, lookup).is_none() {
        let call = r_core::apply::condition_call(heap, interner);
        r_core::eval::set_error_call(heap, interner, call);
        return Err(EvalError::Condition(r_core::diagnostic::checked_message(
            heap,
            [
                "'missing(",
                interner.symbol_name(lookup),
                ")' did not find an argument",
            ],
        )?)
        .into());
    }
    let mut missing = false;
    let mut frame = caller_env;
    let mut name = sym;
    let mut visited = std::collections::HashSet::new();
    while visited.insert((frame, name)) {
        let value = if let Some(index) =
            r_core::eval::parse_dotdot_index(interner.symbol_name(name))
                .and_then(|n| n.checked_sub(1))
        {
            let Some(binding) = r_core::env::lookup_in_frame(heap, frame, dots) else {
                break;
            };
            let first = pairlist_parts(heap, binding.value);
            std::iter::successors(first, |(_, tail, _)| pairlist_parts(heap, *tail))
                .nth(index)
                .map_or(ValueId::MISSING, |(argument, _, _)| argument)
        } else if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, name) {
            if binding.omitted && (frame, name) == (caller_env, sym) {
                missing = true;
                break;
            }
            binding.value
        } else {
            break;
        };
        // GNU's R_MissingArg lattice exactly — the empty-name
        // symbol itself counting as missing wherever it lands,
        // directly or inside an already-forced promise, exactly
        // as methods::elNamed surfacing formals without defaults.
        let value_is_missing = |value: ValueId| {
            if value == ValueId::MISSING {
                return true;
            }
            if matches!(heap.object(value), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
            {
                return true;
            }
            if let Some(RObject::Promise { value: pval, .. }) = heap.object(value)
                && *pval != ValueId::UNBOUND
            {
                return *pval == ValueId::MISSING
                    || matches!(heap.object(*pval), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
            }
            false
        };
        if value_is_missing(value) {
            missing = true;
            break;
        }
        let Some(RObject::Promise { expr, env, value }) = heap.object(value) else {
            break;
        };
        if *value != ValueId::UNBOUND {
            break;
        }
        let Some(RObject::Symbol { name: next, .. }) = heap.object(*expr) else {
            break;
        };
        frame = *env;
        name = *next;
    }
    // GNU's missing(...) lattice exactly — TRUE exactly when
    // the frame's dots pairlist carries no arguments.
    if sym == dots {
        // GNU's missing(...) exactly — the dots cells empty
        // exactly as the frame arrangement arranges.
        missing = match r_core::eval::dots_cells(heap, interner, caller_env) {
            Some(cells) => cells.is_empty(),
            None => true,
        };
    }
    Ok(heap.alloc(RObject::Logical(vec![missing as i32])))
}

pub(in crate::primitives) fn dots_length_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // An empty dots binding is valid. No binding at all is a context
    // error, with ...elt reporting the requested index after coercion.
    let cells = r_core::eval::dots_cells(heap, interner, caller_env);
    if cells.is_none() && id != DOTS_ELT {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    }
    let cells = cells.unwrap_or_default();
    match id {
        DOTS_LENGTH => Ok(heap.alloc(RObject::Integer(vec![cells.len() as i32]))),
        DOTS_NAMES => {
            let mut any_named = false;
            let names: Vec<_> = cells
                .iter()
                .map(|(_, tag)| match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        let sym = interner.symbol_name(*name).to_string();
                        if !sym.is_empty() {
                            any_named = true;
                        }
                        interner.intern_string(&sym)
                    }
                    _ => interner.intern_string(""),
                })
                .collect();
            if !any_named {
                return Ok(ValueId::NIL);
            }
            Ok(heap.alloc(RObject::String(names)))
        }
        _ => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let raw_idx = first_real(heap, operands[0]).map_err(RSignal::from)?;
            if !raw_idx.is_finite() {
                return Err(
                    EvalError::Condition("indexing '...' with invalid index".to_string()).into(),
                );
            }
            let idx = raw_idx.trunc() as i64;
            if idx <= 0 {
                return Err(EvalError::Condition(format!(
                    "indexing '...' with non-positive index {idx}"
                ))
                .into());
            }
            let Some(dot_cells) = r_core::eval::dots_cells_in(heap, interner, caller_env, true)
            else {
                return Err(EvalError::Condition(format!(
                    "..{idx} used in an incorrect context, no ... to look in"
                ))
                .into());
            };
            let index = idx as usize;
            let Some(&(cell, _)) = dot_cells.get(index - 1) else {
                return Err(EvalError::Condition(format!(
                    "the ... list contains fewer than {index} element{}",
                    if index == 1 { "" } else { "s" }
                ))
                .into());
            };
            // The index expression does not control visibility. A fresh
            // promise may change it, while a cached value is visible.
            heap.eval.visible = true;
            if cell == ValueId::MISSING {
                return Err(EvalError::MissingArgument(format!("..{index}")).into());
            }
            force_if_promise(heap, interner, cell)
        }
    }
}

/// Unwrap nested promise chains (e.g. from `...` forwarding) to the innermost
/// promise, returning `(innermost_expr, innermost_env, any_forced)`.
fn unwrap_promise_chain(heap: &Heap, mut cur: ValueId) -> Option<(ValueId, ValueId, bool)> {
    let mut any_forced = false;
    let mut last_expr = ValueId::NIL;
    let mut last_env = ValueId::NIL;
    let mut is_promise = false;
    let mut visited = std::collections::HashSet::new();
    while visited.insert(cur) {
        match heap.object(cur) {
            Some(RObject::Promise { expr, env, value }) => {
                is_promise = true;
                if *value != ValueId::UNBOUND {
                    any_forced = true;
                }
                last_expr = *expr;
                last_env = *env;
                if matches!(heap.object(*expr), Some(RObject::Promise { .. })) {
                    cur = *expr;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    is_promise.then_some((last_expr, last_env, any_forced))
}

fn binding_introspection_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(r_core::intern::SymId, ValueId), RSignal> {
    let operands = super::forms::eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 2 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let sym = match heap.object(operands[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(v)) if !v.is_empty() => {
            let text = interner.string_text(v[0]).to_owned();
            interner.intern_symbol(&text)
        }
        _ => return Err(EvalError::TypeError("not a symbol").into()),
    };
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    Ok((sym, env))
}

fn dot_introspection_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(usize, ValueId, bool), RSignal> {
    let operands = super::forms::eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 3 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let raw_idx = first_real(heap, operands[0]).map_err(RSignal::from)?;
    if !raw_idx.is_finite() {
        return Err(EvalError::Condition("indexing '...' with invalid index".to_string()).into());
    }
    let idx = raw_idx.trunc() as i64;
    if idx <= 0 {
        return Err(
            EvalError::Condition(format!("indexing '...' with non-positive index {idx}")).into(),
        );
    }
    let env = operands[1];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let inherits = first_as_integer(heap, operands[2]) != 0;
    Ok((idx as usize, env, inherits))
}

fn dots_env_inherits_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(ValueId, bool), RSignal> {
    let operands = super::forms::eval_internal_args(heap, interner, args, caller_env)?;
    if operands.len() != 2 {
        return Err(EvalError::TypeError("wrong number of arguments").into());
    }
    let env = operands[0];
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("not an environment").into());
    }
    let inherits = first_as_integer(heap, operands[1]) != 0;
    Ok((env, inherits))
}

/// `.Internal(getBindingType(sym, env))` (R 4.6+).
pub(in crate::primitives) fn get_binding_type_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let kind = match r_core::env::lookup_in_frame(heap, env, sym) {
        None => "unbound",
        Some(binding) if binding.active => "active",
        Some(binding) if binding.value == ValueId::MISSING => "missing",
        Some(binding) => match unwrap_promise_chain(heap, binding.value) {
            Some((expr, _, false)) if expr == ValueId::MISSING => "missing",
            Some((_, _, false)) => "delayed",
            Some((_, _, true)) => "forced",
            None => "value",
        },
    };
    let s = interner.intern_string(kind);
    Ok(heap.alloc(RObject::String(vec![s])))
}

/// `.Internal(delayedBindingExpression(sym, env))` (R 4.6+).
pub(in crate::primitives) fn delayed_binding_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not delayed").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not delayed").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((expr, _, false)) => Ok(expr),
        _ => Err(EvalError::TypeError("binding is not delayed").into()),
    }
}

/// `.Internal(delayedBindingEnvironment(sym, env))` (R 4.6+).
pub(in crate::primitives) fn delayed_binding_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not delayed").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not delayed").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((_, penv, false)) => Ok(penv),
        _ => Err(EvalError::TypeError("binding is not delayed").into()),
    }
}

/// `.Internal(forcedBindingExpression(sym, env))` (R 4.6+).
pub(in crate::primitives) fn forced_binding_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (sym, env) = binding_introspection_args(heap, interner, args, caller_env)?;
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym) else {
        return Err(EvalError::TypeError("binding is not forced").into());
    };
    if binding.active {
        return Err(EvalError::TypeError("binding is not forced").into());
    }
    match unwrap_promise_chain(heap, binding.value) {
        Some((expr, _, true)) => Ok(expr),
        _ => Err(EvalError::TypeError("binding is not forced").into()),
    }
}

fn dot_cell_checked(
    heap: &Heap,
    interner: &mut SymbolInterner,
    index: usize,
    env: ValueId,
    inherits: bool,
) -> Result<ValueId, RSignal> {
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::Condition(format!(
            "..{index} used in an incorrect context, no ... to look in"
        ))
        .into());
    };
    cells.get(index - 1).map(|&(car, _)| car).ok_or_else(|| {
        EvalError::Condition(format!(
            "the ... list contains fewer than {index} element{}",
            if index == 1 { "" } else { "s" }
        ))
        .into()
    })
}

/// `.Internal(getDotType(i, env, inherits))` (R 4.6+).
pub(in crate::primitives) fn get_dot_type_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    let kind = if cell == ValueId::MISSING {
        "missing"
    } else {
        match unwrap_promise_chain(heap, cell) {
            Some((expr, _, false)) if expr == ValueId::MISSING => "missing",
            Some((_, _, false)) => "delayed",
            Some((_, _, true)) => "forced",
            None => "value",
        }
    };
    let s = interner.intern_string(kind);
    Ok(heap.alloc(RObject::String(vec![s])))
}

/// `.Internal(dotDelayedExpression(i, env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dot_delayed_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((expr, _, false)) => Ok(expr),
        _ => Err(EvalError::TypeError("dot element is not delayed").into()),
    }
}

/// `.Internal(dotDelayedEnvironment(i, env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dot_delayed_env_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((_, penv, false)) => Ok(penv),
        _ => Err(EvalError::TypeError("dot element is not delayed").into()),
    }
}

/// `.Internal(dotForcedExpression(i, env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dot_forced_expr_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    match unwrap_promise_chain(heap, cell) {
        Some((expr, _, true)) => Ok(expr),
        _ => Err(EvalError::TypeError("dot element is not forced").into()),
    }
}

/// `.Internal(dotsExist(env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dots_exist_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let exists = r_core::eval::dots_cells_in(heap, interner, env, inherits).is_some();
    Ok(heap.alloc(RObject::Logical(vec![i32::from(exists)])))
}

/// `.Internal(dotsLength(env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dots_length_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    };
    Ok(heap.alloc(RObject::Integer(vec![cells.len() as i32])))
}

/// `.Internal(dotsNames(env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dots_names_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (env, inherits) = dots_env_inherits_args(heap, interner, args, caller_env)?;
    let Some(cells) = r_core::eval::dots_cells_in(heap, interner, env, inherits) else {
        return Err(EvalError::TypeError(
            "incorrect context: the current call has no '...' to look in",
        )
        .into());
    };
    let mut any_named = false;
    let names: Vec<_> = cells
        .iter()
        .map(|(_, tag)| match heap.object(*tag) {
            Some(RObject::Symbol { name, .. }) => {
                let sym = interner.symbol_name(*name).to_string();
                if !sym.is_empty() {
                    any_named = true;
                }
                interner.intern_string(&sym)
            }
            _ => interner.intern_string(""),
        })
        .collect();
    if !any_named {
        return Ok(ValueId::NIL);
    }
    Ok(heap.alloc(RObject::String(names)))
}

/// `.Internal(dotsElt(i, env, inherits))` (R 4.6+).
pub(in crate::primitives) fn dots_elt_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (index, env, inherits) = dot_introspection_args(heap, interner, args, caller_env)?;
    let cell = dot_cell_checked(heap, interner, index, env, inherits)?;
    heap.eval.visible = true;
    if cell == ValueId::MISSING {
        return Err(EvalError::MissingArgument(format!("..{index}")).into());
    }
    force_if_promise(heap, interner, cell)
}
