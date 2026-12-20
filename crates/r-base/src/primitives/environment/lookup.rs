//! Variable lookup (`get`/`get0`/`exists`), `find`, `ls`, and `env2list`.

use super::super::*;
use super::bindings::read_binding;
use super::search_path::search_path_names;

/// `.Internal(ls(envir, all.names, sorted))` — binding names of one
/// already-resolved environment frame. GNU's user-facing closure owns the
/// name/pos bridge and regex filtering; this internal entry only enumerates,
/// hides dot-prefixed bindings unless requested, and optionally sorts.
pub fn ls_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    all_names: bool,
    sorted: bool,
) -> EvalResult {
    let mut names: Vec<String> = Vec::new();
    if let Some(RObject::Environment { frame, .. }) = heap.object(env) {
        match frame {
            r_core::object::EnvFrame::Hash(map) => {
                for (sym, binding) in map.gnu_entries(interner) {
                    if binding.value != ValueId::UNBOUND {
                        names.push(interner.symbol_name(sym).to_string());
                    }
                }
            }
            ordered => {
                // GNU's pairlist frames add new cells at the head, so the
                // unsorted scan is newest-first. OrderedBindings stores
                // insertion order for serialization; reverse it here just
                // as env2list's GNU enumeration path does.
                for (sym, binding) in ordered.ordered_bindings().unwrap_or_default().iter().rev() {
                    if binding.value != ValueId::UNBOUND {
                        names.push(interner.symbol_name(*sym).to_string());
                    }
                }
            }
        }
    }
    // GNU never enumerates empty print names (partially unnamed list
    // elements converted to environments are unreachable), and hides
    // dot-prefixed bindings unless all.names=TRUE.
    names.retain(|n| !n.is_empty());
    if !all_names {
        names.retain(|n| !n.starts_with('.'));
    }
    if sorted {
        names.sort();
    }
    let interned: Vec<r_core::intern::InternedStr> =
        names.iter().map(|n| interner.intern_string(n)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::primitives) enum Lookup {
    Get,
    Get0,
    Exists,
}

/// The shared internal behind base's get, get0 and exists wrappers.
pub(in crate::primitives) fn lookup_variable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    operation: Lookup,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let arity = if operation == Lookup::Get0 { 5 } else { 4 };
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, arity, &roots)?;
    let sym = match heap.object(values[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        Some(RObject::String(names)) if names.len() > 1 => {
            return Err(EvalError::TypeError("first argument has length > 1").into());
        }
        Some(RObject::String(names))
            if names.len() == 1 && !interner.string_text(names[0]).is_empty() =>
        {
            let name = interner.string_text(names[0]).to_owned();
            interner.intern_symbol(&name)
        }
        _ => return Err(EvalError::TypeError("invalid first argument").into()),
    };
    let mut frame = values[1];
    if frame != ValueId::EMPTY_ENV
        && !matches!(heap.object(frame), Some(RObject::Environment { .. }))
    {
        return Err(EvalError::TypeError("invalid 'envir' argument").into());
    }
    let mode = string_operand(heap, interner, values[2])
        .ok_or(EvalError::TypeError("invalid 'mode' argument"))?;
    let required = match mode.as_str() {
        "integer" | "double" | "numeric" => "numeric",
        "closure" | "special" | "builtin" | "function" => "function",
        "name" => "symbol",
        "call" => "language",
        "any" | "NULL" | "symbol" | "pairlist" | "language" | "environment" | "logical"
        | "complex" | "character" | "list" | "expression" | "raw" | "S4" | "object"
        | "externalptr" | "weakref" | "bytecode" | "promise" | "..." => &mode,
        _ => return Err(EvalError::Condition(format!("invalid 'mode' argument '{mode}'")).into()),
    };
    let inherits = match heap.object(values[3]) {
        Some(RObject::Integer(v) | RObject::Logical(v)) => v
            .first()
            .filter(|n| **n != r_core::object::NA_INTEGER)
            .map(|n| *n != 0),
        Some(RObject::Real(v)) => v.first().filter(|n| !n.is_nan()).map(|n| *n != 0.0),
        _ => None,
    }
    .ok_or(EvalError::TypeError("invalid 'inherits' argument"))?;
    while let Some(RObject::Environment { enclos, .. }) = heap.object(frame) {
        let parent = *enclos;
        if let Some(binding) = r_core::env::lookup_in_frame(heap, frame, sym) {
            if operation == Lookup::Exists && required == "any" {
                return Ok(heap.alloc(RObject::Logical(vec![1])));
            }
            // GNU's get implementation detects the missing-argument sentinel
            // (ValueId::MISSING or empty symbol from alist(.=)$.) before mode
            // filtering or promise forcing and raises the classed
            // getMissingError introspection depends on; exists() still treats
            // the binding as present.
            let is_missing_arg = |heap: &Heap, interner: &SymbolInterner, v: ValueId| {
                v == ValueId::MISSING
                    || matches!(
                        heap.object(v),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
                    )
            };
            if is_missing_arg(heap, interner, binding.value) && operation != Lookup::Exists {
                let name = interner.symbol_name(sym).to_owned();
                return Err(EvalError::GetMissingArgument(name).into());
            }
            let value = read_binding(heap, interner, binding, frame)?;
            if is_missing_arg(heap, interner, value) && operation != Lookup::Exists {
                let name = interner.symbol_name(sym).to_owned();
                return Err(EvalError::GetMissingArgument(name).into());
            }
            if required == "any" || lookup_mode(heap, value) == required {
                return Ok(if operation == Lookup::Exists {
                    heap.alloc(RObject::Logical(vec![1]))
                } else {
                    value
                });
            }
        }
        if !inherits {
            break;
        }
        frame = parent;
    }
    let name = interner.symbol_name(sym);
    match operation {
        Lookup::Exists => Ok(heap.alloc(RObject::Logical(vec![0]))),
        Lookup::Get0 => Ok(values[4]),
        Lookup::Get if required == "any" => Err(EvalError::UnboundVariable(name.to_owned()).into()),
        Lookup::Get => {
            let message = format!("object '{name}' of mode '{mode}' was not found");
            if r_core::apply::has_condition_handlers(heap) {
                let name = name.to_owned();
                let call = r_core::apply::condition_call(heap, interner);
                let condition = r_core::apply::make_condition(
                    heap,
                    interner,
                    &message,
                    call,
                    &["objectNotFoundError", "error", "condition"],
                    Some((&name, &mode)),
                )?;
                r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
                heap.conditions.error_signaled = true;
            }
            Err(EvalError::Condition(message).into())
        }
    }
}

fn lookup_mode(heap: &Heap, value: ValueId) -> &'static str {
    match heap.object(value) {
        None | Some(RObject::Nil) => "NULL",
        Some(RObject::Real(_) | RObject::Integer(_)) => "numeric",
        Some(RObject::Altrep(provider)) => match provider.logical_type() {
            r_core::object::AltrepLogicalType::Logical => "logical",
            r_core::object::AltrepLogicalType::Integer
            | r_core::object::AltrepLogicalType::Real => "numeric",
            _ => "unknown",
        },
        Some(RObject::Primitive(_) | RObject::Closure { .. }) => "function",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => types::type_name(heap, value),
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::String(_)) => "character",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::WeakRef { .. }) => "weakref",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::S4Object) if !heap.get(value).is_some_and(|slot| slot.flags.s4()) => "object",
        Some(RObject::S4Object) => "S4",
    }
}

/// find(x, mode, numeric) — the two-element search path the new world
/// models exactly as GNU's user-first ordering: position 1 ".GlobalEnv",
/// position 2 "package:base". The character form returns the environment
/// name; numeric=TRUE returns the position as a named integer.
pub fn find_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (positional, named) = collect_order_args(heap, interner, args, caller_env)?;
    let what = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("find requires an argument"))?;
    let name = string_operand(heap, interner, what).unwrap_or_default();
    let numeric = flag_lookup(heap, &positional, &named, "numeric", usize::MAX)
        .map(|v| logical_or_na(heap, v).unwrap_or(false))
        .unwrap_or(false);
    let mode_filter = flag_lookup(heap, &positional, &named, "mode", usize::MAX)
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "any".to_string());

    let sym = interner.intern_symbol(&name);
    // Walk the chain from the user environment: the first frame holding the
    // binding decides, positions counted in search order exactly as GNU.
    let mut cursor = caller_env;
    let mut position = 0i32;
    let mut found: Option<(i32, ValueId)> = None;
    for _ in 0..100 {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            break;
        }
        position += 1;
        if let Some(binding) = r_core::env::lookup_in_frame(heap, cursor, sym) {
            // The .GlobalEnv self-reference inside base is not a user
            // binding — GNU reports it at its true home exactly like any
            // other base binding.
            found = Some((position, binding.value));
            break;
        }
        cursor = match heap.object(cursor) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => break,
        };
    }
    let empty_result =
        |heap: &mut Heap, interner: &mut SymbolInterner, numeric: bool| -> EvalResult {
            if numeric {
                let result = heap.alloc(RObject::Integer(Vec::new()));
                let names = heap.alloc(RObject::String(Vec::new()));
                copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
            } else {
                Ok(heap.alloc(RObject::String(Vec::new())))
            }
        };
    let (position, value) = match found {
        Some(pair) => pair,
        None => return empty_result(heap, interner, numeric),
    };
    // mode filtering — "function" admits only closures and primitives
    // exactly as GNU's mode test.
    if mode_filter == "function" {
        let is_function = matches!(
            heap.object(value),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        );
        if !is_function {
            return empty_result(heap, interner, numeric);
        }
    }
    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let chain_names = search_path_names(heap, interner, genv);
    let env_name: &str = chain_names
        .get((position - 1).max(0) as usize)
        .map(|s| s.as_str())
        .unwrap_or("package:base");
    if numeric {
        let result = heap.alloc(RObject::Integer(vec![position]));
        let names = heap.alloc(RObject::String(vec![interner.intern_string(env_name)]));
        copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
    } else {
        Ok(heap.alloc(RObject::String(vec![interner.intern_string(env_name)])))
    }
}

pub(in crate::primitives) fn ls_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_ls exactly — .Internal(ls(envir, all.names, sorted)) is a
    // positional three-argument internal entry. The user-facing closure in
    // base/R/attach.R owns name/pos resolution and pattern filtering.
    let raw = raw_args(heap, args);
    if raw.len() != 3 {
        let count = raw.len();
        let message = if count == 1 {
            format!("{count} argument passed to .Internal(ls) which requires 3")
        } else {
            format!("{count} arguments passed to .Internal(ls) which requires 3")
        };
        return Err(EvalError::Condition(message).into());
    }
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    let env = operands[0];
    if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        return Err(EvalError::Condition("invalid 'envir' argument".to_string()).into());
    }
    // C-level asLogical is deliberately lenient here: unsupported, empty,
    // and NA inputs become NA_LOGICAL, which do_ls then treats as FALSE.
    let logical_flag = |value: ValueId| -> bool {
        match heap.object(value) {
            Some(RObject::Logical(values)) => values
                .first()
                .is_some_and(|value| *value != 0 && *value != r_core::object::NA_INTEGER),
            Some(RObject::Integer(values)) => values
                .first()
                .is_some_and(|value| *value != 0 && *value != r_core::object::NA_INTEGER),
            Some(RObject::Real(values)) => values
                .first()
                .is_some_and(|value| *value != 0.0 && !value.is_nan()),
            Some(RObject::Complex(values)) => values.first().is_some_and(|value| {
                (value.r != 0.0 || value.i != 0.0) && !value.r.is_nan() && !value.i.is_nan()
            }),
            Some(RObject::String(values)) => values.first().is_some_and(|value| {
                matches!(interner.string_text(*value), "T" | "True" | "TRUE" | "true")
            }),
            Some(RObject::Raw(values)) => values.first().is_some_and(|value| *value != 0),
            _ => false,
        }
    };
    let all_names = logical_flag(operands[1]);
    let sorted = logical_flag(operands[2]);
    ls_primitive(heap, interner, env, all_names, sorted)
}

pub(in crate::primitives) fn env2list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let env = operands[0];
    let logical_at = |idx: usize| match heap.object(operands[idx]) {
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0) != 0,
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) != 0.0,
        _ => false,
    };
    let all_names = logical_at(1);
    let sorted = logical_at(2);
    let frame_entries: Vec<(r_core::intern::SymId, r_core::object::Binding)> =
        match heap.object(env) {
            Some(RObject::Environment { frame, .. }) => match frame {
                r_core::object::EnvFrame::Hash(map) => map
                    .gnu_entries(interner)
                    .into_iter()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .collect(),
                ordered => ordered
                    .ordered_bindings()
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .filter(|(_, binding)| binding.value != ValueId::UNBOUND)
                    .map(|(sym, binding)| (*sym, *binding))
                    .collect(),
            },
            _ => {
                return Err(EvalError::TypeError("argument must be an environment").into());
            }
        };
    let mut rows: Vec<(String, r_core::object::Binding)> = frame_entries
        .into_iter()
        .map(|(sym, binding)| (interner.symbol_name(sym).to_string(), binding))
        .filter(|(name, _)| all_names || !name.starts_with('.'))
        .collect();
    if sorted {
        rows.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let mut values = Vec::with_capacity(rows.len());
    let mut names = Vec::with_capacity(rows.len());
    for (name, binding) in rows {
        values.push(read_binding(heap, interner, binding, env)?);
        names.push(interner.intern_string(&name));
    }
    let result = heap.alloc(RObject::List(values));
    if names.is_empty() {
        // GNU deliberately leaves names NULL on the empty environment —
        // even when all.names/sorted were supplied.
        return Ok(result);
    }
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}
