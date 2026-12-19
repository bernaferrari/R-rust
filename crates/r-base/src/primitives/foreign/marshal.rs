use super::*;

pub(super) fn value_pairlist(heap: &mut Heap, values: &[ValueId]) -> ValueId {
    let mut out = ValueId::NIL;
    for value in values.iter().rev() {
        out = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: out,
            tag: ValueId::NIL,
        });
    }
    out
}

pub(in crate::primitives) fn raw_args_tagged(
    heap: &Heap,
    mut args: ValueId,
) -> Vec<(ValueId, ValueId)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(args) {
        if !seen.insert(args) {
            break;
        }
        out.push((*car, *tag));
        if *cdr == ValueId::NIL {
            break;
        }
        args = *cdr;
    }
    out
}

pub(in crate::primitives) fn pairlist_tag_text(
    heap: &Heap,
    interner: &SymbolInterner,
    tag: ValueId,
) -> String {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(values)) => values
            .first()
            .map(|v| interner.string_text(*v).to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

pub(super) fn foreign_copyback_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    updates: &[(usize, ValueId)],
) -> EvalResult {
    let mut result: Vec<ValueId> = values.to_vec();
    for (index, value) in updates {
        if *index < result.len() {
            result[*index] = *value;
        }
    }
    if tagged.iter().all(|(_, tag)| *tag == ValueId::NIL) {
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::List(result)));
    }
    let names: Vec<_> = tagged
        .iter()
        .map(|(_, tag)| interner.intern_string(&pairlist_tag_text(heap, interner, *tag)))
        .collect();
    let list = heap.alloc(RObject::List(result));
    let names_id = heap.alloc(RObject::String(names));
    let list = copy_with_attrib(heap, interner, list, "names", names_id).map_err(RSignal::from)?;
    heap.eval.visible = false;
    Ok(list)
}

pub(super) fn replace_real_prefix(heap: &mut Heap, input: ValueId, prefix: &[f64]) -> ValueId {
    let mut values = strict_real_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Real(values))
}

pub(super) fn replace_integer_prefix(heap: &mut Heap, input: ValueId, prefix: &[i32]) -> ValueId {
    let mut values = strict_integer_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Integer(values))
}

pub(super) fn real_arg(heap: &Heap, values: &[ValueId], index: usize) -> Vec<f64> {
    values
        .get(index)
        .and_then(|v| strict_real_vector(heap, *v))
        .unwrap_or_default()
}

pub(super) fn int_arg(heap: &Heap, values: &[ValueId], index: usize) -> i32 {
    values
        .get(index)
        .map(|v| first_as_integer(heap, *v))
        .unwrap_or(0)
}

pub(super) fn scalar_real_arg(heap: &Heap, values: &[ValueId], index: usize) -> f64 {
    values
        .get(index)
        .map(|v| scalar_numeric_value(heap, *v))
        .unwrap_or(f64::NAN)
}

pub(super) fn string_arg(
    heap: &Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
    index: usize,
) -> String {
    values
        .get(index)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::String(items)) if !items.is_empty() => {
                Some(interner.string_text(items[0]).to_string())
            }
            _ => None,
        })
        .unwrap_or_default()
}

pub(super) fn dotcode_naok_value(heap: &Heap, value: ValueId) -> Result<bool, RSignal> {
    let invalid = || -> RSignal { EvalError::Condition("invalid 'naok' value".to_string()).into() };
    match heap.object(value) {
        Some(RObject::Logical(values)) => match values.first().copied() {
            Some(x) if x != r_core::object::NA_INTEGER => Ok(x != 0),
            _ => Err(invalid()),
        },
        Some(RObject::Integer(values)) => match values.first().copied() {
            Some(x) if x != r_core::object::NA_INTEGER => Ok(x != 0),
            _ => Err(invalid()),
        },
        Some(RObject::Real(values)) => match values.first().copied() {
            Some(x) if !x.is_nan() => Ok(x != 0.0),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

/// Remove GNU's `.C`/`.Fortran` control arguments after evaluating them for
/// side effects. `NAOK` governs the atomic missing/non-finite admission scan;
/// `DUP` and `PACKAGE` are control-only and never reach the registration's
/// argument count or copy-back result.
pub(super) fn strip_dotcode_controls(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> Result<(Vec<(ValueId, ValueId)>, bool), RSignal> {
    let mut native = Vec::with_capacity(tagged.len());
    let mut naok = false;
    for &(expr, tag) in tagged {
        let name = pairlist_tag_text(heap, interner, tag);
        if matches!(name.as_str(), "NAOK" | "DUP" | "PACKAGE" | "ENCODING") {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = force_if_promise(heap, interner, value)?;
            if name == "NAOK" {
                naok = dotcode_naok_value(heap, value)?;
            } else if name == "ENCODING" {
                conditions::signal_warning(
                    heap,
                    interner,
                    "ENCODING is defunct and will be ignored",
                    caller_env,
                )?;
            }
        } else {
            native.push((expr, tag));
        }
    }
    Ok((native, naok))
}

pub(super) fn check_dotcode_buffers(
    heap: &Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
    naok: bool,
) -> Result<(), RSignal> {
    for (index, &value) in values.iter().enumerate() {
        match heap.object(value) {
            Some(RObject::Logical(items)) | Some(RObject::Integer(items))
                if !naok && items.contains(&r_core::object::NA_INTEGER) =>
            {
                return Err(EvalError::Condition(format!(
                    "NAs in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            Some(RObject::Real(items)) if !naok && items.iter().any(|x| !x.is_finite()) => {
                return Err(EvalError::Condition(format!(
                    "NA/NaN/Inf in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            // GNU dotcode.c selects float* for a marked REALSXP. No
            // bundled adapter declares an f32 buffer. NAOK can waive
            // only the finite-value check, never this representation.
            Some(RObject::Real(_))
                if r_core::attrib::get_attrib(heap, interner, value, "Csingle").is_some_and(
                    |marker| {
                        !matches!(
                            r_core::prim::scalar_as_logical(heap, interner, marker),
                            0 | r_core::object::NA_INTEGER
                        )
                    },
                ) =>
            {
                return Err(EvalError::Condition(format!(
                    "unsupported single-precision buffer in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            Some(RObject::Complex(items))
                if !naok && items.iter().any(|z| !z.r.is_finite() || !z.i.is_finite()) =>
            {
                return Err(EvalError::Condition(format!(
                    "complex NA/NaN/Inf in foreign function call (arg {})",
                    index + 1
                ))
                .into());
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn incorrect_foreign_count(symbol: &str, actual: usize, expected: usize) -> RSignal {
    EvalError::Condition(format!(
        "Incorrect number of arguments ({actual}), expecting {expected} for '{symbol}'"
    ))
    .into()
}

pub(super) fn foreign_type_error(symbol: &str, index: usize, expected: &str) -> RSignal {
    EvalError::Condition(format!(
        "{symbol} argument {} must be {expected}",
        index + 1
    ))
    .into()
}

pub(super) fn foreign_real_arg(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<Vec<f64>, RSignal> {
    strict_real_vector(heap, values[index])
        .ok_or_else(|| foreign_type_error(symbol, index, "a double vector"))
}

pub(super) fn foreign_integer_arg(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<Vec<i32>, RSignal> {
    strict_integer_vector(heap, values[index])
        .ok_or_else(|| foreign_type_error(symbol, index, "an integer vector"))
}

pub(super) fn require_foreign_length(
    symbol: &str,
    index: usize,
    actual: usize,
    needed: usize,
) -> Result<(), RSignal> {
    if actual < needed {
        return Err(EvalError::Condition(format!(
            "{symbol} argument {} needs at least {needed} elements, received {actual}",
            index + 1
        ))
        .into());
    }
    Ok(())
}

pub(super) fn foreign_scalar_integer(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<i32, RSignal> {
    let data = foreign_integer_arg(heap, values, index, symbol)?;
    require_foreign_length(symbol, index, data.len(), 1)?;
    Ok(data[0])
}

pub(super) fn foreign_scalar_real(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
) -> Result<f64, RSignal> {
    let data = foreign_real_arg(heap, values, index, symbol)?;
    require_foreign_length(symbol, index, data.len(), 1)?;
    Ok(data[0])
}

pub(super) fn foreign_dimension(
    heap: &Heap,
    values: &[ValueId],
    index: usize,
    symbol: &str,
    lower: i32,
) -> Result<usize, RSignal> {
    let value = foreign_scalar_integer(heap, values, index, symbol)?;
    if value < lower {
        return Err(EvalError::Condition(format!(
            "{symbol} argument {} dimension must be at least {lower}",
            index + 1
        ))
        .into());
    }
    Ok(value as usize)
}

pub(super) fn real_copyback(heap: &mut Heap, source: ValueId, data: Vec<f64>) -> ValueId {
    let out = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, source, out);
    out
}

pub(super) fn integer_copyback(heap: &mut Heap, source: ValueId, data: Vec<i32>) -> ValueId {
    let out = heap.alloc(RObject::Integer(data));
    copy_shallow_attributes(heap, source, out);
    out
}

pub(super) fn coerce_to_real_vec(heap: &Heap, interner: &SymbolInterner, id: ValueId) -> Vec<f64> {
    match heap.object(id) {
        Some(RObject::Real(v)) => v.clone(),
        Some(RObject::Integer(v)) => v
            .iter()
            .map(|&x| if x == i32::MIN { f64::NAN } else { x as f64 })
            .collect(),
        Some(RObject::Logical(v)) => v
            .iter()
            .map(|&x| if x == i32::MIN { f64::NAN } else { x as f64 })
            .collect(),
        Some(RObject::String(v)) => v
            .iter()
            .map(|&s| {
                interner
                    .string_text(s)
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(f64::NAN)
            })
            .collect(),
        _ => Vec::new(),
    }
}
