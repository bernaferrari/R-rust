//! Matrix and array constructors (`matrix`, `array`) and dimnames coercion.

use super::super::*;

// GNU src/main/array.c, do_matrix: an omitted extent is inferred only
// after the supplied extent has been converted to a valid R integer.
fn matrix_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: Option<ValueId>,
    name: &str,
    caller_env: ValueId,
) -> Result<Option<usize>, RSignal> {
    let Some(value) = value.filter(|&v| v != ValueId::MISSING) else {
        return Ok(None);
    };
    if !matches!(
        heap.object(value),
        Some(RObject::Real(_) | RObject::Integer(_) | RObject::Logical(_))
    ) || is_factor(heap, interner, value)
    {
        return Err(EvalError::TypeError("non-numeric matrix extent").into());
    }
    let x = first_real(heap, value).unwrap_or(f64::NAN).trunc();
    if !x.is_nan()
        && (x <= i32::MIN as f64 || x > i32::MAX as f64)
        && matches!(heap.object(value), Some(RObject::Real(_)))
    {
        signal_warning_with_call(
            heap,
            interner,
            "NAs introduced by coercion to integer range",
            caller_env,
            heap.eval.primitive_call,
        )?;
    }
    if !x.is_finite() || x <= i32::MIN as f64 || x > i32::MAX as f64 {
        return Err(
            EvalError::Condition(format!("invalid '{name}' value (too large or NA)")).into(),
        );
    }
    if x < 0.0 {
        return Err(EvalError::Condition(format!("invalid '{name}' value (< 0)")).into());
    }
    Ok(Some(x as usize))
}

fn matrix_payload<T: Copy>(
    heap: &Heap,
    values: &[T],
    fill: T,
    total: usize,
    source: impl Fn(usize) -> usize,
) -> Result<Vec<T>, EvalError> {
    heap.check_allocation(total, size_of::<T>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(total)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    if values.is_empty() {
        out.resize(total, fill);
    } else {
        out.extend((0..total).map(|i| values[source(i) % values.len()]));
    }
    Ok(out)
}

/// `matrix(data, nrow, ncol)` — GNU's column-major construction: data
/// recycles to nrow*ncol, and because columns fill contiguously the linear
/// storage IS the data vector — the constructor is recycling plus the dim
/// attribute, nothing more.
pub fn matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Later arguments and condition handlers may execute user code and gc().
    let roots = heap.eval.eval_roots.frame();
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        // A syntactically missing margin is part of matrix's shape
        // inference, not the logical-TRUE value forced missingness receives
        // through dots forwarding. Keep the marker positional so the later
        // extent lookup can distinguish omission from an explicit value.
        let value = if car == ValueId::MISSING {
            car
        } else {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let forced = force_if_promise(heap, interner, evaluated)?;
            materialize_operand(heap, forced)?
        };
        roots.protect(value);
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    const MATRIX_FORMALS: [&str; 5] = ["data", "nrow", "ncol", "byrow", "dimnames"];
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        if let Some(v) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
            return Some(v);
        }
        if let Some(v) = named
            .iter()
            .find(|(n, _)| {
                !n.is_empty()
                    && name.starts_with(n.as_str())
                    && MATRIX_FORMALS
                        .iter()
                        .filter(|f| f.starts_with(n.as_str()))
                        .count()
                        == 1
            })
            .map(|(_, v)| *v)
        {
            return Some(v);
        }
        positional.get(position).copied()
    };
    // GNU's matrix(data = NA, ...) default exactly — an omitted payload is
    // one logical NA before recycling, so zero-column shapes remain typed
    // empty logical matrices rather than constructor errors.
    let data = match lookup("data", 0) {
        Some(value) if value != ValueId::MISSING => value,
        _ => roots.protect(heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER]))),
    };
    // matrix() first calls as.vector(mode = "any") on non-atomic
    // data. Calls and pairlists survive that coercion, then fail the
    // vector check in do_matrix. A call's R length is not a payload.
    let object = heap.object(data);
    let data_len = object.and_then(r_core::altrep::vector_len).ok_or_else(|| {
        let kind = match object {
            Some(RObject::Primitive(id)) if id.is_special() => "special",
            _ => types::type_name(heap, data),
        };
        EvalError::Condition(match kind {
            "NULL" | "pairlist" | "language" => {
                format!("'data' must be of a vector type, was '{kind}'")
            }
            _ => format!("cannot coerce type '{kind}' to vector of type 'any'"),
        })
    })?;
    // GNU's interdependent extents exactly: one missing margin derives
    // from the other through ceiling division, both missing answering
    // the single-column shape.
    let nrow_given = matrix_extent(heap, interner, lookup("nrow", 1), "nrow", caller_env)?;
    let ncol_given = matrix_extent(heap, interner, lookup("ncol", 2), "ncol", caller_env)?;
    let infer = |known: usize| {
        if known == 0 && data_len != 0 {
            return Err(EvalError::TypeError("data is too long"));
        }
        let extent = data_len.div_ceil(known.max(1));
        if extent > i32::MAX as usize {
            return Err(EvalError::TypeError("data is too long"));
        }
        Ok(extent)
    };
    let (nrow, ncol) = match (nrow_given, ncol_given) {
        (Some(nr), Some(nc)) => (nr, nc),
        (Some(nr), None) => (nr, infer(nr)?),
        (None, Some(nc)) => (infer(nc)?, nc),
        (None, None) => (infer(1)?, 1),
    };
    // GNU's byrow exactly: data fills row-major, the transpose reading
    // back into column-major storage.
    let byrow = match lookup("byrow", 3) {
        Some(v) => {
            matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0)
        }
        None => false,
    };
    let count = nrow as u64 * ncol as u64;
    if data_len > 1 && count == 0 {
        signal_warning_with_call(
            heap,
            interner,
            "non-empty data for zero-extent matrix",
            caller_env,
            heap.eval.primitive_call,
        )?;
    } else if data_len > 1 && !count.is_multiple_of(data_len as u64) {
        let mismatch =
            |extent: usize| !data_len.is_multiple_of(extent) && !extent.is_multiple_of(data_len);
        let msg = if mismatch(nrow) {
            format!(
                "data length [{data_len}] is not a sub-multiple or multiple of the number of rows [{nrow}]"
            )
        } else if mismatch(ncol) {
            format!(
                "data length [{data_len}] is not a sub-multiple or multiple of the number of columns [{ncol}]"
            )
        } else {
            let msg =
                format!("data length differs from size of matrix: [{data_len} != {nrow} x {ncol}]");
            let flag = "_R_CHECK_MATRIX_DATA_";
            let strict = match heap.io.env_vars.get(flag) {
                Some(value) => value.clone(),
                None => std::env::var(flag).ok(),
            };
            if matches!(strict.as_deref(), Some("TRUE" | "True" | "true" | "T")) {
                return Err(EvalError::Condition(msg).into());
            }
            msg
        };
        signal_warning_with_call(heap, interner, &msg, caller_env, heap.eval.primitive_call)?;
    }
    let limit = if usize::BITS > 32 {
        1_u64 << 52
    } else {
        i32::MAX as u64
    };
    if count > limit {
        return Err(EvalError::TypeError("too many elements specified").into());
    }
    let total = count as usize;
    // The byrow reading exactly: column-major output position (r, c)
    // draws from row-major input position r*ncol + c.
    let src_pos = |i: usize| -> usize {
        if byrow && nrow > 0 && ncol > 0 {
            let r = i % nrow;
            let c = i / nrow;
            r * ncol + c
        } else {
            i
        }
    };
    // Recycle the data vector to the matrix extent — same-type copying.
    // Empty data with positive target extent fills with GNU's type-specific
    // missing value (NA / 0x00 / NULL) rather than indexing empty slices.
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let payload = match heap.object(data) {
        Some(RObject::Real(v)) => RObject::Real(matrix_payload(heap, v, na, total, src_pos)?),
        Some(RObject::Integer(v)) => RObject::Integer(matrix_payload(
            heap,
            v,
            r_core::object::NA_INTEGER,
            total,
            src_pos,
        )?),
        Some(RObject::Logical(v)) => RObject::Logical(matrix_payload(
            heap,
            v,
            r_core::object::NA_INTEGER,
            total,
            src_pos,
        )?),
        Some(RObject::String(v)) => RObject::String(matrix_payload(
            heap,
            v,
            interner.intern_string("\0NA"),
            total,
            src_pos,
        )?),
        Some(RObject::Complex(v)) => RObject::Complex(matrix_payload(
            heap,
            v,
            r_core::object::RComplex { r: na, i: na },
            total,
            src_pos,
        )?),
        Some(RObject::Raw(v)) => RObject::Raw(matrix_payload(heap, v, 0, total, src_pos)?),
        Some(RObject::List(v)) => {
            RObject::List(matrix_payload(heap, v, ValueId::NIL, total, src_pos)?)
        }
        Some(RObject::Expression(v)) => {
            RObject::Expression(matrix_payload(heap, v, ValueId::NIL, total, src_pos)?)
        }
        _ => return Err(EvalError::TypeError("matrix data must be atomic").into()),
    };
    let result = heap.alloc(payload);
    let dims = heap.alloc(RObject::Integer(vec![nrow as i32, ncol as i32]));
    let with_dim = copy_with_attrib(heap, interner, result, "dim", dims).map_err(RSignal::from)?;
    match lookup("dimnames", 4) {
        Some(dn) if dn != ValueId::NIL && dn != ValueId::MISSING => {
            // GNU's normalize_dimnames discipline exactly: every component
            // coerces to character before installation, integer sequences
            // arriving as their decimal labels.
            let dn = coerce_dimnames_character(heap, interner, dn);
            copy_with_attrib(heap, interner, with_dim, "dimnames", dn).map_err(RSignal::from)
        }
        _ => Ok(with_dim),
    }
}

/// Character coercion of a dimnames list exactly as GNU's
/// normalize_dimnames — each non-NULL component rendering through the
/// type's character labels, real values integral-valued printing bare.
fn coerce_dimnames_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    dn: ValueId,
) -> ValueId {
    let items = match heap.object(dn) {
        Some(RObject::List(items)) => items.clone(),
        _ => return dn,
    };
    let mut out: Vec<ValueId> = Vec::new();
    let mut changed = false;
    for item in items {
        let coerced = match heap.object(item) {
            Some(RObject::String(vals)) => {
                // GNU's normalize_dimnames exactly — zero-length components
                // collapse to NULL rather than surviving as empty vectors.
                if vals.is_empty() { ValueId::NIL } else { item }
            }
            Some(RObject::Integer(vals)) => {
                let text: Vec<_> = vals
                    .iter()
                    .map(|v| {
                        if *v == r_core::object::NA_INTEGER {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&v.to_string())
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(text))
            }
            Some(RObject::Real(vals)) => {
                let text: Vec<_> = vals
                    .iter()
                    .map(|v| {
                        if v.is_nan() {
                            interner.intern_string("\0NA")
                        } else {
                            interner.intern_string(&r_core::print::format_real(*v))
                        }
                    })
                    .collect();
                heap.alloc(RObject::String(text))
            }
            Some(RObject::Nil) | None => item,
            _ => item,
        };
        if coerced != item {
            changed = true;
        }
        out.push(coerced);
    }
    // Preserve identity when nothing changed (matching GNU's
    // normalize_dimnames); any coercion, including collapsing zero-length
    // components to NULL, allocates a rebuilt list.
    if !changed {
        return dn;
    }
    // Preserve dimnames' own `names` attribute on the rebuilt list.
    let names_attr = get_attrib(heap, interner, dn, "names");
    let rebuilt = heap.alloc(RObject::List(out));
    match names_attr {
        Some(nm) => copy_with_attrib(heap, interner, rebuilt, "names", nm).unwrap_or(rebuilt),
        None => rebuilt,
    }
}

/// `array(data, dim, dimnames)` — GNU's n-dimensional constructor: the
/// data recycles to the dim product exactly as matrix() does, an absent
/// data argument yields a logical NA, and dim attaches as the integer
/// extent vector.
pub fn array_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.is_empty() {
        // array() with no arguments is one logical NA of dimension 1.
        let value = heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER]));
        let dim_obj = heap.alloc(RObject::Integer(vec![1]));
        return copy_with_attrib(heap, interner, value, "dim", dim_obj).map_err(RSignal::from);
    }
    let mut data_arg = ValueId::NIL;
    let mut dim_arg = ValueId::NIL;
    let mut dimnames_arg = ValueId::NIL;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("dim") => dim_arg = v,
            Some("dimnames") => dimnames_arg = v,
            _ => {
                if positional == 1 {
                    data_arg = v;
                } else if positional == 2 {
                    dim_arg = v;
                } else if positional == 3 {
                    dimnames_arg = v;
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let dims: Vec<i32> = match heap.object(dim_arg) {
        Some(RObject::Integer(vals)) => vals.clone(),
        Some(RObject::Real(vals)) => {
            let mut out = Vec::with_capacity(vals.len());
            for &v in vals {
                if v.is_nan() {
                    out.push(r_core::object::NA_INTEGER);
                } else if v < 0.0 {
                    return Err(
                        EvalError::TypeError("negative length vectors are not allowed").into(),
                    );
                } else if v > i32::MAX as f64 {
                    return Err(EvalError::TypeError("'dim' specifies too large an array").into());
                } else {
                    out.push(v as i32);
                }
            }
            out
        }
        None | Some(RObject::Nil) => Vec::new(),
        _ => vec![1],
    };
    if data_arg == ValueId::NIL || matches!(heap.object(data_arg), Some(RObject::Nil)) {
        return Err(EvalError::TypeError("'data' must be of a vector type, was 'NULL'").into());
    }
    if dims.is_empty() {
        return Err(EvalError::TypeError("'dim' cannot be of length 0").into());
    }
    let mut has_zero = false;
    for &d in &dims {
        if d == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("the dims contain missing values").into());
        }
        if d < 0 {
            return Err(EvalError::TypeError("negative length vectors are not allowed").into());
        }
        if d == 0 {
            has_zero = true;
        }
    }
    let total = if has_zero {
        0usize
    } else {
        dims.iter()
            .try_fold(1u64, |acc, &d| {
                acc.checked_mul(d as u64).filter(|&n| n <= (1u64 << 52))
            })
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(EvalError::TypeError("'dim' specifies too large an array"))?
    };
    let n = heap.alloc(RObject::Real(vec![total as f64]));
    let rep_args = promise_args(heap, &[data_arg, n], caller_env);
    let value = rep_len_primitive(heap, interner, rep_args, caller_env)?;
    let mut dim_obj = heap.alloc(RObject::Integer(dims.clone()));
    if let Some(dim_names) = get_attrib(heap, interner, dim_arg, "names") {
        dim_obj =
            copy_with_attrib(heap, interner, dim_obj, "names", dim_names).map_err(RSignal::from)?;
    }
    let mut result =
        copy_with_attrib(heap, interner, value, "dim", dim_obj).map_err(RSignal::from)?;
    if dimnames_arg != ValueId::NIL && !matches!(heap.object(dimnames_arg), Some(RObject::Nil)) {
        let Some(RObject::List(dn_items)) = heap.object(dimnames_arg) else {
            return Err(EvalError::TypeError("'dimnames' must be a list").into());
        };
        if dn_items.len() != dims.len() {
            return Err(EvalError::Condition(format!(
                "length of 'dimnames' [{}] not equal to array extent",
                dn_items.len()
            ))
            .into());
        }
        let dimnames_arg = coerce_dimnames_character(heap, interner, dimnames_arg);
        result = copy_with_attrib(heap, interner, result, "dimnames", dimnames_arg)
            .map_err(RSignal::from)?;
    }
    Ok(result)
}
