use super::super::*;
use super::helpers::{
    grow_replacement, incompatible_assignment, promoted_container,
    single_bracket_replacement_element,
};

/// Atomic assignment widens both operands to the higher storage rank.
pub(super) fn value_rank(heap: &Heap, value: ValueId) -> Option<u32> {
    match heap.object(value) {
        Some(RObject::Logical(_)) => Some(0),
        Some(RObject::Integer(_)) => Some(1),
        Some(RObject::Real(_)) => Some(2),
        Some(RObject::Complex(_)) => Some(3),
        Some(RObject::String(_)) => Some(4),
        _ => None,
    }
}

pub(super) fn coerce_to_rank(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    to: u32,
    caller_env: ValueId,
) -> EvalResult {
    if value_rank(heap, value) == Some(to) {
        return Ok(value);
    }
    match to {
        1 => coerce_integer(heap, interner, value, caller_env),
        2 => coerce_real(heap, interner, value),
        3 => coercion::coerce_complex(heap, interner, value, caller_env),
        4 => coercion::coerce_character_storage(heap, interner, value),
        _ => Ok(value),
    }
}

pub(super) struct ReplaceTarget {
    pub(super) object: ValueId,
    pub(super) positions: Vec<usize>,
    pub(super) minimum_length: usize,
}

pub(super) fn apply_replacement(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ReplaceTarget,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ReplaceTarget {
        object,
        positions,
        minimum_length,
    } = target;
    // VectorAssign coerces a non-vector replacement through as.vector()
    // before the type rules. This is observable for S4 objects with an
    // as.vector.<class> method: the method's data vector supplies the
    // replacement cells rather than the opaque object host. The primitive
    // path is entered with a pre-forced promise exactly as as.vector's
    // internal generic expects; method lookup starts at the global frame
    // for the user-visible implicit-method arrangement.
    let mut value = if positions.is_empty() && value == ValueId::NIL {
        // An all-FALSE logical extension needs only the target's fill type.
        object
    } else {
        value
    };
    if value_rank(heap, object).is_some()
        && value_rank(heap, value).is_none()
        && get_attrib(heap, interner, value, "class").is_some()
    {
        let method_env = caller_env;
        let cell = heap.alloc(RObject::Promise {
            expr: value,
            env: method_env,
            value,
        });
        let node = heap.alloc(RObject::Pairlist {
            car: cell,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if let Ok(coerced) =
            crate::primitives::coercion::as_vector_builtin(heap, interner, node, method_env)
        {
            value = coerced;
        }
    }
    let (target_rank, replacement_rank) = match (value_rank(heap, object), value_rank(heap, value))
    {
        (Some(a), Some(b)) => (a, b),
        _ => (0, 0),
    };
    let source = object;
    let (object, value) = if target_rank > 0 || replacement_rank > 0 {
        let common = target_rank.max(replacement_rank);
        (
            coerce_to_rank(heap, interner, object, common, caller_env)?,
            coerce_to_rank(heap, interner, value, common, caller_env)?,
        )
    } else {
        (object, value)
    };

    // VectorAssign warns and recycles. Array margins reject a
    // mismatch before reaching this shared linear replacement path.
    if let Some(n) = vector_length(heap, value)
        && n > 0
        && !positions.len().is_multiple_of(n)
    {
        let roots = heap.eval.eval_roots.frame();
        roots.protect(object);
        roots.protect(value);
        let call = super::assignment_call(heap, interner).unwrap_or(ValueId::NIL);
        signal_warning_with_call(
            heap,
            interner,
            "number of items to replace is not a multiple of replacement length",
            caller_env,
            call,
        )?;
    }

    if promoted_container(heap, object, value) {
        let expression = matches!(heap.object(value), Some(RObject::Expression(_)));
        let names = if expression {
            None
        } else {
            get_attrib(heap, interner, object, "names")
        };
        let mut out = coercion::scalar_items(heap, object, names.is_some())?;
        let required = positions
            .iter()
            .max()
            .map_or(0, |m| m + 1)
            .max(minimum_length);
        let name_bytes = if names.is_some() {
            size_of::<r_core::intern::InternedStr>()
        } else {
            0
        };
        grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
        if let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(value) {
            for (pos, item) in positions.iter().zip(items.iter().cycle()) {
                out[*pos] = *item;
            }
        }
        if expression {
            return Ok(heap.alloc(RObject::Expression(out)));
        }
        let result = heap.alloc(RObject::List(out));
        if let Some(mut names) = names {
            if let Some(RObject::String(entries)) = heap.object(names)
                && entries.len() < required
            {
                let mut entries = entries.clone();
                grow_replacement(heap, &mut entries, required, interner.intern_string(""), 0)?;
                names = heap.alloc(RObject::String(entries));
            }
            return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
        }
        return Ok(result);
    }

    // Numeric promotion creates a fresh vector without attributes. Read
    // labels from the source, using 1D dimnames only when the shape changes.
    let length = vector_length(heap, source).unwrap_or(0);
    let required = positions
        .iter()
        .max()
        .map_or(0, |m| m + 1)
        .max(minimum_length);
    let resize = required > length || value == ValueId::NIL;
    let labels = if resize {
        attributes::raw_names(heap, interner, source)?
    } else {
        get_attrib(heap, interner, source, "names").unwrap_or(ValueId::NIL)
    };
    let source_name_entries = match heap.object(labels) {
        Some(RObject::String(entries)) => Some(entries.clone()),
        _ => None,
    };
    let name_bytes = if source_name_entries.is_some() {
        size_of::<r_core::intern::InternedStr>()
    } else {
        0
    };
    macro_rules! replace_typed {
        ($variant:ident, $na:expr) => {
            match (heap.object(object), heap.object(value)) {
                (Some(RObject::$variant(target)), Some(RObject::$variant(replacements))) => {
                    if replacements.is_empty() && !positions.is_empty() {
                        return Err(EvalError::TypeError("replacement has length zero").into());
                    }
                    let mut out = target.clone();
                    let replacements = replacements.clone();
                    grow_replacement(heap, &mut out, required, $na, name_bytes)?;
                    for (n, pos) in positions.iter().enumerate() {
                        out[*pos] = replacements[n % replacements.len()];
                    }
                    let result = heap.alloc(RObject::$variant(out));
                    if let Some(entries) = &source_name_entries {
                        // The names extend alongside the vector exactly
                        // as GNU — growth padding empty entries.
                        let mut name_texts: Vec<r_core::intern::InternedStr> = entries.clone();
                        grow_replacement(
                            heap,
                            &mut name_texts,
                            required,
                            interner.intern_string(""),
                            0,
                        )?;
                        let names_vec = heap.alloc(RObject::String(name_texts));
                        return copy_with_attrib(heap, interner, result, "names", names_vec)
                            .map_err(RSignal::from);
                    }
                    return Ok(result);
                }
                _ => {}
            }
        };
    }
    replace_typed!(Logical, r_core::object::NA_INTEGER);
    replace_typed!(Integer, r_core::object::NA_INTEGER);
    replace_typed!(Real, f64::from_bits(r_core::object::NA_REAL_BITS));
    replace_typed!(Raw, 0u8);
    replace_typed!(
        Complex,
        r_core::object::RComplex {
            r: f64::from_bits(r_core::object::NA_REAL_BITS),
            i: f64::from_bits(r_core::object::NA_REAL_BITS)
        }
    );
    replace_typed!(String, interner.intern_string("\0NA"));

    // Both containers grow before deleting selected positions. Keep
    // names aligned with the retained elements, including any new gaps.
    if let Some(RObject::List(target) | RObject::Expression(target)) = heap.object(object) {
        let expression = matches!(heap.object(object), Some(RObject::Expression(_)));
        let mut out = target.clone();
        let mut names = source_name_entries;
        grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
        if let Some(names) = &mut names {
            grow_replacement(heap, names, out.len(), interner.intern_string(""), 0)?;
        }
        if value == ValueId::NIL {
            let mut deleted = positions;
            deleted.sort_unstable();
            deleted.dedup();
            let mut removed = 0;
            for i in 0..out.len() {
                if deleted.get(removed) == Some(&i) {
                    removed += 1;
                } else if removed > 0 {
                    out[i - removed] = out[i];
                    if let Some(names) = &mut names {
                        names[i - removed] = names[i];
                    }
                }
            }
            out.truncate(out.len() - removed);
            if let Some(names) = &mut names {
                names.truncate(out.len());
            }
        } else if !positions.is_empty() {
            let elements: Vec<ValueId> = match heap.object(value) {
                Some(RObject::Expression(items) | RObject::List(items)) => items.clone(),
                Some(RObject::Language { .. }) if expression => vec![value],
                _ => {
                    let vlen = vector_length(heap, value).unwrap_or(0);
                    if vlen == 0 {
                        Vec::new()
                    } else if vlen == 1 {
                        vec![single_bracket_replacement_element(heap, value)]
                    } else {
                        let mut parts = Vec::with_capacity(vlen);
                        for i in 0..vlen {
                            parts.push(
                                extract_elements(heap, interner, value, &[i])
                                    .map_err(|_e| EvalError::TypeError("element extract"))?,
                            );
                        }
                        parts
                    }
                }
            };
            if elements.is_empty() {
                if expression {
                    return Err(EvalError::TypeError("replacement has length zero").into());
                }
                return incompatible_assignment(heap, object, value);
            }
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
        }
        let result = heap.alloc(if expression {
            RObject::Expression(out)
        } else {
            RObject::List(out)
        });
        if let Some(names) = names {
            let labels = heap.alloc(RObject::String(names));
            return copy_with_attrib(heap, interner, result, "names", labels)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Atomic vectors cannot store a NULL element. Once a genuine position
    // was selected, GNU reports the zero-length replacement rather than
    // the type-promotion fallback.
    if value == ValueId::NIL && !positions.is_empty() {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    incompatible_assignment(heap, object, value)
}
