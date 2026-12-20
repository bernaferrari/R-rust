//! `rowsum_matrix`, `rowsum_df`, and `bincode` internal primitives.

use super::super::*;

/// Compare one grouping element using the scalar equality rules of rowsum's
/// hashed lookup. Factor groupings reach here as their integer codes;
/// character interning already canonicalizes equal strings.
fn rowsum_group_equal(
    heap: &Heap,
    _interner: &SymbolInterner,
    a: ValueId,
    ai: usize,
    b: ValueId,
    bi: usize,
) -> bool {
    match (heap.object(a), heap.object(b)) {
        (Some(RObject::Integer(x)), Some(RObject::Integer(y)))
        | (Some(RObject::Logical(x)), Some(RObject::Logical(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| u == v)
            .unwrap_or(false),
        (Some(RObject::Real(x)), Some(RObject::Real(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| {
                if u.is_nan() || v.is_nan() {
                    u.to_bits() == v.to_bits()
                } else {
                    u == v
                }
            })
            .unwrap_or(false),
        (Some(RObject::String(x)), Some(RObject::String(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| u == v)
            .unwrap_or(false),
        // GNU's grouping coerces factor/unique pairs consistently before
        // hashing, but mixed numeric atomic input still compares by
        // numeric equality across integer, logical, and double vectors.
        (Some(RObject::Integer(x)), Some(RObject::Real(y)))
        | (Some(RObject::Logical(x)), Some(RObject::Real(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| *u != r_core::object::NA_INTEGER && !v.is_nan() && *u as f64 == *v)
            .unwrap_or(false),
        (Some(RObject::Real(x)), Some(RObject::Integer(y)))
        | (Some(RObject::Real(x)), Some(RObject::Logical(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| *v != r_core::object::NA_INTEGER && !u.is_nan() && *u == *v as f64)
            .unwrap_or(false),
        _ => false,
    }
}

/// The lookup stores positions, preserving the unique-group order chosen
/// by the R wrapper. Mixed storage modes still use scalar coercion rules.
fn rowsum_group_matches(
    heap: &Heap,
    interner: &SymbolInterner,
    group: ValueId,
    uniqueg: ValueId,
) -> Result<Vec<usize>, EvalError> {
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    heap.check_allocation(n, size_of::<usize>())?;
    let mut out = Vec::with_capacity(n);
    match (heap.object(group), heap.object(uniqueg)) {
        (Some(RObject::Integer(x)), Some(RObject::Integer(groups)))
        | (Some(RObject::Logical(x)), Some(RObject::Logical(groups))) => {
            let mut index = matching::PositionIndex::new(heap, ng)?;
            let key = |i: usize| groups[i] as u64;
            for i in 0..ng {
                if i.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                index.first(key(i), i + 1, key);
            }
            for (i, &value) in x.iter().enumerate() {
                if i.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                out.push(index.first(value as u64, 0, key));
            }
        }
        _ => {
            for row in 0..n {
                if row.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                let pos = (0..ng).find(|&unique| {
                    rowsum_group_equal(heap, interner, uniqueg, unique, group, row)
                });
                out.push(pos.map_or(0, |i| i + 1));
            }
        }
    }
    Ok(out)
}

fn rowsum_na_rm(heap: &Heap, value: ValueId) -> Result<bool, EvalError> {
    let invalid = || EvalError::Condition("'na.rm' must be TRUE or FALSE".to_string());
    match heap.object(value) {
        Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => match v.first() {
            Some(1) => Ok(true),
            Some(0) => Ok(false),
            _ => Err(invalid()),
        },
        Some(RObject::Real(v)) => match v.first() {
            Some(x) if x.is_nan() => Err(invalid()),
            Some(x) => Ok(*x != 0.0),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

fn rowsum_dim(heap: &Heap, interner: &SymbolInterner, x: ValueId) -> Option<Vec<usize>> {
    match get_attrib(heap, interner, x, "dim") {
        Some(id) => match heap.object(id) {
            Some(RObject::Integer(v)) => Some(v.iter().map(|d| *d as usize).collect()),
            Some(RObject::Real(v)) => Some(v.iter().map(|d| *d as usize).collect()),
            _ => None,
        },
        None => None,
    }
}

fn rowsum_accumulate_real(
    values: &[f64],
    matches: &[usize],
    ng: usize,
    p: usize,
    n: usize,
    na_rm: bool,
) -> Vec<f64> {
    let mut out = vec![0.0f64; ng * p];
    for col in 0..p {
        for row in 0..n {
            let x = values.get(col * n + row).copied().unwrap_or(f64::NAN);
            if !na_rm || !x.is_nan() {
                let group = matches.get(row).copied().unwrap_or(0);
                if group > 0 {
                    let at = col * ng + group - 1;
                    // GNU's sequential IEEE accumulation propagates the
                    // most recently encountered NaN payload. This ordering
                    // is observable in R: NA then NaN answers NaN, while
                    // NaN then NA answers NA.
                    if x.is_nan() {
                        out[at] = x;
                    } else if !out[at].is_nan() {
                        out[at] += x;
                    }
                }
            }
        }
    }
    out
}

fn rowsum_accumulate_int(
    values: &[i32],
    matches: &[usize],
    ng: usize,
    p: usize,
    n: usize,
    na_rm: bool,
) -> Vec<i32> {
    let mut out = vec![0i32; ng * p];
    for col in 0..p {
        for row in 0..n {
            let x = values
                .get(col * n + row)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER);
            let group = matches.get(row).copied().unwrap_or(0);
            if group == 0 {
                continue;
            }
            let at = col * ng + group - 1;
            if x == r_core::object::NA_INTEGER {
                if !na_rm {
                    out[at] = r_core::object::NA_INTEGER;
                }
            } else if out[at] != r_core::object::NA_INTEGER {
                let widened = out[at] as f64 + x as f64;
                out[at] = if widened < i32::MIN as f64 || widened > i32::MAX as f64 {
                    r_core::object::NA_INTEGER
                } else {
                    out[at] + x
                };
            }
        }
    }
    out
}

fn rowsum_matrix_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    rn: ValueId,
) -> Result<ValueId, EvalError> {
    if !matches!(heap.object(rn), Some(RObject::String(_))) {
        return Err(EvalError::Condition(
            "row names are not character".to_string(),
        ));
    }
    let mut entries = vec![rn, ValueId::NIL];
    if let Some(old_dn) = get_attrib(heap, interner, x, "dimnames")
        && let Some(RObject::List(items)) = heap.object(old_dn)
        && items.len() >= 2
        && items[1] != ValueId::NIL
        && !matches!(heap.object(items[1]), Some(RObject::Nil))
    {
        entries[1] = items[1];
    }
    Ok(heap.alloc(RObject::List(entries)))
}

/// GNU's rowsum_matrix internal exactly as unique.c: same-type integer or
/// real output, overflow/NA discipline, matrix shape, row names, and the
/// input's second dimnames component.
pub fn rowsum_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 5)?;
    let (x, group, uniqueg, narm_obj, rn) = (
        operands[0],
        operands[1],
        operands[2],
        operands[3],
        operands[4],
    );
    let na_rm = rowsum_na_rm(heap, narm_obj)?;
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    let dims = rowsum_dim(heap, interner, x);
    let p = dims
        .as_ref()
        .filter(|d| d.len() == 2)
        .map(|d| d[1])
        .unwrap_or(1);
    let matches = rowsum_group_matches(heap, interner, group, uniqueg)?;
    let mut result = match heap.object(x) {
        Some(RObject::Real(values)) => heap.alloc(RObject::Real(rowsum_accumulate_real(
            values, &matches, ng, p, n, na_rm,
        ))),
        Some(RObject::Integer(values)) => heap.alloc(RObject::Integer(rowsum_accumulate_int(
            values, &matches, ng, p, n, na_rm,
        ))),
        _ => {
            return Err(EvalError::Condition(
                "non-numeric matrix in rowsum(): this should not happen".to_string(),
            )
            .into());
        }
    };
    let dim_obj = heap.alloc(RObject::Integer(vec![ng as i32, p as i32]));
    result = copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)?;
    let dn = rowsum_matrix_dimnames(heap, interner, x, rn)?;
    copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)
}

/// GNU's rowsum_df internal exactly as unique.c: each numeric column keeps
/// its integer/real type and NA/overflow discipline; names, character row
/// names, and the data.frame class ride the output.
pub fn rowsum_df_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 5)?;
    let (x, group, uniqueg, narm_obj, rn) = (
        operands[0],
        operands[1],
        operands[2],
        operands[3],
        operands[4],
    );
    let na_rm = rowsum_na_rm(heap, narm_obj)?;
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    let columns = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let matches = rowsum_group_matches(heap, interner, group, uniqueg)?;
    let mut output_columns = Vec::with_capacity(columns.len());
    for column in columns {
        let out_col = match heap.object(column).cloned() {
            Some(RObject::Real(values)) => heap.alloc(RObject::Real(rowsum_accumulate_real(
                &values, &matches, ng, 1, n, na_rm,
            ))),
            Some(RObject::Integer(values)) => heap.alloc(RObject::Integer(rowsum_accumulate_int(
                &values, &matches, ng, 1, n, na_rm,
            ))),
            _ => {
                return Err(
                    EvalError::Condition("non-numeric data frame in rowsum".to_string()).into(),
                );
            }
        };
        output_columns.push(out_col);
    }
    let mut result = heap.alloc(RObject::List(output_columns));
    if let Some(names) = get_attrib(heap, interner, x, "names") {
        result = copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)?;
    }
    if !matches!(heap.object(rn), Some(RObject::String(_))) {
        return Err(EvalError::Condition("row names are not character".to_string()).into());
    }
    result = copy_with_attrib(heap, interner, result, "row.names", rn).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

/// GNU's internal bincode exactly as util.c: x and breaks coerce to
/// double, breaks must already be sorted, and the result is the integer
/// interval code or NA for missing/out-of-range values. Boundary ownership
/// follows right/include.lowest exactly; the binary search deliberately
/// mirrors the C implementation rather than re-expressing the intervals.
pub fn bincode_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let argc = raw_args(heap, args).len();
    if argc != 4 {
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to .Internal(bincode) which requires 4",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    // GNU probes the long-vector representation before coercion; NULL
    // reaches that probe as the long-vector error rather than the later
    // short-breaks validation.
    if matches!(heap.object(operands[1]), Some(RObject::Nil) | None) {
        return Err(
            EvalError::Condition("long vector 'breaks' is not supported".to_string()).into(),
        );
    }
    let x_obj = coerce_real(heap, interner, operands[0])?;
    let breaks_obj = coerce_real(heap, interner, operands[1])?;
    let xs = match heap.object(x_obj) {
        Some(RObject::Real(vals)) => vals.as_slice(),
        _ => &[],
    };
    let breaks = match heap.object(breaks_obj) {
        Some(RObject::Real(vals)) => vals.as_slice(),
        _ => &[],
    };
    if breaks.len() < 2 {
        return Err(EvalError::Condition("invalid 'breaks' argument".to_string()).into());
    }
    let logical_arg = |value: ValueId, name: &str| -> Result<bool, EvalError> {
        let invalid = || EvalError::Condition(format!("invalid '{}' argument", name));
        match heap.object(value) {
            Some(RObject::Logical(vals)) => match vals.first() {
                Some(1) => Ok(true),
                Some(0) => Ok(false),
                _ => Err(invalid()),
            },
            Some(RObject::Integer(vals)) => match vals.first() {
                Some(v) if *v == 0 => Ok(false),
                Some(v) if *v != r_core::object::NA_INTEGER => Ok(true),
                _ => Err(invalid()),
            },
            Some(RObject::Real(vals)) => match vals.first() {
                Some(v) if v.is_nan() => Err(invalid()),
                Some(v) => Ok(*v != 0.0),
                _ => Err(invalid()),
            },
            Some(RObject::String(vals)) => match vals.first().map(|s| interner.string_text(*s)) {
                Some("T" | "TRUE" | "True" | "true") => Ok(true),
                Some("F" | "FALSE" | "False" | "false") => Ok(false),
                _ => Err(invalid()),
            },
            _ => Err(invalid()),
        }
    };
    let right = logical_arg(operands[2], "right")?;
    let include_lowest = logical_arg(operands[3], "include.lowest")?;
    for i in 1..breaks.len() {
        if breaks[i - 1] > breaks[i] {
            return Err(EvalError::Condition("'breaks' is not sorted".to_string()).into());
        }
    }
    let nb1 = breaks.len() - 1;
    let lft = !right;
    // Estimate a bin on regular grids, including the slightly extended
    // outer intervals of cut(). The actual breaks decide membership.
    let scale = nb1 as f64 / (breaks[nb1] - breaks[0]);
    let estimate = scale.is_finite() && scale > 0.0 && !breaks.iter().any(|b| b.is_nan());
    let mut codes = vec![r_core::object::NA_INTEGER; xs.len()];
    for (i, x) in xs.iter().enumerate() {
        if x.is_nan() {
            continue;
        }
        let mut lo = 0usize;
        let mut hi = nb1;
        let outside = *x < breaks[lo]
            || breaks[hi] < *x
            || ((*x == breaks[if lft { hi } else { lo }]) && !include_lowest);
        if outside {
            continue;
        }
        if estimate {
            let k = (((*x - breaks[0]) * scale) as usize).min(nb1 - 1);
            let inside = if right {
                *x > breaks[k] && *x <= breaks[k + 1]
            } else {
                *x >= breaks[k] && *x < breaks[k + 1]
            };
            if inside {
                codes[i] = k as i32 + 1;
                continue;
            }
        }
        while hi - lo >= 2 {
            let new = (hi + lo) / 2;
            if *x > breaks[new] || (lft && *x == breaks[new]) {
                lo = new;
            } else {
                hi = new;
            }
        }
        codes[i] = lo as i32 + 1;
    }
    Ok(heap.alloc(RObject::Integer(codes)))
}
