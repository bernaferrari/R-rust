//! Matrix and array builtin handlers (`NROW`/`NCOL`, `nrow`/`ncol`, `aperm`, `asplit`, `diag`).

use super::super::*;

pub(in crate::primitives) fn nrow_or_length_builtin(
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
                // Matching dim.data.frame, derive row count from row.names
                // rather than columns so zero-column frames still report their
                // rows. The compact c(NA, -n) encoding stores the count in the
                // second element.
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

pub(in crate::primitives) fn aperm_builtin(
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

pub(in crate::primitives) fn asplit_builtin(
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

pub(in crate::primitives) fn diag_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Matches diag.R/diag.c: matrix extraction preserves type through vector
    // subsetting and copies matching margin names; construction recycles x
    // along the min(nrow, ncol) diagonal in x's own storage mode.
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
    // Construction path matching diag.R's argument resolution: a bare scalar
    // produces an identity matrix only when it is the sole argument.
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
        let Some(xv) = slots[0] else {
            return Err(EvalError::Condition(
                "argument \"x\" is missing, with no default".to_string(),
            )
            .into());
        };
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

pub(in crate::primitives) fn nrow_builtin(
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
