//! Search-path traversal, `as.environment`, `pos.to.env`, `attach`, `detach`, and `list2env`.

use super::super::*;

/// GNU's list2env binding contract exactly.
pub(in crate::primitives) fn bind_list_to_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    target: ValueId,
) -> EvalResult {
    let items = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("first argument must be a named list").into()),
    };
    let element_names: Vec<String> = get_attrib(heap, interner, x, "names")
        .map(|id| string_vec(heap, interner, id))
        .unwrap_or_default();
    if !items.is_empty() && element_names.len() != items.len() {
        return Err(EvalError::TypeError(
            "names(x) must be a character vector of the same length as x",
        )
        .into());
    }
    for (pos, item) in items.iter().enumerate() {
        let name = element_names.get(pos).cloned().unwrap_or_default();
        if name.is_empty() {
            return Err(EvalError::TypeError("attempt to use zero-length variable name").into());
        }
        let sym = interner.intern_symbol(&name);
        if let Some(existing) = r_core::env::lookup_in_frame(heap, target, sym) {
            if existing.locked {
                return Err(EvalError::Condition(
                    r_core::env::EnvError::LockedBinding.message(interner.symbol_name(sym)),
                )
                .into());
            }
            if existing.active {
                let roots = heap.eval.eval_roots.frame();
                roots.protect(target);
                roots.protect(existing.value);
                for &pending in &items[pos..] {
                    roots.protect(pending);
                }
                let caller_env = heap
                    .eval
                    .contexts
                    .last()
                    .map(|ctx| ctx.frame)
                    .unwrap_or(target);
                invoke_active_write(heap, interner, existing.value, *item, caller_env)?;
                continue;
            }
        }
        r_core::env::define(heap, target, sym, *item).map_err(|error| {
            RSignal::error(EvalError::Condition(
                error.message(interner.symbol_name(sym)),
            ))
        })?;
    }
    Ok(target)
}

/// The enclosure chain from the user environment to base — GNU's search
/// path skeleton.
pub fn enclosure_chain(heap: &Heap, start: ValueId) -> Vec<ValueId> {
    let mut out = Vec::new();
    let mut cursor = start;
    for _ in 0..100 {
        if cursor == ValueId::EMPTY_ENV || cursor.is_sentinel() {
            break;
        }
        if !matches!(heap.object(cursor), Some(RObject::Environment { .. })) {
            break;
        }
        out.push(cursor);
        cursor = match heap.object(cursor) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => break,
        };
    }
    out
}

/// One environment's search-path name exactly as GNU composes it: the
/// user environment is .GlobalEnv, the chain end package:base, attached
/// environments their name attribute.
pub fn env_search_name(
    heap: &Heap,
    interner: &SymbolInterner,
    env: ValueId,
    genv: ValueId,
    is_base: bool,
) -> String {
    if env == genv {
        return ".GlobalEnv".to_string();
    }
    if let Some(n) =
        get_attrib(heap, interner, env, "name").and_then(|id| string_operand(heap, interner, id))
    {
        return n;
    }
    if is_base {
        return "package:base".to_string();
    }
    String::new()
}

/// The search-path names walking the enclosure chain from the user
/// environment — dynamic exactly as GNU after attach/detach.
pub fn search_path_names(heap: &Heap, interner: &SymbolInterner, genv: ValueId) -> Vec<String> {
    let chain = enclosure_chain(heap, genv);
    let last = chain.len().saturating_sub(1);
    chain
        .iter()
        .enumerate()
        .map(|(i, env)| env_search_name(heap, interner, *env, genv, i == last))
        .collect()
}

pub(in crate::primitives) fn as_environment_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Position and name lookup over the enclosure chain exactly as
    // GNU's search path — position 1 the user environment, the
    // chain end base; character names match .GlobalEnv and
    // package:base.
    let probe = dispatch_or_eval_probe(heap, interner, "as.environment", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
    if operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        return Err(
            EvalError::Condition("using 'as.environment(NULL)' is defunct".to_string()).into(),
        );
    }
    if matches!(heap.object(operands[0]), Some(RObject::Environment { .. })) {
        return Ok(operands[0]);
    }
    if heap.get(operands[0]).is_some_and(|slot| slot.flags.s4())
        && let Some(xdata) = get_attrib(heap, interner, operands[0], ".xData")
        && matches!(heap.object(xdata), Some(RObject::Environment { .. }))
    {
        return Ok(xdata);
    }
    if matches!(heap.object(operands[0]), Some(RObject::List(_))) {
        let target = r_core::env::new_environment(heap, ValueId::EMPTY_ENV);
        return bind_list_to_env(heap, interner, operands[0], target);
    }
    let chain_root = heap.packages.global_env_id.unwrap_or(caller_env);
    let chain = enclosure_chain(heap, chain_root);
    if let Some(idx) = match heap.object(operands[0]) {
        Some(RObject::Real(v)) => v.first().copied(),
        Some(RObject::Integer(v)) => v.first().map(|x| *x as f64),
        _ => None,
    } {
        // GNU's pos.to.env exactly: minus one answers the
        // environment the innermost closure invocation was
        // evaluated in — the calling frame exactly as the
        // context record carries — positive positions index the
        // search path outward from the global environment.
        if idx == -1.0 {
            if let Some(ctx) = heap.eval.contexts.last() {
                return Ok(ctx.callenv);
            }
            if let Some(genv) = heap.packages.global_env_id {
                return Ok(genv);
            }
            return Ok(chain.first().copied().unwrap_or(caller_env));
        }
        let pos = idx as usize;
        if pos >= 1 && pos <= chain.len() {
            return Ok(chain[pos - 1]);
        }
        return Err(EvalError::TypeError("invalid 'pos' argument").into());
    }
    let name = string_operand(heap, interner, operands[0]).unwrap_or_default();
    match name.as_str() {
        ".GlobalEnv" => Ok(chain.first().copied().unwrap_or(caller_env)),
        "package:base" => Ok(chain.last().copied().unwrap_or(caller_env)),
        _ => {
            let genv = chain.first().copied().unwrap_or(caller_env);
            for env in &chain {
                if env_search_name(heap, interner, *env, genv, false) == name {
                    return Ok(*env);
                }
            }
            // GNU's exact search-list text — the absent item named
            // exactly as do_as_environment arranges.
            Err(
                EvalError::Condition(format!("no item called \"{name}\" on the search list"))
                    .into(),
            )
        }
    }
}

pub(in crate::primitives) fn attach_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Chain insertion exactly as GNU: the environment splices in
    // directly after .GlobalEnv, its enclosure becoming whatever
    // the user environment enclosed before.
    let what_expr = pairlist_parts(heap, args).map(|(car, _, _)| car);
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU attaches lists and data frames by copying the named
    // elements into a fresh environment exactly as list2env.
    let env = match heap.object(operands[0]) {
        Some(RObject::Environment { .. }) => operands[0],
        Some(RObject::List(_)) => {
            let fresh = r_core::env::new_environment(heap, caller_env);
            if let Some(RObject::List(items)) = heap.object(operands[0]) {
                let items = items.clone();
                let names = attrib_names(heap, interner, operands[0]);
                for (index, item) in items.iter().enumerate() {
                    if let Some(text) = names.get(index)
                        && !text.is_empty()
                    {
                        let sym = interner.intern_symbol(text);
                        let _ = r_core::env::define(heap, fresh, sym, *item);
                    }
                }
            }
            fresh
        }
        _ => return Err(EvalError::TypeError("attach requires an environment").into()),
    };
    let mut name = String::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        if let Some(RObject::Symbol { name: tag_sym, .. }) = heap.object(tag)
            && interner.symbol_name(*tag_sym) == "name"
        {
            let v = eval(heap, interner, car, caller_env)?;
            name = string_operand(heap, interner, v).unwrap_or_default();
        }
        cursor = next;
    }
    if name.is_empty()
        && let Some(expr) = what_expr
    {
        // attach's default is deparse1(substitute(what), backtick=FALSE):
        // attach(mtcars) enters the search path as "mtcars" without any
        // explicit name argument.
        name = r_core::print::deparse_with_backtick(heap, interner, expr, false);
    }
    let env = if !name.is_empty() {
        let name_obj = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
        copy_with_attrib(heap, interner, env, "name", name_obj).map_err(RSignal::from)?
    } else {
        env
    };
    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let old_enclos = match heap.object(genv) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => ValueId::EMPTY_ENV,
    };
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(env) {
        *enclos = old_enclos;
    }
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(genv) {
        *enclos = env;
    }
    heap.eval.visible = false;
    Ok(env)
}

pub(in crate::primitives) fn detach_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU detach is the R-level function
    // function(name, pos = 2L, ..., character.only = FALSE): a missing name
    // selects pos, a numeric literal name is itself the position, and every
    // other unevaluated name deparses before matching search(). Match the
    // call structurally first so detaching never forces a substituted name.
    let slots = r_core::eval::match_fixed_arguments(
        heap,
        interner,
        args,
        ["name", "pos", "unload", "character.only", "force"],
    )?;
    let mut character_only = false;
    if let Some(expr) = slots[3] {
        let evaluated = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        character_only = first_as_logical(heap, value).unwrap_or(0) != 0;
    }

    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let search_names = search_path_names(heap, interner, genv);
    let mut pos: Option<i32> = None;
    if let Some(name_expr) = slots[0] {
        let name_text = if character_only {
            let evaluated = eval(heap, interner, name_expr, caller_env)?;
            let value = force_if_promise(heap, interner, evaluated)?;
            string_operand(heap, interner, value).unwrap_or_default()
        } else {
            match heap.object(name_expr) {
                Some(RObject::Integer(values)) => {
                    pos = values.first().copied();
                    String::new()
                }
                Some(RObject::Real(values)) => {
                    pos = values.first().map(|v| {
                        if v.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            v.trunc() as i32
                        }
                    });
                    String::new()
                }
                Some(RObject::String(values)) => values
                    .first()
                    .map(|text| interner.string_text(*text).to_string())
                    .unwrap_or_default(),
                _ => r_core::print::deparse_with_backtick(heap, interner, name_expr, false),
            }
        };
        if pos.is_none() {
            pos = search_names
                .iter()
                .position(|candidate| candidate == &name_text)
                .map(|index| index as i32 + 1);
            if pos.is_none() {
                return Err(EvalError::Condition("invalid 'name' argument".to_string()).into());
            }
        }
    }
    if pos.is_none() {
        pos = Some(match slots[1] {
            Some(expr) => {
                let evaluated = eval(heap, interner, expr, caller_env)?;
                let value = force_if_promise(heap, interner, evaluated)?;
                first_as_integer(heap, value)
            }
            None => 2,
        });
    }
    let pos = pos.unwrap_or(2);
    if pos == 1 {
        return Err(EvalError::Condition("invalid 'pos' argument".to_string()).into());
    }
    if pos == r_core::object::NA_INTEGER || pos < 0 || pos as usize > search_names.len() || pos == 0
    {
        return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
    }
    if search_names.get(pos as usize - 1).map(String::as_str) == Some("package:base") {
        return Err(
            EvalError::Condition("detaching \"package:base\" is not allowed".to_string()).into(),
        );
    }

    // Chain excision exactly as GNU's internal detach(pos): the selected
    // environment drops out, its predecessor inheriting its enclosure.
    let chain = enclosure_chain(heap, genv);
    let index = pos as usize - 1;
    if index >= chain.len() {
        return Err(EvalError::Condition("subscript out of bounds".to_string()).into());
    }
    let target = chain[index];
    let pred = chain[index - 1];
    if let Some(pkg) = search_names[index].strip_prefix("package:") {
        let ns = heap.packages.package_registry.get(pkg).copied();
        let hook_path = crate::primitives::packages::package_hook_path(heap, interner, ns, pkg);
        crate::primitives::packages::run_user_hooks(
            heap, interner, pkg, &hook_path, "detach", true,
        )?;
    }
    unlink_environment(heap, pred, target);
    heap.eval.visible = false;
    Ok(target)
}

pub(in crate::primitives) fn unlink_environment(heap: &mut Heap, pred: ValueId, target: ValueId) {
    let next_enclos = match heap.object(target) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => ValueId::EMPTY_ENV,
    };
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(pred) {
        *enclos = next_enclos;
    }
}

pub(in crate::primitives) fn pos_to_env_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    as_environment_builtin(heap, interner, args, caller_env)
}
