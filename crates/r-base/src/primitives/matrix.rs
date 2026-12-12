use super::*;

/// Evaluate every supplied matrix operand once before the matrixOps
/// dispatch/fallback split. GNU's primitive entry receives an evaluated
/// argument spine; group dispatch then wraps those very values in promises
/// so a side-effecting operand evaluates exactly once either way.
fn eval_matrix_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    let mut operands = Vec::new();
    let mut cursor = args;
    for _ in 0..100_000 {
        let Some((car, cdr, _)) = pairlist_parts(heap, cursor) else {
            break;
        };
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", operands.len() + 1)).into(),
            );
        }
        let evaluated = eval(heap, interner, car, caller_env)?;
        let forced = force_if_promise(heap, interner, evaluated)?;
        operands.push(materialize_operand(heap, forced)?);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(operands)
}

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
        signal_warning(
            heap,
            interner,
            "NAs introduced by coercion to integer range",
            caller_env,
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
    let data_len = vector_length(heap, data)
        .ok_or(EvalError::TypeError("matrix data must be a vector"))
        .map_err(RSignal::from)?;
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
        signal_warning(
            heap,
            interner,
            "non-empty data for zero-extent matrix",
            caller_env,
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
        signal_warning(heap, interner, &msg, caller_env)?;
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
    // Identity preservation exactly as GNU arranges — untouched lattices
    // keep the original object, but any coercion (including zero-length
    // components collapsing to NULL) rebuilds.
    if !changed {
        return dn;
    }
    // GNU's normalize_dimnames exactly — the margin names riding the
    // rebuilt list exactly as the original lattice carries them.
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
        Some(RObject::Real(vals)) => vals.iter().map(|&v| v as i32).collect(),
        _ => vec![1],
    };
    if data_arg == ValueId::NIL || matches!(heap.object(data_arg), Some(RObject::Nil)) {
        return Err(EvalError::TypeError("'data' must be of a vector type, was 'NULL'").into());
    }
    if dims.is_empty() {
        return Err(EvalError::TypeError("'dim' cannot be of length 0").into());
    }
    let mut total = 1usize;
    for &d in &dims {
        if d < 0 {
            return Err(EvalError::TypeError("negative length vectors are not allowed").into());
        }
        total = total
            .checked_mul(d as usize)
            .ok_or(EvalError::TypeError("'dim' specifies too large an array"))?;
    }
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

/// `xtabs(formula)` — tabulate counts over the formula's terms. The
/// one-sided formula's terms evaluate in the calling environment, counts
/// tabulate per sorted-unique level combination column-major exactly as
/// table semantics, and the result carries the xtabs/table class pair
/// with dimnames named by the deparsed term text exactly as GNU.
pub fn xtabs_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut formula = ValueId::NIL;
    let mut data = ValueId::NIL;
    let mut drop_unused = false;
    let mut na_rm = false;
    let mut na_action_name: Option<String> = None;
    let mut add_na = false;
    {
        let mut cursor = args;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            let (car, tag, next) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            {
                // GNU's na.action arrangement exactly — the handler is
                // recognized by the unevaluated symbol's name exactly as
                // the model-frame lattice dispatches on the function.
                let raw_tag = if tag == ValueId::NIL {
                    None
                } else {
                    match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    }
                };
                if raw_tag.as_deref() == Some("na.action")
                    && let Some(RObject::Symbol { name, .. }) = heap.object(car)
                {
                    na_action_name = Some(interner.symbol_name(*name).to_string());
                }
            }
            let value = eval(heap, interner, car, caller_env)?;
            {
                let tag_probe = if tag == ValueId::NIL {
                    None
                } else {
                    match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    }
                };
                match tag_probe.as_deref() {
                    Some("drop.unused.levels") => drop_unused = logical_scalar(heap, value),
                    Some("na.rm") => na_rm = logical_scalar(heap, value),
                    Some("addNA") => add_na = logical_scalar(heap, value),
                    _ => {}
                }
            }
            let tag_name = if tag == ValueId::NIL {
                None
            } else {
                match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                }
            };
            match tag_name.as_deref() {
                Some("data") => data = value,
                None => {
                    // GNU's positional arrangement exactly — the first
                    // positional operand is the formula, the second the
                    // data frame exactly as xtabs' signature arranges.
                    if formula == ValueId::NIL {
                        formula = value;
                    } else if data == ValueId::NIL {
                        data = value;
                    }
                }
                _ => {
                    if formula == ValueId::NIL {
                        formula = value;
                    }
                }
            }
            cursor = next;
        }
    }
    // The formula's right-hand side: the second element of the tilde call
    // for one-sided form; terms split across the plus chain exactly as
    // GNU's terms.object decomposition.
    // GNU's two-sided arrangement exactly — the LHS carries the weight
    // column, the right-hand side the binning terms exactly as xtabs'
    // model frame arranges.
    let mut lhs = ValueId::NIL;
    let rhs = match heap.object(formula) {
        Some(RObject::Language { cdr, .. }) => match heap.object(*cdr) {
            Some(RObject::Pairlist { car, cdr: rest, .. }) => {
                if *rest != ValueId::NIL
                    && let Some(RObject::Pairlist { car: second, .. }) = heap.object(*rest)
                {
                    lhs = *car;
                    *second
                } else {
                    *car
                }
            }
            _ => return Err(EvalError::TypeError("xtabs requires a formula").into()),
        },
        _ => return Err(EvalError::TypeError("xtabs requires a formula").into()),
    };
    // Split the plus chain into terms.
    let mut terms: Vec<ValueId> = Vec::new();
    let mut stack = vec![rhs];
    while let Some(term) = stack.pop() {
        let is_plus = match heap.object(term) {
            Some(RObject::Language { car, .. }) => match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "+",
                _ => false,
            },
            _ => false,
        };
        if is_plus {
            if let Some(RObject::Language { cdr, .. }) = heap.object(term) {
                let mut parts = Vec::new();
                let mut cursor = *cdr;
                for _ in 0..100_000 {
                    if cursor == ValueId::NIL {
                        break;
                    }
                    if let Some(RObject::Pairlist { car, cdr: next, .. }) = heap.object(cursor) {
                        parts.push((*car, *next));
                        cursor = *next;
                    } else {
                        break;
                    }
                }
                if parts.len() == 2 {
                    stack.push(parts[1].0);
                    stack.push(parts[0].0);
                    continue;
                }
            }
            terms.push(term);
        } else {
            terms.push(term);
        }
    }
    // GNU's dot arrangement exactly — a `.` term expands across every
    // data column besides the weight exactly as the model-frame lattice
    // arranges, the columns binning in frame order.
    let mut expanded_terms: Vec<ValueId> = Vec::new();
    let mut dot_names: Vec<Option<String>> = Vec::new();
    for term in &terms {
        let is_dot = matches!(
            heap.object(*term),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "."
        );
        if is_dot && data != ValueId::NIL {
            let cols = match heap.object(data) {
                Some(RObject::List(items)) => Some(items.clone()),
                _ => None,
            };
            if let Some(items) = cols
                && let Some(names_id) = get_attrib(heap, interner, data, "names")
                && let Some(RObject::String(names)) = heap.object(names_id).cloned()
            {
                let lhs_name = match heap.object(lhs) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    _ => String::new(),
                };
                for (i, nm) in names.iter().enumerate() {
                    let text = interner.string_text(*nm).to_string();
                    if text != lhs_name && i < items.len() {
                        expanded_terms.push(items[i]);
                        dot_names.push(Some(text));
                    }
                }
                continue;
            }
        }
        expanded_terms.push(*term);
        dot_names.push(None);
    }
    // Evaluate each term in the caller environment; tabulate combinations.
    let mut columns: Vec<Vec<String>> = Vec::new();
    let mut term_names: Vec<String> = Vec::new();
    let mut factor_levels: Vec<Option<Vec<String>>> = Vec::new();
    for term in &expanded_terms {
        let value = if data != ValueId::NIL {
            let column = match heap.object(*term) {
                Some(RObject::Symbol { name, .. }) => {
                    let want = interner.symbol_name(*name).to_string();
                    // data frames are lists with a names attribute; find
                    // the column positionally exactly as GNU's model frame.
                    let cols = match heap.object(data) {
                        Some(RObject::List(items)) => Some(items.clone()),
                        _ => None,
                    };
                    let mut found = ValueId::NIL;
                    if let Some(items) = cols
                        && let Some(names_id) = get_attrib(heap, interner, data, "names")
                        && let Some(RObject::String(names)) = heap.object(names_id)
                    {
                        for (i, nm) in names.iter().enumerate() {
                            if interner.string_text(*nm) == want && i < items.len() {
                                found = items[i];
                                break;
                            }
                        }
                    }
                    found
                }
                _ => ValueId::NIL,
            };
            if column != ValueId::NIL {
                column
            } else {
                eval(heap, interner, *term, caller_env)?
            }
        } else {
            eval(heap, interner, *term, caller_env)?
        };
        // GNU's factor arrangement exactly — integer codes resolve through
        // the level labels, the full level ladder binning in level order
        // exactly as the model frame carries it.
        let column_levels: Option<Vec<String>> = if is_factor(heap, interner, value) {
            get_attrib(heap, interner, value, "levels").map(|l| string_vec(heap, interner, l))
        } else {
            None
        };
        let texts: Vec<String> = match (heap.object(value), &column_levels) {
            (Some(RObject::Integer(vals)), Some(ladder)) => vals
                .iter()
                .map(|&c| {
                    if c == r_core::object::NA_INTEGER {
                        " NA".to_string()
                    } else {
                        ladder
                            .get((c - 1) as usize)
                            .cloned()
                            .unwrap_or_else(|| c.to_string())
                    }
                })
                .collect(),
            _ => match heap.object(value) {
                Some(RObject::String(vals)) => vals
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect(),
                Some(RObject::Integer(vals)) => vals.iter().map(|v| v.to_string()).collect(),
                Some(RObject::Real(vals)) => vals
                    .iter()
                    .map(|v| r_core::print::format_real(*v))
                    .collect(),
                Some(RObject::Logical(vals)) => vals
                    .iter()
                    .map(|&v| {
                        if v == r_core::object::NA_INTEGER {
                            "NA".to_string()
                        } else if v != 0 {
                            "TRUE".to_string()
                        } else {
                            "FALSE".to_string()
                        }
                    })
                    .collect(),
                _ => return Err(EvalError::TypeError("xtabs terms must be vectors").into()),
            },
        };
        columns.push(texts);
        let override_name = dot_names.get(term_names.len()).cloned().flatten();
        term_names
            .push(override_name.unwrap_or_else(|| r_core::print::deparse(heap, interner, *term)));
        factor_levels.push(column_levels);
    }
    if columns.is_empty() {
        return Err(EvalError::TypeError("xtabs requires terms").into());
    }
    let n = columns[0].len();
    // GNU's level arrangement exactly — factor columns bin through the
    // level ladder in level order, non-factor columns through the sorted
    // unique of observed values; drop.unused.levels prunes the unobserved.
    let levels: Vec<Vec<String>> = columns
        .iter()
        .enumerate()
        .map(|(j, col)| {
            let mut lv: Vec<String> = match &factor_levels[j] {
                Some(ladder) => ladder.clone(),
                None => {
                    let mut u: Vec<String> = col.clone();
                    u.sort();
                    u.dedup();
                    u
                }
            };
            lv.retain(|l| l != "\0NA");
            if drop_unused {
                lv.retain(|l| col.iter().any(|observed| observed == l));
            }
            // GNU's addNA arrangement exactly — a column carrying any
            // missing entry gains the explicit NA level trailing the
            // observed ladder exactly as the factor lattice arranges.
            if add_na
                && col.iter().any(|t| t == "\0NA" || t == " NA" || t == "NA")
                && !lv.iter().any(|l| l == "\0NA")
            {
                lv.push("\0NA".to_string());
            }
            lv
        })
        .collect();
    let dims: Vec<usize> = levels.iter().map(|l| l.len()).collect();
    let total: usize = dims.iter().product();
    // GNU's integer arrangement exactly — integer weights sum through the
    // integer lattice exactly as the driver's "keeping integer in
    // sum()mation of integers" arranges, the result receding to double
    // precision only for real weights.
    let mut integer_weights = false;
    // GNU's weight arrangement exactly — a two-sided formula sums the LHS
    // column per bin exactly as xtabs' cross-classification arranges, the
    // result receding to double precision.
    let weights: Option<Vec<f64>> = if lhs != ValueId::NIL && data != ValueId::NIL {
        let column = match heap.object(lhs) {
            Some(RObject::Symbol { name, .. }) => {
                let want = interner.symbol_name(*name).to_string();
                let cols = match heap.object(data) {
                    Some(RObject::List(items)) => Some(items.clone()),
                    _ => None,
                };
                let mut found = ValueId::NIL;
                if let Some(items) = cols
                    && let Some(names_id) = get_attrib(heap, interner, data, "names")
                    && let Some(RObject::String(names)) = heap.object(names_id)
                {
                    for (i, nm) in names.iter().enumerate() {
                        if interner.string_text(*nm) == want && i < items.len() {
                            found = items[i];
                            break;
                        }
                    }
                }
                found
            }
            _ => ValueId::NIL,
        };
        let weight_col = if column != ValueId::NIL {
            column
        } else {
            eval(heap, interner, lhs, caller_env)?
        };
        integer_weights = matches!(heap.object(weight_col), Some(RObject::Integer(_)));
        Some(numeric_vector(heap, weight_col))
    } else if lhs != ValueId::NIL {
        let weight_col = eval(heap, interner, lhs, caller_env)?;
        integer_weights = matches!(heap.object(weight_col), Some(RObject::Integer(_)));
        Some(numeric_vector(heap, weight_col))
    } else {
        None
    };
    // GNU's na.fail arrangement exactly — the model frame refuses any
    // row carrying a missing entry in the terms or the weight column,
    // the handler's error surfacing exactly as na.action arranges.
    if na_action_name.as_deref() == Some("na.fail") {
        let term_na = columns
            .iter()
            .any(|col| col.iter().any(|t| t == "\0NA" || t == " NA" || t == "NA"));
        let weight_na = weights
            .as_ref()
            .is_some_and(|w| w.iter().any(|x| x.is_nan()));
        if term_na || weight_na {
            return Err(EvalError::Condition("missing values in object".to_string()).into());
        }
    }
    let mut counts = vec![0i32; total];
    let mut sums = vec![0.0f64; total];
    let mut int_sums = vec![0i64; total];
    for row in 0..n {
        let mut flat = 0usize;
        let mut stride = 1usize;
        let mut valid = true;
        for (j, col) in columns.iter().enumerate() {
            let text = &col[row];
            // GNU's addNA binning exactly — missing entries ride the
            // explicit NA level when the column carries one, otherwise
            // the row drops exactly as the default lattice arranges.
            let missingish = text == "\0NA" || (add_na && (text == " NA" || text == "NA"));
            if text == "\0NA" && !add_na {
                valid = false;
                break;
            }
            let probe = if missingish && levels[j].iter().any(|l| l == "\0NA") {
                "\0NA"
            } else {
                text.as_str()
            };
            match levels[j].iter().position(|l| l == probe) {
                Some(idx) => {
                    flat += idx * stride;
                    stride *= dims[j].max(1);
                }
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if valid && flat < total {
            match &weights {
                Some(w) => {
                    let wi = w.get(row).copied().unwrap_or(f64::NAN);
                    // GNU's na.action arrangement exactly — explicit na.omit
                    // drops the row carrying a missing weight entirely, the
                    // default and na.pass arrangements propagating the missing
                    // entry through the addition exactly as the reduction
                    // lattice arranges.
                    if wi.is_nan() && na_action_name.as_deref() == Some("na.omit") {
                        continue;
                    }
                    if !wi.is_nan() || !na_rm {
                        sums[flat] += if wi.is_nan() && na_rm { 0.0 } else { wi };
                        if integer_weights && !wi.is_nan() {
                            int_sums[flat] += wi as i64;
                        }
                    }
                }
                None => counts[flat] += 1,
            }
        }
    }
    let values = match &weights {
        Some(_) if integer_weights => {
            // GNU's integer summation exactly — the accumulated lattice
            // recedes to integer exactly as the driver pins, overflow
            // answering the missing arrangement.
            let ints: Vec<i32> = int_sums
                .iter()
                .map(|&s| {
                    if s > i32::MAX as i64 || s < i32::MIN as i64 {
                        r_core::object::NA_INTEGER
                    } else {
                        s as i32
                    }
                })
                .collect();
            heap.alloc(RObject::Integer(ints))
        }
        Some(_) => heap.alloc(RObject::Real(sums)),
        None => heap.alloc(RObject::Integer(counts)),
    };
    let dim_vec = heap.alloc(RObject::Integer(dims.iter().map(|&d| d as i32).collect()));
    // dimnames: one character vector per term, the list named by the
    // deparsed term text exactly as GNU.
    let dn_inners: Vec<ValueId> = levels
        .iter()
        .map(|lv| {
            let interned: Vec<r_core::intern::InternedStr> =
                lv.iter().map(|s| interner.intern_string(s)).collect();
            heap.alloc(RObject::String(interned))
        })
        .collect();
    let dn_list = heap.alloc(RObject::List(dn_inners));
    let term_interned: Vec<r_core::intern::InternedStr> = term_names
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let dn_names = heap.alloc(RObject::String(term_interned));
    let dn_list =
        copy_with_attrib(heap, interner, dn_list, "names", dn_names).map_err(RSignal::from)?;
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("xtabs"),
        interner.intern_string("table"),
    ]));
    let names_vec = heap.alloc(RObject::String(
        levels[0]
            .iter()
            .map(|s| interner.intern_string(s))
            .collect(),
    ));
    let with_dim =
        copy_with_attrib(heap, interner, values, "dim", dim_vec).map_err(RSignal::from)?;
    let with_dn =
        copy_with_attrib(heap, interner, with_dim, "dimnames", dn_list).map_err(RSignal::from)?;
    let with_class =
        copy_with_attrib(heap, interner, with_dn, "class", class).map_err(RSignal::from)?;
    if dims.len() == 1 {
        copy_with_attrib(heap, interner, with_class, "names", names_vec).map_err(RSignal::from)
    } else {
        Ok(with_class)
    }
}

/// tabulate(bin, nbins) — bin counts for positive integer positions;
/// NA, zero, negative, and out-of-range values drop exactly as GNU.
/// Non-integer numerics truncate toward zero.
pub fn tabulate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal tabulate contract exactly: the user-level closure in
    // tabulate.R performs numeric/factor validation and integer coercion,
    // while the internal accepts only an integer bin vector plus nbin.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let values = match heap.object(operands[0]) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => return Err(EvalError::TypeError("invalid input").into()),
    };
    let nbins_value = force_if_promise(heap, interner, operands[1])?;
    let nbins = match heap.object(nbins_value) {
        Some(RObject::Integer(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Real(values)) => values
            .first()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    *v as i32
                }
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Logical(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        _ => r_core::object::NA_INTEGER,
    };
    if nbins == r_core::object::NA_INTEGER || nbins < 0 {
        return Err(EvalError::Condition("invalid 'nbin' argument".to_string()).into());
    }
    let nbins = nbins as usize;
    let mut counts = vec![0i32; nbins];
    for value in values {
        if value != r_core::object::NA_INTEGER && value > 0 && value as usize <= nbins {
            counts[(value - 1) as usize] += 1;
        }
    }
    Ok(heap.alloc(RObject::Integer(counts)))
}

/// prop.table(x, margin) — x divided by its margin sums. The default sums
/// everything; margin 1 divides by row sums, margin 2 by column sums.
pub fn prop_table_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "margin"])?;
    let x = bound[0].ok_or(EvalError::TypeError("prop.table requires x"))?;
    let values = numeric_vector(heap, x);
    let dims: Vec<i32> = get_attrib(heap, interner, x, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let margin: Option<i32> = bound[1]
        .filter(|v| !matches!(heap.object(*v), Some(RObject::Nil) | None))
        .and_then(|v| first_real(heap, v).ok())
        .map(|v| v as i32);
    let total: f64 = values.iter().sum();
    let mut divisors = vec![total; values.len()];
    if let (Some(m), 2) = (margin, dims.len()) {
        let nrow = dims[0] as usize;
        let ncol = dims[1] as usize;
        if m == 1 {
            // Row sums — rows are strided by 1 in column-major order.
            for r in 0..nrow {
                let mut s = 0.0;
                for c in 0..ncol {
                    s += values[r + c * nrow];
                }
                for c in 0..ncol {
                    divisors[r + c * nrow] = s;
                }
            }
        } else if m == 2 {
            for c in 0..ncol {
                let mut s = 0.0;
                for r in 0..nrow {
                    s += values[r + c * nrow];
                }
                for r in 0..nrow {
                    divisors[r + c * nrow] = s;
                }
            }
        }
    }
    let out: Vec<f64> = values
        .iter()
        .zip(divisors.iter())
        .map(|(v, d)| if *d == 0.0 { f64::NAN } else { v / d })
        .collect();
    let mut result = heap.alloc(RObject::Real(out));
    if !dims.is_empty() {
        let dims_obj = heap.alloc(RObject::Integer(dims));
        result =
            copy_with_attrib(heap, interner, result, "dim", dims_obj).map_err(RSignal::from)?;
    }
    if let Some(dn) = get_attrib(heap, interner, x, "dimnames") {
        result = copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)?;
    }
    Ok(result)
}

/// row/col — the index matrices: row(x)[i,j] = i, col(x)[i,j] = j over the
/// input's dimensions. GNU allocates a fresh index matrix with only the dim
/// attribute; input dimnames deliberately do not ride across.
pub fn rowcol_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    let x = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("row/col require x"))?;
    let as_factor = positional.get(1).is_some_and(|v| logical_scalar(heap, *v));
    let dims: Vec<i32> = get_attrib(heap, interner, x, "dim")
        .and_then(|d| match heap.object(d) {
            Some(RObject::Integer(v)) => Some(v.clone()),
            _ => None,
        })
        .ok_or_else(|| {
            let which = if op == ROW_FN { "row" } else { "col" };
            // GNU's exact sprintf-attributed text — the invoking
            // primitive's name completing the message exactly as
            // do_rowscols arranges.
            EvalError::Condition(format!(
                "a matrix-like object is required as argument to '{which}'"
            ))
        })
        .map_err(RSignal::from)?;
    let nrow = dims[0] as usize;
    let ncol = if dims.len() > 1 { dims[1] as usize } else { 1 };
    let mut out = Vec::with_capacity(nrow * ncol);
    for c in 0..ncol {
        for r in 0..nrow {
            out.push(if op == ROW_FN {
                r as i32 + 1
            } else {
                c as i32 + 1
            });
        }
    }
    let result = heap.alloc(RObject::Integer(out));
    let result = if as_factor {
        // GNU row/col(as.factor=TRUE) factor exactly: codes are the row or
        // column indices and the complete 1:dimension sequence supplies the
        // levels, with dim still attached after the factor attributes.
        let extent = if op == ROW_FN { nrow } else { ncol };
        let level_ids: Vec<_> = (1..=extent)
            .map(|level| interner.intern_string(&level.to_string()))
            .collect();
        let levels_obj = heap.alloc(RObject::String(level_ids));
        let factored = copy_with_attrib(heap, interner, result, "levels", levels_obj)
            .map_err(RSignal::from)?;
        let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("factor")]));
        copy_with_attrib(heap, interner, factored, "class", class_obj).map_err(RSignal::from)?
    } else {
        result
    };
    let dims_obj = heap.alloc(RObject::Integer(dims));
    copy_with_attrib(heap, interner, result, "dim", dims_obj).map_err(RSignal::from)
}

/// t(x) — GNU's transpose exactly: dims swap and the column-major
/// data reorders as out[j,m+i*n]... expressed index-exactly: element
/// (i,j) of the input lands at (j,i), so out[k] where k = i + j*nrow
/// maps from in[j + i*ncol_out]... the column-major permutation.
pub fn transpose_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x"])?;
    let Some(x) = slots[0] else {
        return Ok(ValueId::NIL);
    };
    // as.matrix coercion exactly as GNU: vectors become single-column.
    let (data_len, nrow, ncol) = matrix_shape(heap, interner, x);
    if nrow == 0 || ncol == 0 {
        return Ok(x);
    }
    let object = match heap.object(x) {
        Some(obj) => obj.clone(),
        None => return Ok(ValueId::NIL),
    };
    let permute = |idx_of: usize| -> usize {
        let i = idx_of % ncol;
        let j = idx_of / ncol;
        j + i * nrow
    };
    let result = match object {
        RObject::Real(values) => {
            let perm: Vec<f64> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Real(perm))
        }
        RObject::Integer(values) => {
            let perm: Vec<i32> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Integer(perm))
        }
        RObject::Logical(values) => {
            let perm: Vec<i32> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Logical(perm))
        }
        RObject::String(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::String(perm))
        }
        RObject::List(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::List(perm))
        }
        RObject::Complex(values) => {
            let perm: Vec<_> = (0..values.len()).map(|k| values[permute(k)]).collect();
            heap.alloc(RObject::Complex(perm))
        }
        _ => return Ok(x),
    };
    let _ = data_len;
    // dim becomes c(ncol, nrow) exactly, the dimnames swapping margins
    // exactly as GNU's do_transpose — the row names answering first.
    let dim_id = heap.alloc(RObject::Integer(vec![ncol as i32, nrow as i32]));
    let result = copy_with_attrib(heap, interner, result, "dim", dim_id)?;
    let dimnames = get_attrib(heap, interner, x, "dimnames");
    if let Some(dn) = dimnames
        && let Some(RObject::List(items)) = heap.object(dn).cloned()
    {
        if items.len() == 2 {
            let first = items[0];
            let second = items[1];
            let mut swapped = heap.alloc(RObject::List(vec![second, first]));
            // GNU do_transpose swaps names(dimnames) alongside the two margins.
            if let Some(dn_names_id) = get_attrib(heap, interner, dn, "names")
                && let Some(RObject::String(ns)) = heap.object(dn_names_id).cloned()
                && ns.len() == 2
            {
                let swapped_names = heap.alloc(RObject::String(vec![ns[1], ns[0]]));
                swapped = copy_with_attrib(heap, interner, swapped, "names", swapped_names)
                    .map_err(RSignal::from)?;
            }
            return copy_with_attrib(heap, interner, result, "dimnames", swapped)
                .map_err(RSignal::from);
        }
        if items.len() == 1 {
            // GNU do_transpose on a 1-D array turns dimnames = list(a) into
            // list(NULL, a) with names = c("", name_a) when named.
            let mut swapped = heap.alloc(RObject::List(vec![ValueId::NIL, items[0]]));
            if let Some(dn_names_id) = get_attrib(heap, interner, dn, "names")
                && let Some(RObject::String(ns)) = heap.object(dn_names_id).cloned()
                && !ns.is_empty()
            {
                let empty = interner.intern_string("");
                let swapped_names = heap.alloc(RObject::String(vec![empty, ns[0]]));
                swapped = copy_with_attrib(heap, interner, swapped, "names", swapped_names)
                    .map_err(RSignal::from)?;
            }
            return copy_with_attrib(heap, interner, result, "dimnames", swapped)
                .map_err(RSignal::from);
        }
    }
    Ok(result)
}

/// The shape helper transpose and as.matrix share: (len, nrow, ncol)
/// with vectors reading as single-column exactly as as.matrix.
pub fn matrix_shape(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: r_core::id::ValueId,
) -> (usize, usize, usize) {
    let len = vector_length(heap, x).unwrap_or(0);
    match get_attrib(heap, interner, x, "dim") {
        Some(dim_id) => {
            let dims: Vec<usize> = match heap.object(dim_id) {
                Some(RObject::Integer(values)) => {
                    values.iter().map(|v| (*v).max(0) as usize).collect()
                }
                _ => Vec::new(),
            };
            if dims.len() == 2 {
                (len, dims[0], dims[1])
            } else {
                (len, len, 1)
            }
        }
        None => (len, len, 1),
    }
}

/// is.matrix(x) — exactly GNU: a two-dimensional dim attribute.
pub fn is_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "is.matrix", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let slots = eval_matched_args(heap, interner, probe.promised_args, caller_env, &["x"])?;
    let answer = slots[0].is_some_and(|x| match get_attrib(heap, interner, x, "dim") {
        Some(dim_id) => match heap.object(dim_id) {
            Some(RObject::Integer(values)) => values.len() == 2,
            _ => false,
        },
        None => false,
    });
    Ok(heap.alloc(RObject::Logical(vec![i32::from(answer)])))
}

/// as.matrix(x) — vectors gain the single-column dim exactly as GNU;
/// matrices pass through unchanged.
pub fn as_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x"])?;
    let Some(x) = slots[0] else {
        return Ok(ValueId::NIL);
    };
    if let Some(dim_id) = get_attrib(heap, interner, x, "dim")
        && let Some(RObject::Integer(values)) = heap.object(dim_id)
        && values.len() == 2
    {
        return Ok(x);
    }
    // GNU's as.matrix.dist exactly — the Size attribute sizes the
    // symmetric expansion with the lower-triangle vector filling both
    // triangles column-major exactly as the distance lattice arranges.
    if class_contains(heap, interner, x, "dist")
        && let Some(size_id) = get_attrib(heap, interner, x, "Size")
    {
        let n = match heap.object(size_id) {
            Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as usize,
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(0) as usize
            }
            _ => 0,
        };
        if n > 0 {
            let elems = reals_of_value(heap, x).unwrap_or_default();
            let mut cells = vec![0.0f64; n * n];
            let mut idx = 0usize;
            for j in 0..n.saturating_sub(1) {
                for i in (j + 1)..n {
                    let v = elems.get(idx).copied().unwrap_or(0.0);
                    cells[j * n + i] = v;
                    cells[i * n + j] = v;
                    idx += 1;
                }
            }
            let mat = heap.alloc(RObject::Real(cells));
            let dim = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
            return copy_with_attrib(heap, interner, mat, "dim", dim).map_err(RSignal::from);
        }
    }
    // GNU's as.matrix.data.frame exactly — columns of equal length
    // coerce to the common type laid out column-major with the names
    // lattice exactly as the frame arranges.
    if let Some(RObject::List(columns)) = heap.object(x).cloned() {
        let ncols = columns.len();
        // GNU's zero-column arrangement exactly — an empty frame coerces
        // to a logical matrix of zero columns and the frame's row count
        // exactly as as.matrix.data.frame arranges.
        if ncols == 0 && class_contains(heap, interner, x, "data.frame") {
            let nrows = match get_attrib(heap, interner, x, "row.names") {
                Some(rn) => vector_length(heap, rn).unwrap_or(0),
                None => 0,
            };
            let mat = heap.alloc(RObject::Logical(Vec::new()));
            let dim_id = heap.alloc(RObject::Integer(vec![nrows as i32, 0]));
            let out =
                copy_with_attrib(heap, interner, mat, "dim", dim_id).map_err(RSignal::from)?;
            let row_names = get_attrib(heap, interner, x, "row.names");
            let dn = heap.alloc(RObject::List(vec![
                row_names.unwrap_or(ValueId::NIL),
                ValueId::NIL,
            ]));
            return copy_with_attrib(heap, interner, out, "dimnames", dn).map_err(RSignal::from);
        }
        if ncols > 0 {
            let col_values: Vec<Vec<f64>> = columns
                .iter()
                .map(|c| match heap.object(*c) {
                    Some(RObject::Real(v)) => Some(v.clone()),
                    Some(RObject::Integer(v)) => Some(v.iter().map(|&e| e as f64).collect()),
                    Some(RObject::Logical(v)) => Some(
                        v.iter()
                            .map(|&e| {
                                if e == 0 {
                                    0.0
                                } else if e == i32::MIN {
                                    f64::from_bits(r_core::object::NA_REAL_BITS)
                                } else {
                                    1.0
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            if col_values.len() == ncols {
                let nrows = col_values[0].len();
                if col_values.iter().all(|c| c.len() == nrows) {
                    let mut flat = Vec::with_capacity(nrows * ncols);
                    for c in &col_values {
                        flat.extend_from_slice(c);
                    }
                    let mat = heap.alloc(RObject::Real(flat));
                    let dim_id = heap.alloc(RObject::Integer(vec![nrows as i32, ncols as i32]));
                    let out = copy_with_attrib(heap, interner, mat, "dim", dim_id)
                        .map_err(RSignal::from)?;
                    // the dimnames exactly as the frame's row.names and
                    // column names arrange
                    let row_names = get_attrib(heap, interner, x, "row.names");
                    let col_names = get_attrib(heap, interner, x, "names");
                    if let Some(cn) = col_names {
                        let dn =
                            heap.alloc(RObject::List(vec![row_names.unwrap_or(ValueId::NIL), cn]));
                        let out2 = copy_with_attrib(heap, interner, out, "dimnames", dn)
                            .map_err(RSignal::from)?;
                        return Ok(out2);
                    }
                    return Ok(out);
                }
            }
        }
    }
    let len = vector_length(heap, x).unwrap_or(0) as i32;
    let dim_id = heap.alloc(RObject::Integer(vec![len, 1]));
    copy_with_attrib(heap, interner, x, "dim", dim_id).map_err(RSignal::from)
}

/// Matrix algebra over dim-attributed vectors exactly as GNU: `%*%` is
/// the inner product with column-major layout, crossprod and tcrossprod
/// the transpose products, and max.col the row-wise maxima positions with
/// first/last tie breaking.
/// GNU's crossprod/tcrossprod dimnames exactly: the result margins read
/// the source column names for crossprod and row names for tcrossprod,
/// one-argument forms mirroring the same margin twice. Nothing attaches
/// while neither margin carries names.
pub fn crossprod_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    x: ValueId,
    y: Option<ValueId>,
    op: PrimitiveId,
) -> Result<ValueId, RSignal> {
    let margin = if op == CROSSPROD { 1usize } else { 0usize };
    let extract =
        |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> (Option<ValueId>, Option<String>) {
            let Some(dn) = get_attrib(heap, interner, v, "dimnames") else {
                return (None, None);
            };
            let parts_len = match heap.object(dn) {
                Some(RObject::List(parts)) => parts.len(),
                _ => return (None, None),
            };
            // Only 2-D matrices contribute their column/row dimnames; a 1-D array
            // in crossprod(a) becomes (n x 1) whose column margin (1) is absent,
            // while in tcrossprod(a) margin 0 is its sole dimension.
            if margin >= parts_len {
                return (None, None);
            }
            let el = match heap.object(dn) {
                Some(RObject::List(parts)) => {
                    let c = parts[margin];
                    if c != ValueId::NIL && !matches!(heap.object(c), Some(RObject::Nil)) {
                        Some(c)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let nm = get_attrib(heap, interner, dn, "names").and_then(|ns| match heap.object(ns) {
                Some(RObject::String(vals)) => vals
                    .get(margin)
                    .map(|s| interner.string_text(*s).to_string())
                    .filter(|s| !s.is_empty()),
                _ => None,
            });
            (el, nm)
        };
    let (m1, n1) = extract(heap, interner, x);
    let (m2, n2) = extract(heap, interner, y.unwrap_or(x));
    if m1.is_none() && m2.is_none() && n1.is_none() && n2.is_none() {
        return Ok(result);
    }
    let e1 = m1.unwrap_or(ValueId::NIL);
    let e2 = m2.unwrap_or(ValueId::NIL);
    let mut dn = heap.alloc(RObject::List(vec![e1, e2]));
    if n1.is_some() || n2.is_some() {
        let dn_names = heap.alloc(RObject::String(vec![
            interner.intern_string(n1.as_deref().unwrap_or("")),
            interner.intern_string(n2.as_deref().unwrap_or("")),
        ]));
        dn = copy_with_attrib(heap, interner, dn, "names", dn_names).map_err(RSignal::from)?;
    }
    copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)
}

pub fn matrix_ops_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let dims_of = |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> Option<(usize, usize)> {
        get_attrib(heap, interner, v, "dim").and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            Some(RObject::Real(d)) if d.len() == 2 => Some((d[0] as usize, d[1] as usize)),
            _ => None,
        })
    };
    let reals_of = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(vals)) => vals.clone(),
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
                .iter()
                .map(|&x| {
                    if x == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        x as f64
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    };

    if op == MAXCOL {
        let operands = eval_args_up_to(heap, interner, args, caller_env, 2)?;
        if operands.is_empty() {
            return Err(EvalError::TypeError("max.col requires a matrix").into());
        }
        let (nr, nc) = dims_of(heap, interner, operands[0])
            .ok_or(EvalError::TypeError("max.col requires a matrix"))?;
        let vals = reals_of(heap, operands[0]);
        let ties_last = operands
            .get(1)
            .and_then(|v| string_operand(heap, interner, *v))
            .map(|s| s == "last")
            .unwrap_or(false);
        let mut out = Vec::with_capacity(nr);
        for row in 0..nr {
            let mut best: Option<(f64, usize)> = None;
            let mut has_na = false;
            for col in 0..nc {
                let v = vals[col * nr + row];
                if v.is_nan() {
                    has_na = true;
                    break;
                }
                let better = match best {
                    None => true,
                    Some((bv, _)) if v > bv => true,
                    Some((bv, _)) if v == bv && ties_last => true,
                    _ => false,
                };
                if better {
                    best = Some((v, col));
                }
            }
            out.push(if has_na {
                r_core::object::NA_INTEGER
            } else {
                best.map(|(_, c)| (c + 1) as i32)
                    .unwrap_or(r_core::object::NA_INTEGER)
            });
        }
        return Ok(heap.alloc(RObject::Integer(out)));
    }

    let operands = eval_matrix_operands(heap, interner, args, caller_env)?;
    let min_nargs = if op == MATRIX_MULT { 2 } else { 1 };
    if operands.len() < min_nargs {
        let generic = match op {
            MATRIX_MULT => "%*%",
            CROSSPROD => "crossprod",
            TCROSSPROD => "tcrossprod",
            _ => "matrixOps",
        };
        let count = operands.len();
        return Err(EvalError::Condition(format!(
            "{} argument{} passed to '{}' which requires at least {}",
            count,
            if count == 1 { "" } else { "s" },
            generic,
            min_nargs
        ))
        .into());
    }

    // GNU do_matprod is a member of the matrixOps group: with a classed
    // operand it dispatches `%*%.class`/`matrixOps.class` before the numeric
    // fallback, crossprod and tcrossprod sharing the same lattice. The
    // already-evaluated operands ride the method promises exactly as
    // DispatchGroup's PRVALUE reuse arranges.
    if let Some(value) =
        dispatch::group_method(heap, interner, "matrixOps", op, args, caller_env, &operands)?
    {
        return Ok(value);
    }
    if operands.len() > 2 {
        let generic = match op {
            MATRIX_MULT => "%*%",
            CROSSPROD => "crossprod",
            TCROSSPROD => "tcrossprod",
            _ => "matrixOps",
        };
        signal_warning(
            heap,
            interner,
            &format!("more than 2 arguments passed to default method of '{generic}'"),
            caller_env,
        )?;
    }

    if op == MATRIX_MULT {
        // GNU's vector promotion exactly: two dimensionless operands are
        // row-by-column and must have the same length. Against a matrix a
        // dimensionless operand takes whichever orientation is conformable,
        // trying the ordinary row/column reading before the transposed one.
        let d1 = dims_of(heap, interner, operands[0]);
        let d2 = dims_of(heap, interner, operands[1]);
        let n1 = vector_length(heap, operands[0]).ok_or(EvalError::TypeError(
            "matrix multiplication requires matrices",
        ))?;
        let n2 = vector_length(heap, operands[1]).ok_or(EvalError::TypeError(
            "matrix multiplication requires matrices",
        ))?;
        let ((ar, ac), (br, bc)) = match (d1, d2) {
            (Some(a), Some(b)) => (a, b),
            (None, None) => {
                if n1 == 1 && n2 != 1 {
                    ((1, 1), (1, n2))
                } else {
                    ((1, n1), (n2, 1))
                }
            }
            (None, Some((braw, bcaw))) => {
                if n1 == braw {
                    ((1, n1), (braw, bcaw))
                } else if braw == 1 {
                    ((n1, 1), (braw, bcaw))
                } else {
                    ((1, n1), (braw, bcaw))
                }
            }
            (Some((araw, acaw)), None) => {
                if n2 == acaw {
                    ((araw, acaw), (n2, 1))
                } else if acaw == 1 {
                    ((araw, acaw), (1, n2))
                } else {
                    ((araw, acaw), (n2, 1))
                }
            }
        };
        if ac != br {
            return Err(EvalError::TypeError("non-conformable arguments").into());
        }
        let attach_matmul_dimnames = |heap: &mut Heap,
                                      interner: &mut SymbolInterner,
                                      shaped: ValueId,
                                      lhs: ValueId,
                                      rhs: ValueId,
                                      d1_some: bool,
                                      d2_some: bool|
         -> EvalResult {
            let extract_margin = |heap: &Heap,
                                  interner: &SymbolInterner,
                                  v: ValueId,
                                  margin: usize|
             -> (Option<ValueId>, Option<String>) {
                let Some(dn) = get_attrib(heap, interner, v, "dimnames") else {
                    return (None, None);
                };
                let el = match heap.object(dn) {
                    Some(RObject::List(parts)) => {
                        let c = parts.get(margin).copied().unwrap_or(ValueId::NIL);
                        if c != ValueId::NIL && !matches!(heap.object(c), Some(RObject::Nil)) {
                            Some(c)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let nm =
                    get_attrib(heap, interner, dn, "names").and_then(|ns| match heap.object(ns) {
                        Some(RObject::String(vals)) => vals
                            .get(margin)
                            .map(|s| interner.string_text(*s).to_string())
                            .filter(|s| !s.is_empty()),
                        _ => None,
                    });
                (el, nm)
            };
            let (rn, r_dn_name) = if d1_some {
                extract_margin(heap, interner, lhs, 0)
            } else if ar == n1 && ac == 1 {
                // 1-D array promoted to column vector contributes its dimname to rows.
                extract_margin(heap, interner, lhs, 0)
            } else {
                (None, None)
            };
            let (cn, c_dn_name) = if d2_some {
                extract_margin(heap, interner, rhs, 1)
            } else if br == 1 && bc == n2 {
                // 1-D array promoted to row vector contributes its dimname to cols.
                extract_margin(heap, interner, rhs, 0)
            } else {
                (None, None)
            };
            if rn.is_none() && cn.is_none() && r_dn_name.is_none() && c_dn_name.is_none() {
                return Ok(shaped);
            }
            let mut dn = heap.alloc(RObject::List(vec![
                rn.unwrap_or(ValueId::NIL),
                cn.unwrap_or(ValueId::NIL),
            ]));
            if r_dn_name.is_some() || c_dn_name.is_some() {
                let dn_names = heap.alloc(RObject::String(vec![
                    interner.intern_string(r_dn_name.as_deref().unwrap_or("")),
                    interner.intern_string(c_dn_name.as_deref().unwrap_or("")),
                ]));
                dn = copy_with_attrib(heap, interner, dn, "names", dn_names)
                    .map_err(RSignal::from)?;
            }
            copy_with_attrib(heap, interner, shaped, "dimnames", dn).map_err(RSignal::from)
        };
        // GNU's complex domain exactly: either operand complex lifts the
        // whole product into complex arithmetic, real parts reading zero
        // for real operands exactly as the widening lattice arranges.
        let any_complex = matches!(heap.object(operands[0]), Some(RObject::Complex(_)))
            || matches!(heap.object(operands[1]), Some(RObject::Complex(_)));
        if any_complex {
            let cplx_of = |heap: &Heap, v: ValueId| -> Vec<(f64, f64)> {
                match heap.object(v) {
                    Some(RObject::Complex(vals)) => vals.iter().map(|c| (c.r, c.i)).collect(),
                    _ => reals_of(heap, v).iter().map(|r| (*r, 0.0)).collect(),
                }
            };
            let a = cplx_of(heap, operands[0]);
            let b = cplx_of(heap, operands[1]);
            let mut out: Vec<r_core::object::RComplex> = Vec::with_capacity(ar * bc);
            for j in 0..bc {
                for i in 0..ar {
                    let mut sr = 0.0;
                    let mut si = 0.0;
                    for k in 0..ac {
                        let (ar_, ai_) = a[k * ar + i];
                        let (br_, bi_) = b[j * br + k];
                        sr += ar_ * br_ - ai_ * bi_;
                        si += ar_ * bi_ + ai_ * br_;
                    }
                    out.push(r_core::object::RComplex { r: sr, i: si });
                }
            }
            let result = heap.alloc(RObject::Complex(out));
            let dim_vec = heap.alloc(RObject::Integer(vec![ar as i32, bc as i32]));
            let shaped =
                copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
            return attach_matmul_dimnames(
                heap,
                interner,
                shaped,
                operands[0],
                operands[1],
                d1.is_some(),
                d2.is_some(),
            );
        }
        let a = reals_of(heap, operands[0]);
        let b = reals_of(heap, operands[1]);
        let mut out = vec![0.0f64; ar * bc];
        for i in 0..ar {
            for j in 0..bc {
                let mut sum = 0.0;
                for k in 0..ac {
                    sum = r_stats::blas_madd(a[k * ar + i], b[j * br + k], sum);
                }
                out[j * ar + i] = sum;
            }
        }
        let result = heap.alloc(RObject::Real(out));
        let dim_vec = heap.alloc(RObject::Integer(vec![ar as i32, bc as i32]));
        let shaped =
            copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
        return attach_matmul_dimnames(
            heap,
            interner,
            shaped,
            operands[0],
            operands[1],
            d1.is_some(),
            d2.is_some(),
        );
    }

    // crossprod(x) = t(x) %*% x ; tcrossprod(x) = x %*% t(x)
    // GNU's two-argument forms exactly: crossprod(x, y) is t(x) %*% y and
    // tcrossprod(x, y) is x %*% t(y) — the transpose folding into the
    // indexing rather than materializing.
    if operands.len() >= 2 {
        let pair = operands[..2].to_vec();
        if pair[1] != ValueId::NIL {
            let xa = reals_of(heap, pair[0]);
            let xb = reals_of(heap, pair[1]);
            // GNU's coherence-driven promotion exactly: dimensionless
            // operands coerce to the orientation answering a conformable
            // product — the column vector first, the row vector when the
            // column reading cannot multiply.
            let len_of = |heap: &Heap, v: ValueId| vector_length(heap, v).unwrap_or(0);
            let raw_dims = |heap: &Heap,
                            interner: &SymbolInterner,
                            v: ValueId|
             -> Option<(usize, usize)> { dims_of(heap, interner, v) };
            let n1 = len_of(heap, pair[0]);
            let n2 = len_of(heap, pair[1]);
            let mut da = raw_dims(heap, interner, pair[0]).unwrap_or((n1, 1));
            let mut db = raw_dims(heap, interner, pair[1]).unwrap_or((n2, 1));
            let conform = |da: (usize, usize), db: (usize, usize)| {
                if op == CROSSPROD {
                    da.0 == db.0
                } else {
                    da.1 == db.1
                }
            };
            if !conform(da, db) && raw_dims(heap, interner, pair[0]).is_none() {
                let alt = (1, n1);
                if conform(alt, db) {
                    da = alt;
                }
            }
            if !conform(da, db) && raw_dims(heap, interner, pair[1]).is_none() {
                let alt = (1, n2);
                if conform(da, alt) {
                    db = alt;
                }
            }
            let (ar, ac) = da;
            let (br, bc) = db;
            // crossprod: inner index rows of x vs rows of y — ar == br.
            // tcrossprod: inner index cols of x vs cols of y — ac == bc.
            let (inner, out_r, out_c) = if op == CROSSPROD {
                if ar != br {
                    return Err(EvalError::TypeError("non-conformable arguments").into());
                }
                (ar, ac, bc)
            } else {
                if ac != bc {
                    return Err(EvalError::TypeError("non-conformable arguments").into());
                }
                (ac, ar, br)
            };
            // GNU's complex domain exactly: either operand complex lifts
            // the whole product, crossprod in R being the plain transpose
            // product without conjugation.
            let any_complex = matches!(heap.object(pair[0]), Some(RObject::Complex(_)))
                || matches!(heap.object(pair[1]), Some(RObject::Complex(_)));
            if any_complex {
                let cxa: Vec<(f64, f64)> = match heap.object(pair[0]) {
                    Some(RObject::Complex(vals)) => vals.iter().map(|c| (c.r, c.i)).collect(),
                    _ => xa.iter().map(|r| (*r, 0.0)).collect(),
                };
                let cxb: Vec<(f64, f64)> = match heap.object(pair[1]) {
                    Some(RObject::Complex(vals)) => vals.iter().map(|c| (c.r, c.i)).collect(),
                    _ => xb.iter().map(|r| (*r, 0.0)).collect(),
                };
                let mut out: Vec<r_core::object::RComplex> = Vec::with_capacity(out_r * out_c);
                for j in 0..out_c {
                    for i in 0..out_r {
                        let mut sr = 0.0;
                        let mut si = 0.0;
                        for k in 0..inner {
                            let (ar_, ai_) = if op == CROSSPROD {
                                cxa[i * ar + k]
                            } else {
                                cxa[k * ar + i]
                            };
                            let (br_, bi_) = if op == CROSSPROD {
                                cxb[j * br + k]
                            } else {
                                cxb[k * br + j]
                            };
                            sr += ar_ * br_ - ai_ * bi_;
                            si += ar_ * bi_ + ai_ * br_;
                        }
                        out.push(r_core::object::RComplex { r: sr, i: si });
                    }
                }
                let result = heap.alloc(RObject::Complex(out));
                let dim_vec = heap.alloc(RObject::Integer(vec![out_r as i32, out_c as i32]));
                let shaped = copy_with_attrib(heap, interner, result, "dim", dim_vec)
                    .map_err(RSignal::from)?;
                return crossprod_dimnames(heap, interner, shaped, pair[0], Some(pair[1]), op);
            }
            let mut out = vec![0.0f64; out_r * out_c];
            for i in 0..out_r {
                for j in 0..out_c {
                    let mut sum = 0.0;
                    for k in 0..inner {
                        let av = if op == CROSSPROD {
                            xa[i * ar + k]
                        } else {
                            xa[k * ar + i]
                        };
                        let bv = if op == CROSSPROD {
                            xb[j * br + k]
                        } else {
                            xb[k * br + j]
                        };
                        sum = r_stats::blas_madd(av, bv, sum);
                    }
                    out[j * out_r + i] = sum;
                }
            }
            let result = heap.alloc(RObject::Real(out));
            let dim_vec = heap.alloc(RObject::Integer(vec![out_r as i32, out_c as i32]));
            let shaped =
                copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
            return crossprod_dimnames(heap, interner, shaped, pair[0], Some(pair[1]), op);
        }
    }
    let operands = [operands[0]];
    // GNU's vector promotion exactly: dimensionless input reads as the
    // n×1 column vector — crossprod answering the 1×1 sum of squares,
    // tcrossprod the n×n outer product.
    let (nr, nc) = match dims_of(heap, interner, operands[0]) {
        Some(d) => d,
        None => {
            let n = vector_length(heap, operands[0])
                .ok_or(EvalError::TypeError("crossprod requires a matrix"))?;
            (n, 1)
        }
    };
    // GNU's complex domain exactly: complex input lifts the single-argument
    // product into complex arithmetic, no conjugation exactly as the
    // two-argument path arranges.
    if let Some(RObject::Complex(cvals)) = heap.object(operands[0]) {
        let cvals: Vec<(f64, f64)> = cvals.iter().map(|c| (c.r, c.i)).collect();
        let (out_dim, count) = if op == CROSSPROD { (nc, nr) } else { (nr, nc) };
        let mut out: Vec<r_core::object::RComplex> = Vec::with_capacity(out_dim * out_dim);
        for j in 0..out_dim {
            for i in 0..out_dim {
                let mut sr = 0.0;
                let mut si = 0.0;
                for k in 0..count {
                    let (ar_, ai_) = if op == CROSSPROD {
                        cvals[i * nr + k]
                    } else {
                        cvals[k * nr + i]
                    };
                    let (br_, bi_) = if op == CROSSPROD {
                        cvals[j * nr + k]
                    } else {
                        cvals[k * nr + j]
                    };
                    sr += ar_ * br_ - ai_ * bi_;
                    si += ar_ * bi_ + ai_ * br_;
                }
                out.push(r_core::object::RComplex { r: sr, i: si });
            }
        }
        let result = heap.alloc(RObject::Complex(out));
        let dim_vec = heap.alloc(RObject::Integer(vec![out_dim as i32, out_dim as i32]));
        let shaped =
            copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
        return crossprod_dimnames(heap, interner, shaped, operands[0], None, op);
    }
    let vals = reals_of(heap, operands[0]);
    let (out_dim, result_vals): (usize, Vec<f64>) = if op == CROSSPROD {
        let mut out = vec![0.0f64; nc * nc];
        for i in 0..nc {
            for j in 0..nc {
                let mut sum = 0.0;
                for k in 0..nr {
                    sum = r_stats::blas_madd(vals[i * nr + k], vals[j * nr + k], sum);
                }
                out[j * nc + i] = sum;
            }
        }
        (nc, out)
    } else {
        let mut out = vec![0.0f64; nr * nr];
        for i in 0..nr {
            for j in 0..nr {
                let mut sum = 0.0;
                for k in 0..nc {
                    sum = r_stats::blas_madd(vals[k * nr + i], vals[k * nr + j], sum);
                }
                out[j * nr + i] = sum;
            }
        }
        (nr, out)
    };
    let result = heap.alloc(RObject::Real(result_vals));
    let dim_vec = heap.alloc(RObject::Integer(vec![out_dim as i32, out_dim as i32]));
    let shaped = copy_with_attrib(heap, interner, result, "dim", dim_vec).map_err(RSignal::from)?;
    crossprod_dimnames(heap, interner, shaped, operands[0], None, op)
}

/// Extract one margin slice from a column-major matrix exactly as GNU's
/// apply indexing — margin 1 row idx strides by nrow, margin 2 column
/// idx is contiguous.
pub fn extract_matrix_margin(
    heap: &mut Heap,
    interner: &SymbolInterner,
    matrix: ValueId,
    margin: usize,
    idx: usize,
    nrow: usize,
    ncol: usize,
) -> EvalResult {
    let _ = interner;
    macro_rules! slice_of {
        ($v:expr, $ty:ty) => {{
            let indices: Vec<usize> = if margin == 1 {
                (0..ncol).map(|c| c * nrow + idx).collect()
            } else {
                (0..nrow).map(|r| idx * nrow + r).collect()
            };
            let out: Vec<$ty> = indices.iter().filter_map(|i| $v.get(*i).copied()).collect();
            out
        }};
    }
    match heap.object(matrix) {
        Some(RObject::Integer(v)) => {
            let out = slice_of!(v, i32);
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(RObject::Real(v)) => {
            let out = slice_of!(v, f64);
            Ok(heap.alloc(RObject::Real(out)))
        }
        Some(RObject::Logical(v)) => {
            let out = slice_of!(v, i32);
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(RObject::String(v)) => {
            let out = slice_of!(v, r_core::intern::InternedStr);
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::Complex(v)) => {
            let out = slice_of!(v, r_core::object::RComplex);
            Ok(heap.alloc(RObject::Complex(out)))
        }
        _ => Err(EvalError::TypeError("apply requires a vector").into()),
    }
}

/// The margin-summary kernel: col variants sum the leading `dims_count`
/// dimensions keeping the trailing subspace; row variants keep the
/// leading subspace summing the rest. NA poisoning exactly as GNU —
/// na.rm drops missing terms from both sum and count.
#[allow(clippy::too_many_arguments)] // kernel signature mirrors GNU's margin summary shape
pub fn margin_summary_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    x_dims: &[usize],
    is_col: bool,
    is_mean: bool,
    dims_count: usize,
    na_rm: bool,
) -> EvalResult {
    let n = x_dims.len();
    // Kept dimensions: trailing for col, leading for row.
    let (kept_indices, summed_indices): (Vec<usize>, Vec<usize>) = if is_col {
        ((dims_count..n).collect(), (0..dims_count).collect())
    } else {
        ((0..dims_count).collect(), (dims_count..n).collect())
    };
    let kept_dims: Vec<usize> = kept_indices.iter().map(|d| x_dims[*d]).collect();
    let summed_dims: Vec<usize> = summed_indices.iter().map(|d| x_dims[*d]).collect();
    let kept_len: usize = kept_dims.iter().product();
    let summed_len: usize = summed_dims.iter().product();
    let mut in_strides = vec![1usize; n];
    for k in 1..n {
        in_strides[k] = in_strides[k - 1] * x_dims[k - 1];
    }
    let values = reals_of_value(heap, x).map_err(RSignal::from)?;
    let mut out = vec![0.0f64; kept_len];
    let mut poisoned = vec![false; kept_len];
    use r_core::support::extended::{Extended, USE_EXTENDED};
    for kept_pos in 0..kept_len {
        // Kept coordinate tuple column-major over kept dims in INDEX ORDER.
        let mut coords = vec![0usize; n];
        let mut rem = kept_pos;
        for (seq, d) in kept_indices.iter().enumerate() {
            let size = kept_dims[seq];
            coords[*d] = rem % size.max(1);
            rem /= size.max(1);
        }
        let mut sum = 0.0f64;
        let mut wide = Extended::default();
        let mut count = 0usize;
        for sum_pos in 0..summed_len {
            let mut sub = sum_pos;
            let mut coord = coords.clone();
            for (seq, d) in summed_indices.iter().enumerate() {
                let size = summed_dims[seq];
                coord[*d] = sub % size.max(1);
                sub /= size.max(1);
            }
            let mut linear = 0usize;
            for k in 0..n {
                linear += coord[k] * in_strides[k];
            }
            let v = values.get(linear).copied().unwrap_or(f64::NAN);
            if v.is_nan() {
                if na_rm {
                    continue;
                }
                poisoned[kept_pos] = true;
            } else {
                if USE_EXTENDED && v.is_finite() {
                    wide.add_finite(v);
                } else {
                    sum += v;
                }
                count += 1;
            }
        }
        out[kept_pos] = if USE_EXTENDED && sum == 0.0 {
            if is_mean {
                wide.mean(count)
            } else {
                wide.to_f64(false)
            }
        } else if is_mean {
            sum / count as f64
        } else {
            sum
        };
    }
    for (pos, poison) in poisoned.iter().enumerate() {
        if *poison {
            out[pos] = f64::from_bits(r_core::object::NA_REAL_BITS);
        }
    }
    let result = heap.alloc(RObject::Real(out));
    // GNU's vector collapse exactly — a single kept dimension sheds the
    // dim attribute entirely, the plain vector carrying that dimension's
    // labels as names exactly as colSums of a matrix arranges.
    if kept_dims.len() == 1 {
        if let Some(dn) = get_attrib(heap, interner, x, "dimnames")
            && let Some(RObject::List(entries)) = heap.object(dn).cloned()
            && let Some(&first_kept) = kept_indices.first()
            && let Some(&labels) = entries.get(first_kept)
            && labels != ValueId::NIL
        {
            return copy_with_attrib(heap, interner, result, "names", labels)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    let dim_obj = heap.alloc(RObject::Integer(
        kept_dims.iter().map(|d| *d as i32).collect(),
    ));
    let result = copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)?;
    // Dimnames of the kept dimensions ride exactly as GNU — the list
    // subset in kept order.
    if let Some(dn) = get_attrib(heap, interner, x, "dimnames")
        && let Some(RObject::List(entries)) = heap.object(dn).cloned()
    {
        let kept_entries: Vec<ValueId> = kept_indices
            .iter()
            .filter_map(|d| entries.get(*d).copied())
            .collect();
        if kept_entries.len() == kept_indices.len() {
            let dn_obj = heap.alloc(RObject::List(kept_entries));
            return copy_with_attrib(heap, interner, result, "dimnames", dn_obj)
                .map_err(RSignal::from);
        }
    }
    Ok(result)
}

pub(super) fn nrow_or_length_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's capital shape helpers: a dim-attributed object reads
    // its dimensions, everything else is a column vector — length
    // rows, one column — and NULL measures zero exactly.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let dims: Option<Vec<i32>> =
        get_attrib(heap, interner, operands[0], "dim").and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) => Some(d.clone()),
            Some(RObject::Real(d)) => Some(d.iter().map(|x| *x as i32).collect()),
            _ => None,
        });
    let is_null =
        operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil));
    // data.frame columns measure the frame exactly as dim.data.frame
    // — rows from the first column, columns the frame width.
    let is_df = get_attrib(heap, interner, operands[0], "class")
        .and_then(|id2| match heap.object(id2) {
            Some(RObject::String(vals)) => Some(
                vals.iter()
                    .any(|v| interner.string_text(*v) == "data.frame"),
            ),
            _ => None,
        })
        .unwrap_or(false);
    let value = if is_null {
        0
    } else if let Some(d) = dims {
        if id == NROW_FN {
            d.first().copied().unwrap_or(0)
        } else {
            d.get(1).copied().unwrap_or(1)
        }
    } else if is_df {
        if let Some(RObject::List(cols)) = heap.object(operands[0]) {
            if id == NROW_FN {
                // GNU's dim.data.frame lattice exactly — the row measure
                // reads the row.names information, never a column, so a
                // zero-column frame still answers its row count. The
                // compact c(NA, -n) encoding carries the count in the
                // second element exactly as row.names arranges.
                let row_names = get_attrib(heap, interner, operands[0], "row.names");
                row_names
                    .and_then(|rn| match heap.object(rn) {
                        Some(RObject::Integer(vals))
                            if vals.len() == 2 && vals[0] == r_core::object::NA_INTEGER =>
                        {
                            Some(vals[1].unsigned_abs() as i32)
                        }
                        Some(RObject::Integer(vals)) => Some(vals.len() as i32),
                        Some(RObject::String(vals)) => Some(vals.len() as i32),
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        cols.first()
                            .and_then(|c| vector_length(heap, *c))
                            .unwrap_or(0) as i32
                    })
            } else {
                cols.len() as i32
            }
        } else {
            0
        }
    } else if id == NROW_FN {
        vector_length(heap, operands[0]).unwrap_or(0) as i32
    } else {
        1
    };
    Ok(heap.alloc(RObject::Integer(vec![value])))
}

pub(super) fn aperm_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal aperm contract exactly: the closure supplies
    // (a, perm, resize) positionally. perm=NULL reverses the
    // dimensions, numeric permutations coerce to integer, and
    // character permutations match names(dimnames(a)).
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let input = operands[0];
    let dim_attr = get_attrib(heap, interner, input, "dim");
    let dims: Vec<usize> = match dim_attr {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let n = dims.len();
    if n == 0 {
        return Err(
            EvalError::Condition("invalid first argument, must be an array".to_string()).into(),
        );
    }
    let perm_value = operands[1];
    let perm_len = vector_length(heap, perm_value).unwrap_or(0);
    let mut perm: Vec<usize> = Vec::with_capacity(n);
    if perm_len == 0 {
        perm.extend((1..=n).rev());
    } else {
        if perm_len != n {
            return Err(EvalError::Condition(format!(
                "'perm' is of wrong length {} (!= {})",
                perm_len, n
            ))
            .into());
        }
        if matches!(heap.object(perm_value), Some(RObject::String(_))) {
            let Some(dn) = get_attrib(heap, interner, input, "dimnames") else {
                return Err(
                    EvalError::Condition("'a' does not have named dimnames".to_string()).into(),
                );
            };
            let Some(dn_names) = get_attrib(heap, interner, dn, "names") else {
                return Err(
                    EvalError::Condition("'a' does not have named dimnames".to_string()).into(),
                );
            };
            let dim_names = string_vec(heap, interner, dn_names);
            if dim_names.len() < n {
                return Err(
                    EvalError::Condition("'a' does not have named dimnames".to_string()).into(),
                );
            }
            let wanted = string_vec(heap, interner, perm_value);
            for (i, name) in wanted.iter().take(n).enumerate() {
                match dim_names.iter().take(n).position(|d| d == name) {
                    Some(pos) => perm.push(pos + 1),
                    None => {
                        return Err(EvalError::Condition(format!(
                            "'perm[{}]' does not match a dimension name",
                            i + 1
                        ))
                        .into());
                    }
                }
            }
        } else {
            let raw: Vec<i32> = match heap.object(perm_value) {
                Some(RObject::Integer(v)) => v.clone(),
                Some(RObject::Logical(v)) => v.clone(),
                Some(RObject::Real(v)) => v
                    .iter()
                    .map(|x| {
                        if x.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            *x as i32
                        }
                    })
                    .collect(),
                _ => vec![r_core::object::NA_INTEGER; n],
            };
            for v in raw.iter().take(n) {
                if *v == r_core::object::NA_INTEGER || *v < 1 || *v as usize > n {
                    return Err(
                        EvalError::Condition("value out of range in 'perm'".to_string()).into(),
                    );
                }
                perm.push(*v as usize);
            }
        }
    }
    let mut seen = vec![0usize; n];
    for p in &perm {
        seen[*p - 1] += 1;
    }
    if seen.contains(&0) {
        return Err(EvalError::Condition("invalid 'perm' argument".to_string()).into());
    }
    let resize = match heap.object(operands[2]) {
        Some(RObject::Logical(v)) => match v.first() {
            Some(1) => true,
            Some(0) => false,
            _ => {
                return Err(
                    EvalError::Condition("'resize' must be TRUE or FALSE".to_string()).into(),
                );
            }
        },
        Some(RObject::Integer(v)) => match v.first() {
            Some(0) => false,
            Some(x) if *x != r_core::object::NA_INTEGER => true,
            _ => {
                return Err(
                    EvalError::Condition("'resize' must be TRUE or FALSE".to_string()).into(),
                );
            }
        },
        Some(RObject::Real(v)) => match v.first() {
            Some(x) if x.is_nan() => {
                return Err(
                    EvalError::Condition("'resize' must be TRUE or FALSE".to_string()).into(),
                );
            }
            Some(x) => *x != 0.0,
            _ => {
                return Err(
                    EvalError::Condition("'resize' must be TRUE or FALSE".to_string()).into(),
                );
            }
        },
        _ => {
            return Err(EvalError::Condition("'resize' must be TRUE or FALSE".to_string()).into());
        }
    };
    aperm_impl(heap, interner, input, &dims, &perm, resize)
}

pub(super) fn addmargins_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Sum margins appended over the requested margins (default 1:2 for
    // matrices), attaching "Sum" labels on every extended margin exactly as
    // GNU's stats::addmargins.
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["A", "margin", "FUN", "quiet"],
    )?;
    let a = bound[0].ok_or(EvalError::TypeError("addmargins requires a matrix"))?;
    let dims: Vec<usize> = match get_attrib(heap, interner, a, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if dims.len() != 2 {
        return Err(EvalError::TypeError("addmargins requires a matrix").into());
    }
    let margins: Vec<usize> = match bound[1] {
        Some(m) => match heap.object(m) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => vec![1, 2],
        },
        None => vec![1, 2],
    };
    let add_row = margins.contains(&1);
    let add_col = margins.contains(&2);
    let values = reals_of_value(heap, a).map_err(RSignal::from)?;
    let (nrow, ncol) = (dims[0], dims[1]);
    let out_nr = nrow + usize::from(add_row);
    let out_nc = ncol + usize::from(add_col);
    let mut out = vec![0.0f64; out_nr * out_nc];
    let at = |r: usize, c: usize| c * nrow + r;
    let out_at = |r: usize, c: usize| c * out_nr + r;
    for c in 0..ncol {
        for r in 0..nrow {
            let v = values.get(at(r, c)).copied().unwrap_or(0.0);
            out[out_at(r, c)] = v;
            if add_col {
                out[out_at(r, ncol)] += v;
            }
            if add_row {
                out[out_at(nrow, c)] += v;
            }
            if add_row && add_col {
                out[out_at(nrow, ncol)] += v;
            }
        }
    }
    let result = heap.alloc(RObject::Real(out));
    let dim_obj = heap.alloc(RObject::Integer(vec![out_nr as i32, out_nc as i32]));
    let shaped = copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)?;
    let existing_dn: (ValueId, ValueId) = match get_attrib(heap, interner, a, "dimnames") {
        Some(dn) => match heap.object(dn) {
            Some(RObject::List(parts)) => (
                parts.first().copied().unwrap_or(ValueId::NIL),
                parts.get(1).copied().unwrap_or(ValueId::NIL),
            ),
            _ => (ValueId::NIL, ValueId::NIL),
        },
        None => (ValueId::NIL, ValueId::NIL),
    };
    let extend_names = |heap: &mut Heap,
                        interner: &mut SymbolInterner,
                        cur: ValueId,
                        base_len: usize,
                        extend: bool|
     -> ValueId {
        if !extend {
            return cur;
        }
        let mut labels: Vec<r_core::intern::InternedStr> =
            if cur != ValueId::NIL && !matches!(heap.object(cur), Some(RObject::Nil)) {
                match heap.object(cur) {
                    Some(RObject::String(s)) => s.clone(),
                    _ => vec![interner.intern_string(""); base_len],
                }
            } else {
                vec![interner.intern_string(""); base_len]
            };
        labels.push(interner.intern_string("Sum"));
        heap.alloc(RObject::String(labels))
    };
    let rn = extend_names(heap, interner, existing_dn.0, nrow, add_row);
    let cn = extend_names(heap, interner, existing_dn.1, ncol, add_col);
    if rn != ValueId::NIL || cn != ValueId::NIL {
        let dn = heap.alloc(RObject::List(vec![rn, cn]));
        return copy_with_attrib(heap, interner, shaped, "dimnames", dn).map_err(RSignal::from);
    }
    Ok(shaped)
}

pub(super) fn asplit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's array splitting: the margin subscripts index the result
    // list-array, each slice the elements fixing those coordinates.
    // Negative margins complement; slices and the result both carry
    // dim attributes exactly as GNU.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let dims: Vec<usize> = match get_attrib(heap, interner, operands[0], "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if dims.is_empty() {
        return Err(EvalError::TypeError("asplit requires a dimensioned object").into());
    }
    let raw_margin: Vec<i32> = match heap.object(operands[1]) {
        Some(RObject::Integer(v)) => v.clone(),
        Some(RObject::Real(v)) => v.iter().map(|x| *x as i32).collect(),
        _ => Vec::new(),
    };
    let n = dims.len();
    let margin: Vec<usize> = if raw_margin.iter().any(|m| *m < 0) {
        let excluded: Vec<usize> = raw_margin.iter().map(|m| (-*m) as usize).collect();
        (1..=n).filter(|d| !excluded.contains(d)).collect()
    } else {
        raw_margin.iter().map(|m| *m as usize).collect()
    };
    asplit_impl(heap, interner, operands[0], &dims, &margin)
}

pub(super) fn colsums_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's margin summaries: colSums/colMeans aggregate the
    // leading `dims` dimensions keeping the trailing subspace;
    // rowSums/rowMeans keep the leading `dims` dimensions
    // aggregating the rest. Dimnames ride the kept dimensions.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let mut x = operands[0];
    // GNU's user-level row/col summary closures coerce data frames
    // through as.matrix before entering the internal array kernel.
    if data_frame_shape(heap, interner, x).is_some() {
        let matrix_args = promise_args(heap, &[x], caller_env);
        x = as_matrix_primitive(heap, interner, matrix_args, caller_env)?;
    }
    let x_dims: Vec<usize> = match get_attrib(heap, interner, x, "dim") {
        Some(d) => match heap.object(d) {
            Some(RObject::Integer(v)) => v.iter().map(|x| *x as usize).collect(),
            Some(RObject::Real(v)) => v.iter().map(|x| *x as usize).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    if x_dims.len() < 2 {
        return Err(EvalError::TypeError("margin summaries require an array").into());
    }
    let mut dims_count = 1usize;
    let mut na_rm = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            match tname.as_str() {
                "dims" => dims_count = first_real(heap, v).unwrap_or(1.0) as usize,
                "na.rm" => na_rm = logical_scalar(heap, v),
                _ => {}
            }
        }
        cursor = next;
    }
    let is_col = id == COLSUMS || id == COLMEANS;
    let is_mean = id == COLMEANS || id == ROWMEANS;
    margin_summary_impl(
        heap, interner, x, &x_dims, is_col, is_mean, dims_count, na_rm,
    )
}

pub(super) fn outer_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // outer(x, y, FUN) exactly as GNU base/R/outer.R:
    //   X <- as.array(X); Y <- as.array(Y)
    //   FUN "*" special-cases to the matrix product as.vector(X)
    //   %*% t(as.vector(Y)) — multiplication always lifting to
    //   real exactly as %*% arranges; every other FUN evaluates
    //   ONCE over rep(X, each=nY) and rep(Y, times=nX), never
    //   pair-by-pair. dims concatenate c(dX, dY); dimnames
    //   concatenate the inputs' dimnames lists when either
    //   carries any, NULL-padding the absent side.
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    if operands.len() < 2 {
        return Err(EvalError::TypeError("outer requires x and y").into());
    }
    let xv = operands[0];
    let yv = operands[1];
    let xlen = vector_length(heap, xv).unwrap_or(0);
    let ylen = vector_length(heap, yv).unwrap_or(0);
    let fun_name = match operands.get(2) {
        Some(f) => match heap.object(*f) {
            Some(RObject::String(vals)) => {
                vals.first().map(|s| interner.string_text(*s).to_string())
            }
            _ => None,
        },
        None => Some("*".to_string()),
    };
    // dim inputs: bare vectors read as their length exactly as
    // as.array arranges the one-dimensional dim vector.
    let dim_vec_of = |heap: &Heap, interner: &SymbolInterner, v: ValueId, len: usize| -> Vec<i32> {
        match get_attrib(heap, interner, v, "dim") {
            Some(d) => match heap.object(d) {
                Some(RObject::Integer(vals)) => vals.clone(),
                Some(RObject::Real(vals)) => vals.iter().map(|x| *x as i32).collect(),
                _ => vec![len as i32],
            },
            None => vec![len as i32],
        }
    };
    let dx = dim_vec_of(heap, interner, xv, xlen);
    let dy = dim_vec_of(heap, interner, yv, ylen);

    let unified = if fun_name.as_deref() == Some("*") {
        // The matrix-product fast path: numeric lifting exactly
        // as %*% — integer inputs multiply in floating point.
        let xs = reals_of_value(heap, xv).map_err(RSignal::from)?;
        let ys = reals_of_value(heap, yv).map_err(RSignal::from)?;
        let mut vals: Vec<f64> = Vec::with_capacity(xlen * ylen);
        for y in ys.iter().take(ylen) {
            for x in xs.iter().take(xlen) {
                vals.push(*x * *y);
            }
        }
        heap.alloc(RObject::Real(vals))
    } else {
        // GNU forwards the trailing arguments into the single
        // FUN call exactly as ordinary call evaluation arranges.
        let mut tail: Vec<(ValueId, ValueId)> = Vec::new();
        let mut tcursor = args;
        for skip in 0..1000usize {
            if tcursor == ValueId::NIL {
                break;
            }
            let (car, tag, next) = match heap.object(tcursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            if skip >= 3 {
                tail.push((car, tag));
            }
            tcursor = next;
        }
        // rep(X, each = nY) and rep(Y, times = nX) exactly as
        // GNU's vectorized arrangement — X varies slowest.
        let rep_each = |heap: &mut Heap,
                        interner: &mut SymbolInterner,
                        v: ValueId,
                        each: usize|
         -> Result<ValueId, RSignal> {
            let n = vector_length(heap, v).unwrap_or(0);
            let mut idx: Vec<usize> = Vec::with_capacity(n * each);
            for i in 0..n {
                for _ in 0..each {
                    idx.push(i);
                }
            }
            extract_elements(heap, interner, v, &idx).map_err(RSignal::from)
        };
        let rep_times = |heap: &mut Heap,
                         interner: &mut SymbolInterner,
                         v: ValueId,
                         times: usize|
         -> Result<ValueId, RSignal> {
            let n = vector_length(heap, v).unwrap_or(0);
            let mut idx: Vec<usize> = Vec::with_capacity(n * times);
            for _ in 0..times {
                for i in 0..n {
                    idx.push(i);
                }
            }
            extract_elements(heap, interner, v, &idx).map_err(RSignal::from)
        };
        // GNU's arrangement exactly: X cycles times=nY down the
        // column-major lanes while Y repeats each=nX across —
        // flat position i + (j-1)*nX pairing x[i] with y[j].
        let big_x = rep_times(heap, interner, xv, ylen)?;
        let big_y = rep_each(heap, interner, yv, xlen)?;
        // GNU's match.fun error exactly: a string naming no
        // function reports the mode-qualified lookup failure.
        if let Some(name) = &fun_name {
            // match.fun's get(ENFUN) exactly: evaluate the symbol
            // through ordinary resolution — primitives answer
            // their function cell, closures their binding — and
            // only a non-function result draws GNU's mode error.
            let sym = interner.intern_symbol(name);
            let sym_obj = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            let resolved = eval(heap, interner, sym_obj, caller_env)
                .ok()
                .and_then(|v| force_if_promise(heap, interner, v).ok());
            let is_fun = match resolved {
                Some(v) => matches!(
                    heap.object(v),
                    Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
                ),
                None => false,
            };
            if !is_fun {
                return Err(EvalError::TypeError(Box::leak(
                    format!("object '{name}' of mode 'function' was not found").into_boxed_str(),
                ))
                .into());
            }
        }
        let mut tail_end = ValueId::NIL;
        for (car, tag) in tail.iter().rev() {
            tail_end = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: tail_end,
                tag: *tag,
            });
        }
        let pair = heap.alloc(RObject::Pairlist {
            car: big_y,
            cdr: tail_end,
            tag: ValueId::NIL,
        });
        let chain = heap.alloc(RObject::Pairlist {
            car: big_x,
            cdr: pair,
            tag: ValueId::NIL,
        });
        let applied = match &fun_name {
            Some(name) => {
                let sym = interner.intern_symbol(name);
                let head = heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                });
                heap.alloc(RObject::Language {
                    car: head,
                    cdr: chain,
                    tag: ValueId::NIL,
                })
            }
            None => {
                let fval = operands.get(2).copied().unwrap_or(ValueId::NIL);
                heap.alloc(RObject::Language {
                    car: fval,
                    cdr: chain,
                    tag: ValueId::NIL,
                })
            }
        };
        let result = eval(heap, interner, applied, caller_env)?;
        force_if_promise(heap, interner, result)?
    };
    // dims concatenate c(dX, dY) exactly as GNU's array generalization.
    let mut full_dim: Vec<i32> = dx.clone();
    full_dim.extend(dy.iter().copied());
    let dim = heap.alloc(RObject::Integer(full_dim));
    let with_dim = copy_with_attrib(heap, interner, unified, "dim", dim).map_err(RSignal::from)?;
    // dimnames concatenate the inputs' dimnames-or-names lists
    // exactly as GNU: vector names read as the single margin's
    // dimnames entry, either side absent padding NULL.
    let names_or_dimnames =
        |heap: &Heap, interner: &SymbolInterner, v: ValueId, ndim: usize| -> Option<Vec<ValueId>> {
            if let Some(dn) = get_attrib(heap, interner, v, "dimnames")
                && let Some(RObject::List(parts)) = heap.object(dn).cloned()
            {
                let mut out = parts;
                while out.len() < ndim {
                    out.push(ValueId::NIL);
                }
                return Some(out);
            }
            if ndim == 1 {
                if let Some(nm) = get_attrib(heap, interner, v, "names") {
                    return Some(vec![nm]);
                }
                None
            } else {
                None
            }
        };
    let nx = names_or_dimnames(heap, interner, xv, dx.len());
    let ny = names_or_dimnames(heap, interner, yv, dy.len());
    if nx.is_some() || ny.is_some() {
        let mut entries: Vec<ValueId> = Vec::new();
        match &nx {
            Some(parts) => entries.extend(parts.iter().copied()),
            None => {
                for _ in 0..dx.len() {
                    entries.push(ValueId::NIL);
                }
            }
        }
        match &ny {
            Some(parts) => entries.extend(parts.iter().copied()),
            None => {
                for _ in 0..dy.len() {
                    entries.push(ValueId::NIL);
                }
            }
        }
        let dn = heap.alloc(RObject::List(entries));
        copy_with_attrib(heap, interner, with_dim, "dimnames", dn).map_err(RSignal::from)
    } else {
        Ok(with_dim)
    }
}

pub(super) fn diag_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's diag.R/diag.c lattice exactly — matrix extraction
    // carries the type through the shared vector subset, equal
    // margin names riding along; construction recycles x along
    // the min-dimension diagonal into the input's own type.
    let mut nargs = 0usize;
    let mut scan = args;
    let mut dim_tags = false;
    while let Some((car, cdr, tag)) = r_core::prim::pairlist_parts(heap, scan) {
        let _ = car;
        nargs += 1;
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let t = interner.symbol_name(*name);
            if t == "nrow" || t == "ncol" {
                dim_tags = true;
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        scan = cdr;
    }
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "nrow", "ncol", "names"],
    )?;
    let names_flag = match slots[3] {
        Some(v) => logical_scalar(heap, v),
        None => true,
    };
    if let Some(x) = slots[0] {
        let dims: Vec<i32> = match get_attrib(heap, interner, x, "dim") {
            Some(d) => match heap.object(d) {
                Some(RObject::Integer(v)) => v.clone(),
                Some(RObject::Real(v)) => v.iter().map(|&e| e as i32).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        if dims.len() == 2 {
            // Matrix extraction exactly as diag.R arranges —
            // nrow/ncol specification is an error only when it
            // arrives tagged or the call carries more than two
            // arguments.
            if nargs > 1 && (nargs > 2 || dim_tags) {
                return Err(EvalError::Condition(
                    "'nrow' or 'ncol' cannot be specified when 'x' is a matrix".to_string(),
                )
                .into());
            }
            let nr = dims[0].max(0) as usize;
            let nc = dims[1].max(0) as usize;
            let m = nr.min(nc);
            if m == 0 {
                return Ok(match heap.object(x) {
                    Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(vec![])),
                    Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(vec![])),
                    Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(vec![])),
                    Some(RObject::String(_)) => heap.alloc(RObject::String(vec![])),
                    Some(RObject::Raw(_)) => heap.alloc(RObject::Raw(vec![])),
                    _ => heap.alloc(RObject::Real(vec![])),
                });
            }
            let positions: Vec<f64> = (0..m).map(|i| (1 + i * (nr + 1)) as f64).collect();
            let index = heap.alloc(RObject::Real(positions));
            let mut y = subset_impl(heap, interner, x, index)?;
            if names_flag
                && let Some(dn) = get_attrib(heap, interner, x, "dimnames")
                && let Some(RObject::List(parts)) = heap.object(dn).cloned()
                && parts.len() >= 2
            {
                let margin_names = |part: ValueId| -> Option<Vec<String>> {
                    match heap.object(part) {
                        Some(RObject::String(ss)) if ss.len() >= m => Some(
                            ss.iter()
                                .take(m)
                                .map(|s| interner.string_text(*s).to_string())
                                .collect(),
                        ),
                        _ => None,
                    }
                };
                if let (Some(rows), Some(cols)) = (margin_names(parts[0]), margin_names(parts[1]))
                    && rows == cols
                {
                    let interned: Vec<_> = rows.iter().map(|s| interner.intern_string(s)).collect();
                    let nm = heap.alloc(RObject::String(interned));
                    y = copy_with_attrib(heap, interner, y, "names", nm).map_err(RSignal::from)?;
                }
            }
            return Ok(y);
        }
        if dims.len() > 2 {
            return Err(EvalError::Condition(
                "'x' is an array, but not one-dimensional.".to_string(),
            )
            .into());
        }
    }
    // Construction lattice exactly as diag.R's argument resolution
    // arranges — the bare scalar form answers the identity only
    // for a single supplied argument.
    let x_supplied = slots[0].is_some();
    let mut x_val: f64 = 1.0;
    let mut x_id = slots[0];
    let len = match slots[0] {
        Some(v) => vector_length(heap, v).unwrap_or(0),
        None => 1,
    };
    let n: usize;
    if !x_supplied {
        let Some(nv) = slots[1] else {
            return Err(EvalError::Condition(
                "argument \"nrow\" is missing, with no default".to_string(),
            )
            .into());
        };
        n = parse_diag_dim(heap, nv, "nrow")?;
    } else if len == 1 && nargs == 1 {
        let xv = slots[0].expect("x supplied");
        x_val = first_real(heap, xv).unwrap_or(f64::NAN);
        if !x_val.is_finite() || x_val > i32::MAX as f64 {
            return Err(
                EvalError::Condition("invalid 'nrow' value (too large or NA)".to_string()).into(),
            );
        }
        if x_val < 0.0 {
            return Err(EvalError::Condition("invalid 'nrow' value (< 0)".to_string()).into());
        }
        n = x_val as usize;
        let one = heap.alloc(RObject::Real(vec![1.0]));
        x_id = Some(one);
    } else {
        n = match slots[1] {
            Some(nv) => parse_diag_dim(heap, nv, "nrow")?,
            None => len,
        };
    }
    let nr = n;
    let nc = match slots[2] {
        Some(cv) => parse_diag_dim(heap, cv, "ncol")?,
        None => n,
    };
    let mn = nr.min(nc);
    if mn > 0 && len == 0 {
        return Err(EvalError::Condition("'x' must have positive length".to_string()).into());
    }
    if nr as f64 * nc as f64 > i32::MAX as f64 {
        return Err(EvalError::Condition("too many elements specified".to_string()).into());
    }
    let xid = match x_id {
        Some(v) => v,
        None => heap.alloc(RObject::Real(vec![x_val])),
    };
    let xlen = vector_length(heap, xid).unwrap_or(0).max(1);
    let total = nr * nc;
    let dim_obj = heap.alloc(RObject::Integer(vec![nr as i32, nc as i32]));
    match heap.object(xid).cloned() {
        Some(RObject::Integer(vals)) => {
            heap.check_allocation(total, 4)?;
            let mut out = Vec::new();
            out.try_reserve_exact(total).map_err(|_| {
                RSignal::from(EvalError::Condition("allocation is too large".to_string()))
            })?;
            out.resize(total, 0i32);
            for i in 0..mn {
                out[i * (nr + 1)] = vals[i % xlen];
            }
            let result = heap.alloc(RObject::Integer(out));
            copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
        }
        Some(RObject::Logical(vals)) => {
            heap.check_allocation(total, 4)?;
            let mut out = Vec::new();
            out.try_reserve_exact(total).map_err(|_| {
                RSignal::from(EvalError::Condition("allocation is too large".to_string()))
            })?;
            out.resize(total, 0i32);
            for i in 0..mn {
                out[i * (nr + 1)] = vals[i % xlen];
            }
            let result = heap.alloc(RObject::Logical(out));
            copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
        }
        Some(RObject::Complex(vals)) => {
            heap.check_allocation(total, 16)?;
            let zero = r_core::object::RComplex { r: 0.0, i: 0.0 };
            let mut out = Vec::new();
            out.try_reserve_exact(total).map_err(|_| {
                RSignal::from(EvalError::Condition("allocation is too large".to_string()))
            })?;
            out.resize(total, zero);
            for i in 0..mn {
                out[i * (nr + 1)] = vals[i % xlen];
            }
            let result = heap.alloc(RObject::Complex(out));
            copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
        }
        Some(RObject::String(vals)) => {
            heap.check_allocation(total, 8)?;
            let empty = interner.intern_string("");
            let mut out = Vec::new();
            out.try_reserve_exact(total).map_err(|_| {
                RSignal::from(EvalError::Condition("allocation is too large".to_string()))
            })?;
            out.resize(total, empty);
            for i in 0..mn {
                out[i * (nr + 1)] = vals[i % xlen];
            }
            let result = heap.alloc(RObject::String(out));
            copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
        }
        _ => {
            let vals: Vec<f64> = match heap.object(xid) {
                Some(RObject::Real(v)) => v.clone(),
                Some(RObject::Logical(v)) => v.iter().map(|&e| e as f64).collect(),
                _ => vec![x_val],
            };
            heap.check_allocation(total, 8)?;
            let mut out = Vec::new();
            out.try_reserve_exact(total).map_err(|_| {
                RSignal::from(EvalError::Condition("allocation is too large".to_string()))
            })?;
            out.resize(total, 0.0f64);
            for i in 0..mn {
                out[i * (nr + 1)] = vals[i % xlen];
            }
            let result = heap.alloc(RObject::Real(out));
            copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)
        }
    }
}

pub(super) fn nrow_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let which = if id == NROW { 0 } else { 1 };
    // data.frames carry no dim attribute — the shape reads off the
    // column list: ncol is the column count, nrow the shared column
    // length exactly as GNU.
    let df_shape = data_frame_shape(heap, interner, operands[0]);
    if let Some((nr, nc)) = df_shape {
        let extent = if id == NROW { nr } else { nc };
        return Ok(heap.alloc(RObject::Integer(vec![extent as i32])));
    }
    let extent = match get_attrib(heap, interner, operands[0], "dim") {
        Some(dim) => match heap.object(dim) {
            Some(RObject::Integer(dims)) => dims
                .get(which)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER),
            _ => r_core::object::NA_INTEGER,
        },
        // GNU: nrow(x) is dim(x)[1L] and ncol(x) is dim(x)[2L] — both answer
        // NULL when x has no dim attribute (unlike NROW/NCOL).
        None => return Ok(ValueId::NIL),
    };
    Ok(heap.alloc(RObject::Integer(vec![extent])))
}
