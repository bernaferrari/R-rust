//! Character and scalar boolean coercion helpers shared across string primitives.

use super::super::*;

/// Coerce a value to its character representation with GNU formatting for
/// the atomic types in the migration slice.
pub fn strings_of_value(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::intern::InternedStr>, EvalError> {
    // Factor-classed input coerces through level labels exactly as GNU's
    // character coercion — the codes index the levels attribute.
    if is_factor(heap, interner, value)
        && let Some(levels_id) = get_attrib(heap, interner, value, "levels")
    {
        if let (Some(RObject::Integer(codes)), Some(RObject::String(levels))) =
            (heap.object(value), heap.object(levels_id))
            && levels
                .iter()
                .all(|&level| interner.string_bytes(level).is_ascii())
        {
            let missing = interner.intern_string("NA");
            return Ok(codes
                .iter()
                .map(|&code| {
                    usize::try_from(code)
                        .ok()
                        .and_then(|code| code.checked_sub(1))
                        .and_then(|index| levels.get(index))
                        .copied()
                        .unwrap_or(missing)
                })
                .collect());
        }
        let levels = string_vec(heap, interner, levels_id);
        if let Some(RObject::Integer(codes)) = heap.object(value) {
            return Ok(codes
                .iter()
                .map(|&code| {
                    if code == r_core::object::NA_INTEGER
                        || code < 1
                        || code as usize > levels.len()
                    {
                        interner.intern_string("NA")
                    } else {
                        interner.intern_string(&levels[(code - 1) as usize])
                    }
                })
                .collect());
        }
    }
    let operand = read_operand(heap, value)?;
    match operand.as_deref() {
        Some(RObject::String(values)) => Ok(values.clone()),
        Some(RObject::Nil) | None => Ok(Vec::new()),
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let logical = matches!(operand.as_deref(), Some(RObject::Logical(_)));
            Ok(values
                .iter()
                .map(|v| {
                    let text = if *v == r_core::object::NA_INTEGER {
                        "NA".to_string()
                    } else if logical {
                        if *v != 0 {
                            "TRUE".to_string()
                        } else {
                            "FALSE".to_string()
                        }
                        .to_string()
                    } else {
                        v.to_string()
                    };
                    interner.intern_string(&text)
                })
                .collect())
        }
        Some(RObject::Real(values)) => Ok(values
            .iter()
            .map(|v| interner.intern_string(&r_core::print::format_real_scalar_d(*v, 15)))
            .collect()),
        Some(RObject::Complex(values)) => Ok(values
            .iter()
            .map(|&z| interner.intern_string(&r_core::print::format_complex_scalar_d(z, 15)))
            .collect()),
        Some(RObject::Raw(values)) => Ok(values
            .iter()
            .map(|v| interner.intern_string(&format!("{v:02x}")))
            .collect()),
        // Recursively coerce list elements to character vectors, matching
        // GNU R's as.character/paste coercion.
        Some(RObject::List(items)) => {
            let mut gathered = Vec::new();
            for item in items.clone() {
                let entries = strings_of_value(heap, interner, item)?;
                gathered.extend(entries.iter());
            }
            Ok(gathered)
        }
        _ => Err(EvalError::TypeError("cannot coerce to character")),
    }
}

/// GNU's asBool2 scalar coercion exactly as the internal arguments use it:
/// logical, integer, real, complex, raw, and GNU's spelled logical strings
/// answer their truth value; every missing, NA, NaN, zero-length, or
/// otherwise invalid input is the boolean-coercion error, while length
/// greater than one carries the coercion-to-scalar error verbatim.
pub(in crate::primitives) fn gnu_boolean_scalar(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<bool, EvalError> {
    let len = vector_length(heap, value).unwrap_or(0);
    if len > 1 {
        return Err(EvalError::Condition(format!(
            "'length = {len}' in coercion to 'logical(1)'"
        )));
    }
    let invalid = || EvalError::Condition("NA in coercion to boolean".to_string());
    if len != 1 {
        return Err(invalid());
    }
    match heap.object(value) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            let v = vals[0];
            if v == r_core::object::NA_INTEGER {
                Err(invalid())
            } else {
                Ok(v != 0)
            }
        }
        Some(RObject::Real(vals)) => {
            let v = vals[0];
            if v.is_nan() {
                Err(invalid())
            } else {
                Ok(v != 0.0)
            }
        }
        Some(RObject::Complex(vals)) => {
            let z = vals[0];
            if z.r.is_nan() || z.i.is_nan() {
                Err(invalid())
            } else {
                Ok(z.r != 0.0 || z.i != 0.0)
            }
        }
        Some(RObject::Raw(vals)) => Ok(vals[0] != 0),
        Some(RObject::String(vals)) => {
            let text = interner.string_text(vals[0]);
            if text == "\0NA" {
                return Err(invalid());
            }
            match text.to_ascii_lowercase().as_str() {
                "true" | "t" => Ok(true),
                "false" | "f" => Ok(false),
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}

/// NA-aware string coercion for the transform family: logical and integer
/// NA positions coerce to the missing sentinel exactly as GNU's character
/// coercion — not the two-letter text — while genuine strings pass through.
pub fn transform_strings(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::intern::InternedStr>, EvalError> {
    match heap.object(value) {
        Some(RObject::Logical(vals)) => Ok(vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else if *v != 0 {
                    interner.intern_string("TRUE")
                } else {
                    interner.intern_string("FALSE")
                }
            })
            .collect()),
        Some(RObject::Integer(vals)) => Ok(vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&v.to_string())
                }
            })
            .collect()),
        Some(RObject::Nil) | None => Ok(Vec::new()),
        _ => strings_of_value(heap, interner, value),
    }
}
