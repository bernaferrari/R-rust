use super::super::subset::language_from_subset_list;
use super::super::*;
use super::helpers::{
    grow_replacement, incompatible_assignment, promoted_container,
    single_bracket_replacement_element,
};

/// GNU coercion discipline: target and replacement normalize to their
/// common numeric rank before replacement — logical < integer < real.
/// The vector widens when the replacement ranks higher; the replacement
/// coerces when the target ranks higher. Strings are outside the slice.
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

fn coerce_to_rank(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    to: u32,
) -> ValueId {
    let na_int = r_core::object::NA_INTEGER;
    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
    match (heap.object(value), to) {
        (Some(RObject::Logical(v)), 1) => {
            let out: Vec<i32> = v.clone();
            heap.alloc(RObject::Integer(out))
        }
        (Some(RObject::Logical(v)), 2) => {
            let out: Vec<f64> = v
                .iter()
                .map(|x| if *x == na_int { na_real } else { *x as f64 })
                .collect();
            heap.alloc(RObject::Real(out))
        }
        (Some(RObject::Integer(v)), 2) => {
            let out: Vec<f64> = v
                .iter()
                .map(|x| if *x == na_int { na_real } else { *x as f64 })
                .collect();
            heap.alloc(RObject::Real(out))
        }
        (Some(RObject::Logical(v)), 3) | (Some(RObject::Integer(v)), 3) => {
            let out: Vec<r_core::object::RComplex> = v
                .iter()
                .map(|x| {
                    if *x == na_int {
                        r_core::object::RComplex {
                            r: na_real,
                            i: na_real,
                        }
                    } else {
                        r_core::object::RComplex {
                            r: *x as f64,
                            i: 0.0,
                        }
                    }
                })
                .collect();
            heap.alloc(RObject::Complex(out))
        }
        (Some(RObject::Real(v)), 3) => {
            let out: Vec<r_core::object::RComplex> = v
                .iter()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::RComplex {
                            r: na_real,
                            i: na_real,
                        }
                    } else {
                        r_core::object::RComplex { r: *x, i: 0.0 }
                    }
                })
                .collect();
            heap.alloc(RObject::Complex(out))
        }
        // Character widening exactly as GNU: logicals use their
        // TRUE/FALSE spellings rather than the integer codes, while NA
        // of either input type reads the NA string sentinel.
        (Some(RObject::Logical(v)), 4) => {
            let out: Vec<r_core::intern::InternedStr> = v
                .iter()
                .map(|x| {
                    if *x == na_int {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(if *x != 0 { "TRUE" } else { "FALSE" })
                    }
                })
                .collect();
            heap.alloc(RObject::String(out))
        }
        (Some(RObject::Integer(v)), 4) => {
            let out: Vec<r_core::intern::InternedStr> = v
                .iter()
                .map(|x| {
                    if *x == na_int {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(&x.to_string())
                    }
                })
                .collect();
            heap.alloc(RObject::String(out))
        }
        (Some(RObject::Real(v)), 4) => {
            let out: Vec<r_core::intern::InternedStr> = v
                .iter()
                .map(|x| {
                    if x.is_nan() {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(&r_core::print::format_real(*x))
                    }
                })
                .collect();
            heap.alloc(RObject::String(out))
        }
        (Some(RObject::Complex(v)), 4) => {
            let out: Vec<r_core::intern::InternedStr> = v
                .iter()
                .map(|x| {
                    if x.r.is_nan() {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(&format!(
                            "{}{}{}i",
                            r_core::print::format_real(x.r),
                            if x.i >= 0.0 { "+" } else { "" },
                            r_core::print::format_real(x.i)
                        ))
                    }
                })
                .collect();
            heap.alloc(RObject::String(out))
        }
        _ => value,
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
    // before the type lattice. This is observable for S4 objects with an
    // as.vector.<class> method: the method's data vector supplies the
    // replacement cells rather than the opaque object host. The primitive
    // lattice is entered with a pre-forced promise exactly as as.vector's
    // internal generic expects; method lookup starts at the global frame
    // for the user-visible implicit-method arrangement.
    let mut value = value;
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
    let (object, value) = if target_rank > 0 || replacement_rank > 0 {
        let common = target_rank.max(replacement_rank);
        (
            coerce_to_rank(heap, interner, object, common),
            coerce_to_rank(heap, interner, value, common),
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
        signal_warning(
            heap,
            interner,
            "number of items to replace is not a multiple of replacement length",
            caller_env,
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

    // GNU's attribute fidelity exactly: replacement preserves the
    // object's names through the reconstruction the typed path performs.
    let source_name_entries: Option<Vec<r_core::intern::InternedStr>> =
        match get_attrib(heap, interner, object, "names") {
            Some(id) => match heap.object(id) {
                Some(RObject::String(entries)) => Some(entries.clone()),
                _ => None,
            },
            None => None,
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
                    if replacements.is_empty() {
                        if positions.is_empty() {
                            return Ok(object);
                        }
                        return Err(EvalError::TypeError("replacement has length zero").into());
                    }
                    let mut out = target.clone();
                    let replacements = replacements.clone();
                    let required = positions
                        .iter()
                        .max()
                        .map(|m| m + 1)
                        .unwrap_or(0)
                        .max(minimum_length);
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
    // String replacement: the NA sentinel interned per position exactly
    // as the object model represents NA_character_.
    if let (Some(RObject::String(target)), Some(RObject::String(replacements))) =
        (heap.object(object), heap.object(value))
    {
        if replacements.is_empty() {
            if positions.is_empty() {
                return Ok(object);
            }
            return Err(EvalError::TypeError("replacement has length zero").into());
        }
        let mut out = target.clone();
        let replacements = replacements.clone();
        let required = positions
            .iter()
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
            .max(minimum_length);
        grow_replacement(
            heap,
            &mut out,
            required,
            interner.intern_string("\0NA"),
            name_bytes,
        )?;
        for (n, pos) in positions.iter().enumerate() {
            out[*pos] = replacements[n % replacements.len()];
        }
        let result = heap.alloc(RObject::String(out));
        if let Some(entries) = &source_name_entries {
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
    // Expression replacement mirrors generic-vector positional semantics
    // while preserving EXPRSXP type. An expression replacement distributes
    // its elements; a language object is itself one expression element.
    if let Some(RObject::Expression(target)) = heap.object(object).cloned() {
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::Expression(items)) => items.clone(),
            Some(RObject::List(items)) => items.clone(),
            Some(RObject::Language { .. }) => vec![value],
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
            if positions.is_empty() {
                return Ok(object);
            }
            return Err(EvalError::TypeError("replacement has length zero").into());
        }
        let mut out = target.clone();
        let required = positions
            .iter()
            .max()
            .map(|m| m + 1)
            .unwrap_or(0)
            .max(minimum_length);
        grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
        for (n, pos) in positions.iter().enumerate() {
            out[*pos] = elements[n % elements.len()];
        }
        let result = heap.alloc(RObject::Expression(out));
        if let Some(entries) = &source_name_entries {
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
    // Language replacement exactly as GNU's pairlist writing arranges —
    // the object decomposes, the replacement flows through the list
    // machinery, and the result rebuilds into the call shape.
    if matches!(heap.object(object), Some(RObject::Language { .. })) {
        let elements = language_elements(heap, object);
        let list_form = heap.alloc(RObject::List(elements.clone()));
        // Calls carry argument names as pairlist tags rather than a names
        // attribute. Expose those tags to the list replacement machinery so
        // character indexing both finds existing entries and records newly
        // appended argument names; then translate the resulting names back
        // into LANGSXP node tags exactly as GNU's call lattice arranges.
        let mut tag_texts: Vec<String> = Vec::with_capacity(elements.len());
        if let Some(RObject::Language { cdr, tag, .. }) = heap.object(object).cloned() {
            tag_texts.push(match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            let mut cursor = cdr;
            let mut seen = std::collections::HashSet::new();
            while cursor != ValueId::NIL && seen.insert(cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                        tag_texts.push(match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_string()
                            }
                            _ => String::new(),
                        });
                        cursor = *next;
                    }
                    _ => break,
                }
            }
        }
        if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            let named = copy_with_attrib(heap, interner, list_form, "names", names_obj)?;
            let integer_positions: Vec<i32> = positions.iter().map(|p| *p as i32 + 1).collect();
            let rewritten = heap.alloc(RObject::Integer(integer_positions));
            let replaced = subset_replace(heap, interner, named, rewritten, value, caller_env)?;
            return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
        }
        let integer_positions: Vec<i32> = positions.iter().map(|p| *p as i32 + 1).collect();
        let rewritten = heap.alloc(RObject::Integer(integer_positions));
        let replaced = subset_replace(heap, interner, list_form, rewritten, value, caller_env)?;
        return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
    }
    // List replacement exactly as GNU: positions replace or extend
    // elements, NULL padding the gaps, the value coercing through
    // as.list semantics — atomic vectors distributing their elements,
    // length-one values recycling across the positions.
    if let Some(RObject::List(target)) = heap.object(object).cloned() {
        // GNU's deletion lattice exactly — a NULL replacement removes the
        // positions outright, the names vector shrinking alongside.
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::List(items) | RObject::Expression(items)) => items.clone(),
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
        if !elements.is_empty() {
            let mut out = target.clone();
            let required = positions
                .iter()
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
                .max(minimum_length);
            grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
            let result = heap.alloc(RObject::List(out));
            if let Some(entries) = &source_name_entries {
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
    }
    // Expression replacement: mirrors list replacement while preserving
    // Expression storage (e.g. `e[2] <- expression(e)`).
    if let Some(RObject::Expression(target)) = heap.object(object).cloned() {
        if value == ValueId::NIL {
            let mut out: Vec<ValueId> = Vec::new();
            for (i, item) in target.iter().enumerate() {
                if !positions.contains(&i) {
                    out.push(*item);
                }
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
                let kept: Vec<r_core::intern::InternedStr> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !positions.contains(i))
                    .map(|(_, e)| *e)
                    .collect();
                let names_vec = heap.alloc(RObject::String(kept));
                return copy_with_attrib(heap, interner, result, "names", names_vec)
                    .map_err(RSignal::from);
            }
            return Ok(result);
        }
        let elements: Vec<ValueId> = match heap.object(value) {
            Some(RObject::Expression(items)) | Some(RObject::List(items)) => items.clone(),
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
        if !elements.is_empty() {
            let mut out = target.clone();
            let required = positions
                .iter()
                .max()
                .map(|m| m + 1)
                .unwrap_or(0)
                .max(minimum_length);
            grow_replacement(heap, &mut out, required, ValueId::NIL, name_bytes)?;
            for (n, pos) in positions.iter().enumerate() {
                out[*pos] = elements[n % elements.len()];
            }
            let result = heap.alloc(RObject::Expression(out));
            if let Some(entries) = &source_name_entries {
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
    }
    // Atomic vectors cannot store a NULL element. Once a genuine position
    // was selected, GNU reports the zero-length replacement rather than
    // the type-promotion fallback.
    if value == ValueId::NIL && !positions.is_empty() {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    incompatible_assignment(heap, object, value)
}
