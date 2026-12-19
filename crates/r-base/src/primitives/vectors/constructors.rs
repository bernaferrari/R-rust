use super::*;

/// `numeric(n)`/`integer(n)`/`logical(n)` — zero/FALSE-filled vectors of
/// the requested length, GNU's constructor defaults exactly.
pub fn vector_constructor(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
    let length = match operands.first().and_then(|v| heap.object(*v)) {
        Some(RObject::Real(v)) if !v.is_empty() => v[0] as usize,
        Some(RObject::Integer(v)) if !v.is_empty() => v[0] as usize,
        _ => 0,
    };
    heap.check_allocation(
        length,
        match op {
            NUMERIC => 8,
            RAW_CTOR => 1,
            _ => 4,
        },
    )?;
    let body = match op {
        NUMERIC => RObject::Real(vec![0.0; length]),
        INTEGER_CTOR => RObject::Integer(vec![0; length]),
        RAW_CTOR => RObject::Raw(vec![0u8; length]),
        _ => RObject::Logical(vec![0; length]),
    };
    Ok(heap.alloc(body))
}

/// single — the numeric constructor carrying the Csingle attribute marker
/// exactly as GNU's single-precision placeholder type.
pub fn single_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["length"])?;
    let len = bound[0]
        .and_then(|v| first_real(heap, v).ok())
        .unwrap_or(0.0)
        .max(0.0) as usize;
    let obj = heap.alloc(RObject::Real(vec![0.0; len]));
    let marker = heap.alloc(RObject::Logical(vec![1]));
    copy_with_attrib(heap, interner, obj, "Csingle", marker).map_err(RSignal::from)
}

/// Variadic argument collection shared by range/pmin/pmax: every unlabeled
/// argument is an input, the tagged na.rm strips NA positions.
pub fn collect_variadic_inputs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(Vec<ValueId>, bool, Vec<ValueId>), RSignal> {
    let mut inputs: Vec<ValueId> = Vec::new();
    let mut evaluated_args: Vec<ValueId> = Vec::new();
    let mut na_rm = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        evaluated_args.push(value);
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("na.rm") {
            na_rm = matches!(
                heap.object(value),
                Some(RObject::Logical(v)) if !v.is_empty() && v[0] != 0 && v[0] != r_core::object::NA_INTEGER
            );
        } else {
            inputs.push(value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok((inputs, na_rm, evaluated_args))
}

/// Internal integer sequence kernel, following GNU R src/main/seq.c.
pub fn sequence_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, interner, args, caller_env, 4)?;
    let recycle = match first_as_logical(heap, values[3]) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(EvalError::TypeError("invalid 'recycle' argument").into()),
    };
    let len = |id| vector_length(heap, id).unwrap_or(0);
    let n = len(values[0]);
    let max_len = n.max(len(values[1])).max(len(values[2]));
    if !recycle
        && n > 0
        && n < max_len
        && matches!(heap.object(values[3]), Some(RObject::Integer(_)))
        && !heap.conditions.warned_sequence_recycle
    {
        heap.conditions.warned_sequence_recycle = true;
        signal_warning(
            heap,
            interner,
            &format!(
                "length(nvec) = {n} < {max_len} = max(length(from), length(by)) -- future R's default 'recycle = TRUE' will recycle 'nvec'"
            ),
            caller_env,
        )?;
    }
    let integer = |id, name| match heap.object(id) {
        Some(RObject::Integer(v)) => Ok(v.as_slice()),
        _ => Err(EvalError::Condition(format!(
            "'{name}' is not of mode integer"
        ))),
    };
    let lengths = integer(values[0], "nvec")?;
    let from = integer(values[1], "from")?;
    let by = integer(values[2], "by")?;
    if n == 0 || (recycle && (from.is_empty() || by.is_empty())) {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if from.is_empty() || by.is_empty() {
        let name = if from.is_empty() { "from" } else { "by" };
        return Err(EvalError::Condition(format!(
            "'{name}' has length 0, but not 'nvec'; 'recycle = TRUE' returns empty here"
        ))
        .into());
    }
    let groups = if recycle { max_len } else { n };
    let mut total = 0usize;
    for i in 0..groups {
        let count = usize::try_from(lengths[i % n]).map_err(|_| {
            EvalError::TypeError("'nvec' must be a vector of non-negative integers")
        })?;
        if count > 0 && from[i % from.len()] == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("'from' contains NAs").into());
        }
        if count > 1 && by[i % by.len()] == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("'by' contains NAs").into());
        }
        total = total
            .checked_add(count)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
    }
    heap.check_allocation(total, size_of::<i32>())?;
    let mut out = Vec::with_capacity(total);
    for i in 0..groups {
        let mut value = from[i % from.len()];
        let step = by[i % by.len()];
        for _ in 0..lengths[i % n] {
            out.push(value);
            value = value.wrapping_add(step);
        }
    }
    Ok(heap.alloc(RObject::Integer(out)))
}

fn checked_vector_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<usize, RSignal> {
    let invalid = || EvalError::Condition("invalid 'length' argument".to_string()).into();
    let val = match heap.object(value) {
        Some(RObject::Integer(v)) if v.len() == 1 => {
            if v[0] == r_core::object::NA_INTEGER || v[0] < 0 {
                return Err(invalid());
            }
            return Ok(v[0] as usize);
        }
        Some(RObject::Real(v)) if v.len() == 1 => v[0],
        Some(RObject::String(v)) if v.len() == 1 => {
            let coerced = coercion::coerce_double(heap, interner, value, Some(caller_env))?;
            match heap.object(coerced) {
                Some(RObject::Real(r)) if r.len() == 1 => r[0],
                _ => return Err(invalid()),
            }
        }
        _ => return Err(invalid()),
    };
    if !val.is_finite() || val < 0.0 || val > (1u64 << 52) as f64 {
        return Err(invalid());
    }
    Ok(val.trunc() as usize)
}

pub(in crate::primitives) fn vector_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // vector(mode, length) — the mode selects the zero-filled
    // atomic or list shape exactly as GNU.
    let mut mode = String::new();
    let mut length = 0usize;
    let mut positional = 0usize;
    let mut cursor = args;
    let mut visited = std::collections::HashSet::new();
    while cursor != ValueId::NIL {
        if !visited.insert(cursor) {
            return Err(EvalError::TypeError("cyclic argument list").into());
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value = eval(heap, interner, car, caller_env)?;
        let tag_name = if tag == ValueId::NIL {
            None
        } else {
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            }
        };
        match tag_name.as_deref() {
            Some("mode") => {
                if let Some(RObject::String(vals)) = heap.object(value)
                    && let Some(first) = vals.first()
                {
                    mode = interner.string_text(*first).to_string();
                }
            }
            Some("length") => {
                length = checked_vector_length(heap, interner, value, caller_env)?;
            }
            _ => {
                positional += 1;
                if positional == 1 {
                    if let Some(RObject::String(vals)) = heap.object(value)
                        && let Some(first) = vals.first()
                    {
                        mode = interner.string_text(*first).to_string();
                    }
                } else if positional == 2 {
                    length = checked_vector_length(heap, interner, value, caller_env)?;
                }
            }
        }
        cursor = next;
    }
    let element_bytes = match mode.as_str() {
        "complex" => 16,
        "double" | "numeric" | "character" | "list" => 8,
        "raw" => 1,
        _ => 4,
    };
    heap.check_allocation(length, element_bytes)?;
    let body = match mode.as_str() {
        "logical" => RObject::Logical(vec![0; length]),
        "integer" => RObject::Integer(vec![0; length]),
        "numeric" | "double" => RObject::Real(vec![0.0; length]),
        "complex" => RObject::Complex(vec![r_core::object::RComplex { r: 0.0, i: 0.0 }; length]),
        "character" => RObject::String(vec![interner.intern_string(""); length]),
        "raw" => RObject::Raw(vec![0u8; length]),
        "list" => RObject::List(vec![ValueId::NIL; length]),
        _ => RObject::Logical(vec![0; length]),
    };
    Ok(heap.alloc(body))
}

pub(in crate::primitives) fn gl_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Factor generator: n levels each repeated k times, cycling to
    // the requested length exactly as GNU's replicated grid.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    let mut visited = std::collections::HashSet::new();
    while cursor != ValueId::NIL {
        if !visited.insert(cursor) {
            return Err(EvalError::TypeError("cyclic argument list").into());
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), v))
            }
            _ => positional.push(v),
        }
        cursor = next;
    }
    // GNU's argument matching exactly as the closure rules arrange:
    // exact tags win first, then a tag that prefixes exactly one formal
    // matches partially — seq(-pi, pi, len = 8) reaches length.out
    // exactly as GNU — while ambiguous prefixes match nothing.
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(hit) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(hit);
        }
        let partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| name.starts_with(n.as_str()) && n.len() < name.len())
            .map(|(_, v)| *v)
            .collect();
        if partials.len() == 1 {
            return Some(partials[0]);
        }
        positional.get(position).copied()
    };
    // GNU's validation matrix exactly: negative or missing counts
    // error with the parameter-specific texts before construction.
    let n_raw = match lookup("n", 0) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => return Err(EvalError::TypeError("gl requires n").into()),
    };
    if n_raw.is_nan() || n_raw < 0.0 {
        return Err(EvalError::Condition(
            "argument must be coercible to non-negative integer".to_string(),
        )
        .into());
    }
    let n_levels = n_raw as usize;
    let k_raw = match lookup("k", 1) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => 1.0,
    };
    if k_raw.is_nan() || k_raw < 0.0 {
        return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
    }
    let k = k_raw as usize;
    let len_raw = match lookup("length", 2) {
        Some(v) => first_real(heap, v).map_err(RSignal::from)?,
        None => (n_levels * k) as f64,
    };
    if len_raw.is_nan() || len_raw < 0.0 {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let total_len = len_raw as usize;
    let labels: Vec<String> = match lookup("labels", 3) {
        Some(v) => {
            let texts = string_vec(heap, interner, v);
            if texts.is_empty() {
                (1..=n_levels).map(|i| i.to_string()).collect()
            } else {
                texts
            }
        }
        None => (1..=n_levels).map(|i| i.to_string()).collect(),
    };
    let ordered_flag = match lookup("ordered", 4) {
        Some(v) => match heap.object(v) {
            Some(RObject::Logical(vals))
                if vals.first().copied().unwrap_or(0) == r_core::object::NA_INTEGER =>
            {
                return Err(EvalError::Condition(
                    "missing value where TRUE/FALSE needed".to_string(),
                )
                .into());
            }
            _ => logical_scalar(heap, v),
        },
        None => false,
    };
    // Cycling exactly as GNU: position i is level ((i / k) mod n)+1.
    let codes: Vec<i32> = (0..total_len)
        .map(|i| {
            if n_levels == 0 {
                r_core::object::NA_INTEGER
            } else {
                ((i / k.max(1)) % n_levels) as i32 + 1
            }
        })
        .collect();
    let result = heap.alloc(RObject::Integer(codes));
    let active_labels: Vec<&String> = labels.iter().take(n_levels).collect();
    for j in 1..active_labels.len() {
        if active_labels[..j].contains(&active_labels[j]) {
            return Err(
                EvalError::Condition(format!("factor level [{}] is duplicated", j + 1)).into(),
            );
        }
    }
    let interned: Vec<_> = active_labels
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let levels_obj = heap.alloc(RObject::String(interned));
    let result =
        copy_with_attrib(heap, interner, result, "levels", levels_obj).map_err(RSignal::from)?;
    let class_texts: Vec<&str> = if ordered_flag {
        vec!["ordered", "factor"]
    } else {
        vec!["factor"]
    };
    let class_interned: Vec<_> = class_texts
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let class_obj = heap.alloc(RObject::String(class_interned));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Variadic: every evaluated operand becomes one list element;
    // tags attach as the names attribute exactly as GNU.
    // Later arguments may run arbitrary R (including gc()). Keep both
    // the spliced promise spine and every completed element reachable.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut items = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", items.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        roots.protect(evaluated);
        let item = force_if_promise(heap, interner, evaluated)?;
        if item != evaluated {
            roots.protect(item);
        }
        items.push(item);
        tags.push(tag_name);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let value = heap.alloc(RObject::List(items));
    if tags.iter().any(|t| t.is_some()) {
        let names: Vec<r_core::intern::InternedStr> = tags
            .iter()
            .map(|t| interner.intern_string(t.as_deref().unwrap_or("")))
            .collect();
        let names_vec = heap.alloc(RObject::String(names));
        return copy_with_attrib(heap, interner, value, "names", names_vec).map_err(RSignal::from);
    }
    Ok(value)
}
