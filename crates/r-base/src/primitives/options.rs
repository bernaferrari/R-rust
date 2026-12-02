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
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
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
    let mut previous: Vec<(String, ValueId)> = Vec::new();
    let mut queried: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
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
        match tag_name {
            Some(name) if !name.is_empty() => {
                let value = eval(heap, interner, car, caller_env)?;
                let value = if name == "digits" {
                    let digits = coercion::first_as_integer(heap, value);
                    if !(1..=22).contains(&digits) {
                        return Err(EvalError::TypeError(
                            "invalid 'digits' parameter, allowed 1...22",
                        )
                        .into());
                    }
                    heap.alloc(RObject::Integer(vec![digits]))
                } else if matches!(name.as_str(), "max.print" | "width") {
                    let maximum = coercion::first_as_integer(heap, value);
                    if name == "width" && !(10..=10000).contains(&maximum) {
                        return Err(EvalError::TypeError(
                            "invalid 'width' parameter, allowed 10...10000",
                        )
                        .into());
                    }
                    if maximum < 1 {
                        return Err(
                            EvalError::TypeError("invalid 'max.print' specification").into()
                        );
                    }
                    heap.alloc(RObject::Integer(vec![maximum]))
                } else {
                    value
                };
                let old = lookup_option(heap, interner, &name).unwrap_or(ValueId::NIL);
                previous.push((name.clone(), old));
                if let Some(slot) = heap.eval.options.iter_mut().find(|(key, _)| *key == name) {
                    slot.1 = value;
                } else {
                    heap.eval.options.push((name, value));
                }
            }
            _ => {
                // Query form: bare character arguments name options to read.
                let value = eval(heap, interner, car, caller_env)?;
                if let Some(RObject::String(vals)) = heap.object(value) {
                    for v in vals.clone() {
                        let name = interner.string_text(v).to_string();
                        let current = lookup_option(heap, interner, &name).unwrap_or(ValueId::NIL);
                        queried.push((name, current));
                    }
                }
            }
        }
        cursor = next;
    }
    // GNU's object form: .Options rebinds in baseenv after any mutation
    // exactly as do_options arranges — the store and its object never
    // diverge.
    if !previous.is_empty() {
        crate::session::sync_dot_options(heap, interner);
    }
    // GNU's visibility discipline: setting options returns invisibly; the
    // pure query form returns visibly.
    heap.eval.visible = !(queried.is_empty() && !previous.is_empty());
    let result_set = if !queried.is_empty() {
        queried
    } else {
        previous
    };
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
        "real",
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
    let result = heap.alloc(RObject::Integer(vec![0; 24]));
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
) -> EvalResult {
    // Missing argument defaults TRUE exactly as GNU's formals;
    // the return is always the prior state.
    let raw = raw_args(heap, args);
    let prior = heap.arena.gctorture_state;
    let setting = if raw.is_empty() {
        Some(true)
    } else {
        let v = eval(heap, interner, raw[0], caller_env)?;
        match heap.object(v) {
            Some(RObject::Logical(vals)) => {
                match vals.first().copied().unwrap_or(r_core::object::NA_INTEGER) {
                    r_core::object::NA_INTEGER => None,
                    x => Some(x != 0),
                }
            }
            _ => None,
        }
    };
    if let Some(s) = setting {
        heap.arena.gctorture_state = s;
    }
    Ok(heap.alloc(RObject::Logical(vec![prior as i32])))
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
    // default for absent options. The optional operand walks the
    // raw pairlist since eval_args enforces exact arity.
    let mut operand_count = 0usize;
    {
        let mut cursor = args;
        for _ in 0..16 {
            match heap.object(cursor) {
                Some(RObject::Pairlist { cdr, .. }) => {
                    operand_count += 1;
                    if *cdr == ValueId::NIL {
                        break;
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
    }
    let operands = eval_args(heap, interner, args, caller_env, operand_count)?;
    let name = match heap.object(operands[0]) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            interner.string_text(vals[0]).to_string()
        }
        _ => String::new(),
    };
    match lookup_option(heap, interner, &name) {
        Some(value) => Ok(value),
        None => Ok(if operands.len() > 1 {
            operands[1]
        } else {
            ValueId::NIL
        }),
    }
}
