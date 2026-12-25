use super::*;

/// Read one tagged logical argument without disturbing positionals — the
/// regex family shared flag extraction.
/// Read one tagged logical argument answering true only when the tag
/// binds FALSE exactly — the negative-flag extraction for allow_ forms.
pub fn args_has_false_tag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    want: &str,
) -> bool {
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some(want)
            && let Ok(v) = eval(heap, interner, car, caller_env)
            && let Some(RObject::Logical(vals)) = heap.object(v)
            && !vals.is_empty()
            && vals[0] == 0
        {
            return true;
        }
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
    }
    false
}

pub fn has_true_tag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    want: &str,
) -> bool {
    let mut cursor = args;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        if tag_name.as_deref() == Some(want)
            && let Ok(value) = eval(heap, interner, car, caller_env)
        {
            return logical_scalar(heap, value);
        }
        cursor = next;
    }
    false
}

/// The option store lives on the heap as an insertion-ordered association
/// exactly as GNU's session options; width defaults to 80 as GNU.
pub fn lookup_option(heap: &Heap, interner: &mut SymbolInterner, name: &str) -> Option<ValueId> {
    let _ = interner;
    heap.eval
        .options
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| *value)
        .or_else(|| {
            if name == "width" {
                // The one default the slice honors — everything else reads
                // NULL exactly as an unset custom option does.
                heap.eval.options_width_fallback
            } else {
                None
            }
        })
}

/// `options(...)` — tagged pairs set values and the result carries the
/// previous values as a named list; bare string arguments query the named
/// options exactly as GNU's query form.
pub fn options_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if heap.eval.options_width_fallback.is_none() {
        let fallback = heap.alloc(RObject::Real(vec![80.0]));
        heap.eval.options_width_fallback = Some(fallback);
    }
    let roots = heap.eval.eval_roots.frame();
    let mut supplied = Vec::new();
    let mut cursor = args;
    while let Some((car, next, tag)) = pairlist_parts(heap, cursor) {
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        roots.protect(value);
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
            _ => String::new(),
        };
        supplied.push((name, value));
        cursor = next;
    }

    let mut result_set = Vec::new();
    if supplied.is_empty() {
        heap.eval.visible = true;
        result_set.clone_from(&heap.eval.options);
        result_set.sort_by(|(left, _), (right, _)| left.cmp(right));
    } else {
        if let [(tag, value)] = supplied.as_slice()
            && tag.is_empty()
        {
            if let Some(RObject::List(items)) = heap.object(*value) {
                supplied = if items.is_empty() {
                    Vec::new()
                } else {
                    let names = get_attrib(heap, interner, *value, "names")
                        .and_then(|names| match heap.object(names) {
                            Some(RObject::String(names)) if names.len() == items.len() => {
                                Some(names)
                            }
                            _ => None,
                        })
                        .ok_or(EvalError::TypeError("list argument has no valid names"))?;
                    names
                        .iter()
                        .zip(items)
                        .map(|(&name, &value)| (interner.string_text(name).to_owned(), value))
                        .collect()
                };
            } else if *value == ValueId::NIL {
                supplied.clear();
            }
        }
        let mut visible = false;
        let mut changed = false;
        // GNU validates max.print through asInteger()'s range-checked
        // coercion: non-finite and out-of-range doubles warn before the
        // resulting NA is rejected as an invalid option value. The warning
        // must pass through the calling-handler mechanism because
        // tools::assertCondition observes and muffles it before collecting
        // the following error.
        for (name, value) in &supplied {
            if matches!(name.as_str(), "max.print" | "nwarnings")
                && real_outside_integer_range(heap, *value)
            {
                // GNU's findCall attribution exactly — the primitive's own
                // invocation names the warning, not the innermost context.
                crate::primitives::conditions::signal_warning_with_call(
                    heap,
                    interner,
                    "NAs introduced by coercion to integer range",
                    caller_env,
                    heap.eval.primitive_call,
                )?;
            }
            if name == "matprod"
                && let Some(RObject::String(v)) = heap.object(*value)
                && v.first()
                    .is_some_and(|&s| interner.string_text(s) == "default.simd")
            {
                conditions::signal_warning_with_call(
                    heap,
                    interner,
                    "OpenMP SIMD is not supported in this build of R",
                    caller_env,
                    heap.eval.primitive_call,
                )?;
            }
            if name == "OutDec"
                && let Some(RObject::String(values)) = heap.object(*value)
                && values.len() == 1
            {
                let text = interner.string_text(values[0]);
                if text != "\0NA" && text.chars().count() != 1 {
                    crate::primitives::conditions::signal_warning_with_call(
                        heap,
                        interner,
                        "'OutDec' must be a string of one character",
                        caller_env,
                        heap.eval.primitive_call,
                    )?;
                }
            }
            if name == "scipen"
                && *value != ValueId::NIL
                && let Ok((_, Some(warn_msg))) = validate_scipen_option(heap, *value)
            {
                conditions::signal_warning_with_call(
                    heap,
                    interner,
                    &warn_msg,
                    caller_env,
                    heap.eval.primitive_call,
                )?;
            }
        }
        let outcome = (|| -> Result<(), EvalError> {
            for (name, value) in supplied {
                let (name, old) = if name.is_empty() {
                    let Some(RObject::String(values)) = heap.object(value) else {
                        return Err(EvalError::TypeError("invalid argument"));
                    };
                    let name = values
                        .first()
                        .ok_or(EvalError::TypeError("invalid argument"))?;
                    let name = interner.string_text(*name).to_owned();
                    visible = true;
                    let old = lookup_option(heap, interner, &name).unwrap_or(ValueId::NIL);
                    (name, old)
                } else {
                    if name == "matprod"
                        && value != ValueId::NIL
                        && !matches!(heap.object(value),Some(RObject::String(v)) if v.first().is_some_and(|&s|matches!(interner.string_text(s),"default"|"internal"|"blas"|"default.simd")))
                    {
                        return Err(EvalError::Condition("invalid value for 'matprod'".into()));
                    }
                    let value = checked_option_value(heap, &name, value)?;
                    // No callbacks run between the first write and synchronization.
                    // Check both targets once before any mutation or side effect.
                    if !changed {
                        crate::session::dot_options_targets(heap)?;
                    }
                    if name == "nwarnings" {
                        heap.conditions.pending_warnings.clear();
                    }
                    let old = lookup_option(heap, interner, &name).unwrap_or(ValueId::NIL);
                    let slot = heap.eval.options.iter().position(|(key, _)| *key == name);
                    match (slot, value) {
                        (Some(index), ValueId::NIL) => {
                            heap.eval.options.remove(index);
                        }
                        (None, ValueId::NIL) => {}
                        (Some(index), value) => heap.eval.options[index].1 = value,
                        (None, value) => heap.eval.options.push((name.clone(), value)),
                    }
                    changed = true;
                    (name, old)
                };
                roots.protect(old);
                result_set.push((name, old));
            }
            Ok(())
        })();
        // A failed later option may follow a successful change. Synchronize
        // the visible bindings in either case, preserving the first error.
        let sync = if changed {
            crate::session::sync_dot_options(heap, interner)
        } else {
            Ok(())
        };
        outcome.and(sync)?;
        heap.eval.visible = visible;
    }
    let items: Vec<ValueId> = result_set.iter().map(|(_, v)| *v).collect();
    let names: Vec<r_core::intern::InternedStr> = result_set
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let result = heap.alloc(RObject::List(items));
    if !names.is_empty() {
        let names_vec = heap.alloc(RObject::String(names));
        return copy_with_attrib(heap, interner, result, "names", names_vec).map_err(RSignal::from);
    }
    Ok(result)
}

fn real_outside_integer_range(heap: &Heap, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Real(values)) => values.first().is_some_and(|x| {
            !x.is_nan() && (!x.is_finite() || *x >= 2147483648.0 || *x < -2147483648.0)
        }),
        _ => false,
    }
}

/// GNU's asInteger conversion for the scalar integer-valued options: finite
/// in-range doubles truncate, non-finite/out-of-range doubles become NA
/// (the caller emits the range warning), and NaN/NA become NA quietly.
fn first_integer_like_gnu(heap: &Heap, value: ValueId) -> i32 {
    if let Some(RObject::Real(values)) = heap.object(value)
        && let Some(x) = values.first()
    {
        if x.is_nan() || !x.is_finite() || *x >= 2147483648.0 || *x < -2147483648.0 {
            return r_core::object::NA_INTEGER;
        }
        return *x as i32;
    }
    coercion::first_as_integer(heap, value)
}

fn checked_option_value(heap: &mut Heap, name: &str, value: ValueId) -> Result<ValueId, EvalError> {
    if value == ValueId::NIL {
        const REQUIRED: &[&str] = &[
            "prompt",
            "continue",
            "expressions",
            "width",
            "deparse.cutoff",
            "digits",
            "echo",
            "quiet",
            "verbose",
            "check.bounds",
            "keep.source",
            "keep.source.pkgs",
            "keep.parse.data",
            "keep.parse.data.pkgs",
            "warning.length",
            "nwarnings",
            "OutDec",
            "CBoundsCheck",
            "matprod",
            "PCRE_study",
            "PCRE_use_JIT",
            "PCRE_limit_recursion",
            "rl_word_breaks",
            "max.contour.segments",
            "warnPartialMatchDollar",
            "warnPartialMatchArgs",
            "warnPartialMatchAttr",
            "showWarnCalls",
            "showErrorCalls",
            "showNCalls",
            "browserNLdisabled",
            "warn",
            "max.print",
            "show.error.messages",
            "scipen",
        ];
        return if REQUIRED.contains(&name) {
            Err(EvalError::Condition(format!(
                "option '{name}' cannot be deleted"
            )))
        } else {
            Ok(value)
        };
    }
    if name == "warning.expression"
        && !matches!(
            heap.object(value),
            Some(RObject::Language { .. } | RObject::Expression(_))
        )
    {
        return Err(EvalError::TypeError(
            "invalid value for 'warning.expression'",
        ));
    }
    // GNU options.c's check_TRUE_FALSE rule: these flags admit exactly
    // one non-NA logical element, with no numeric or length-one coercion.
    const TRUE_FALSE: &[&str] = &[
        "show.error.messages",
        "catch.script.errors",
        "warnPartialMatchDollar",
        "warnPartialMatchArgs",
        "warnPartialMatchAttr",
        "showWarnCalls",
        "showErrorCalls",
        "browserNLdisabled",
        "CBoundsCheck",
    ];
    if TRUE_FALSE.contains(&name) {
        let valid = match heap.object(value) {
            Some(RObject::Logical(values)) => {
                values.len() == 1 && values[0] != r_core::object::NA_INTEGER
            }
            _ => false,
        };
        return if valid {
            Ok(value)
        } else {
            Err(EvalError::Condition(format!("invalid value for '{name}'")))
        };
    }
    if name == "scipen" {
        let (k, _) = validate_scipen_option(heap, value)?;
        return Ok(heap.alloc(RObject::Integer(vec![k])));
    }
    let integer = match name {
        "max.print" | "nwarnings" | "digits" | "width" | "warn" | "warning.length"
        | "expressions" => first_integer_like_gnu(heap, value),
        _ => return Ok(value),
    };
    let error = match name {
        "digits" if !(1..=22).contains(&integer) => "invalid 'digits' parameter, allowed 1...22",
        "width" if !(10..=10000).contains(&integer) => {
            "invalid 'width' parameter, allowed 10...10000"
        }
        "expressions" if !(25..=500000).contains(&integer) => {
            "invalid 'expressions' parameter, allowed 25...500000"
        }
        "nwarnings" if integer < 1 => "invalid value for 'nwarnings'",
        "max.print" if integer < 1 => "invalid value for 'max.print'",
        "warn" if integer == r_core::object::NA_INTEGER => "invalid value for 'warn'",
        "warning.length" if !(100..=8170).contains(&integer) => {
            "invalid value for 'warning.length'"
        }
        _ => return Ok(heap.alloc(RObject::Integer(vec![integer]))),
    };
    Err(EvalError::TypeError(error))
}

fn validate_scipen_option(heap: &Heap, value: ValueId) -> Result<(i32, Option<String>), EvalError> {
    const MIN_SCIPEN: i32 = -9;
    const MAX_SCIPEN: i32 = 9999;
    let raw = match heap.object(value) {
        Some(RObject::Integer(v)) if v.len() == 1 => v[0],
        Some(RObject::Real(v)) if v.len() == 1 => {
            let x = v[0];
            if x.is_nan() {
                r_core::object::NA_INTEGER
            } else if x < (i32::MIN as f64 + 1.0) || x > (i32::MAX as f64) {
                let formatted = r_core::print::format_real_scalar_d(x, 6);
                return Err(EvalError::Condition(format!(
                    "setting scipen={formatted} is out of range"
                )));
            } else {
                x as i32
            }
        }
        _ => return Err(EvalError::TypeError("invalid 'scipen'")),
    };
    if raw == r_core::object::NA_INTEGER {
        Ok((0, Some(format!("invalid 'scipen' {raw}, used 0"))))
    } else if raw < MIN_SCIPEN {
        Ok((
            MIN_SCIPEN,
            Some(format!("invalid 'scipen' {raw}, used {MIN_SCIPEN}")),
        ))
    } else if raw > MAX_SCIPEN {
        Ok((
            MAX_SCIPEN,
            Some(format!("invalid 'scipen' {raw}, used {MAX_SCIPEN}")),
        ))
    } else {
        Ok((raw, None))
    }
}

pub(super) fn memory_profile_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // GNU's 24-type named integer vector in canonical order.
    let type_names = [
        "NULL",
        "symbol",
        "pairlist",
        "closure",
        "environment",
        "promise",
        "language",
        "special",
        "builtin",
        "char",
        "logical",
        "integer",
        "double",
        "complex",
        "character",
        "...",
        "any",
        "list",
        "expression",
        "bytecode",
        "externalptr",
        "weakref",
        "raw",
        "S4",
    ];
    // Count objects actually resident in this session. NULL and the
    // interned string table live outside the arena. Inspect ALTREP through
    // its declared logical type, without allocating its dense backing.
    let mut counts = vec![0i32; type_names.len()];
    counts[0] = 1;
    counts[9] = i32::try_from(interner.string_count()).unwrap_or(i32::MAX);
    for (i, object) in heap.live_objects().enumerate() {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let index = match object {
            RObject::Nil => 0,
            RObject::Symbol { .. } => 1,
            RObject::Pairlist { .. } => 2,
            RObject::Closure { .. } => 3,
            RObject::Environment { .. } => 4,
            RObject::Promise { .. } => 5,
            RObject::Language { .. } => 6,
            RObject::Primitive(id) if id.is_special() => 7,
            RObject::Primitive(_) => 8,
            RObject::Logical(_) => 10,
            RObject::Integer(_) => 11,
            RObject::Real(_) => 12,
            RObject::Complex(_) => 13,
            RObject::String(_) => 14,
            RObject::List(_) => 17,
            RObject::Expression(_) => 18,
            RObject::Bytecode(_) => 19,
            RObject::External(_) => 20,
            RObject::WeakRef { .. } => 21,
            RObject::Raw(_) => 22,
            RObject::S4Object => 23,
            RObject::Altrep(provider) => match provider.logical_type() {
                r_core::object::AltrepLogicalType::Logical => 10,
                r_core::object::AltrepLogicalType::Integer => 11,
                r_core::object::AltrepLogicalType::Real => 12,
                r_core::object::AltrepLogicalType::Unknown => 16,
            },
        };
        counts[index] = counts[index].saturating_add(1);
    }
    let result = heap.alloc(RObject::Integer(counts));
    let names: Vec<_> = type_names
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn gctorture_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    extended: bool,
) -> EvalResult {
    let (gap, wait) = if extended {
        // inhibit_release is evaluated even without a PROTECTCHECK build.
        let slots = bind_formals(
            heap,
            interner,
            args,
            caller_env,
            &["step", "wait", "inhibit_release"],
        )?;
        let step = slots[0].ok_or(EvalError::TypeError(
            "argument \"step\" is missing, with no default",
        ))?;
        (
            first_integer_like_gnu(heap, step),
            slots[1].map_or(0, |value| first_integer_like_gnu(heap, value)),
        )
    } else {
        let slots = bind_formals(heap, interner, args, caller_env, &["on"])?;
        (
            slots[0].map_or(1, |value| first_integer_like_gnu(heap, value)),
            0,
        )
    };
    let prior = heap.arena.gctorture_gap;
    if gap >= 0 {
        heap.arena.gctorture_gap = gap;
        heap.arena.gctorture_wait = if gap > 0 && wait > 0 { wait } else { gap };
    }
    Ok(heap.alloc(if extended {
        RObject::Integer(vec![prior])
    } else {
        RObject::Logical(vec![i32::from(prior > 0)])
    }))
}

pub(super) fn get_option_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if heap.eval.options_width_fallback.is_none() {
        let fallback = heap.alloc(RObject::Real(vec![80.0]));
        heap.eval.options_width_fallback = Some(fallback);
    }
    // One or two operands exactly as GNU — the second rides as the
    // default for absent options and is only forced when the option is
    // absent (and not a passed-down missing formal).
    let raw = raw_args(heap, args);
    if raw.is_empty() {
        return Err(EvalError::TypeError("getOption requires an option name").into());
    }
    let first = eval(heap, interner, raw[0], caller_env)?;
    let first = force_if_promise(heap, interner, first)?;
    let name = match heap.object(first) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            interner.string_text(vals[0]).to_string()
        }
        _ => String::new(),
    };
    if let Some(value) = lookup_option(heap, interner, &name) {
        return Ok(value);
    }
    if let Some(&default_expr) = raw.get(1) {
        let default_is_missing = default_expr == ValueId::MISSING
            || match heap.object(default_expr) {
                Some(RObject::Symbol { name, .. }) => {
                    let sym = *name;
                    interner.symbol_name(sym).is_empty()
                        || r_core::env::lookup_in_frame(heap, caller_env, sym)
                            .is_some_and(|b| b.omitted || b.value == ValueId::MISSING)
                }
                _ => false,
            };
        if default_is_missing {
            return Ok(ValueId::NIL);
        }
        let default_val = eval(heap, interner, default_expr, caller_env)?;
        return force_if_promise(heap, interner, default_val);
    }
    Ok(ValueId::NIL)
}
