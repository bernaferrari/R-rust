//! `nextn`, linear/recursive filters, `Cdqrls`, permutation distributions,
//! `polyroot`, `pansari`, `stl`, and legacy `stats` closure dispatch.

use super::super::*;
use super::helpers::{invalid_input, strict_integer_vector};

#[allow(clippy::manual_is_multiple_of)]
fn nextn0(mut n: i32, factors: &[i32]) -> i32 {
    while n < i32::MAX {
        let mut rest = n;
        for &factor in factors {
            while rest % factor == 0 {
                rest /= factor;
                if rest == 1 {
                    return n;
                }
            }
        }
        if rest == 1 {
            return n;
        }
        n += 1;
    }
    r_core::object::NA_INTEGER
}

#[allow(clippy::manual_is_multiple_of)]
fn nextn0_u64(mut n: u64, factors: &[i32]) -> u64 {
    while n < u64::MAX {
        let mut rest = n;
        for &factor in factors {
            let factor = factor as u64;
            while rest % factor == 0 {
                rest /= factor;
                if rest == 1 {
                    return n;
                }
            }
        }
        if rest == 1 {
            return n;
        }
        n += 1;
    }
    0
}

pub(in crate::primitives) fn nextn_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("nextn expects 2 arguments").into());
    }
    if matches!(heap.object(values[0]), Some(RObject::Nil) | None) {
        return Ok(heap.alloc(RObject::Integer(vec![])));
    }
    let factor_values: Vec<i32> = match heap.object(values[1]) {
        Some(RObject::Integer(items)) => items.clone(),
        Some(RObject::Logical(items)) => items.clone(),
        Some(RObject::Real(items)) => items.iter().map(|x| *x as i32).collect(),
        _ => Vec::new(),
    };
    if factor_values.is_empty() {
        return Err(EvalError::TypeError("no factors").into());
    }
    if factor_values
        .iter()
        .any(|&x| x == r_core::object::NA_INTEGER || x <= 1)
    {
        return Err(EvalError::TypeError("invalid factors").into());
    }
    let use_int_input = matches!(heap.object(values[0]), Some(RObject::Integer(_)));
    let real_input: Option<Vec<f64>> = match heap.object(values[0]) {
        Some(RObject::Real(items)) => Some(items.clone()),
        _ => None,
    };
    let mut use_int = use_int_input;
    if !use_int && real_input.is_none() {
        return Err(
            EvalError::TypeError("'n' must have typeof(.) \"integer\" or \"double\"").into(),
        );
    }
    if let Some(items) = &real_input {
        let max_n = items
            .iter()
            .copied()
            .filter(|x| !x.is_nan())
            .fold(-1.0, f64::max);
        if max_n <= (i32::MAX / factor_values[0]) as f64 {
            use_int = true;
        }
    }
    if use_int {
        let input: Vec<i32> = match heap.object(values[0]) {
            Some(RObject::Integer(items)) => items.clone(),
            Some(RObject::Real(items)) => items
                .iter()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *x as i32
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        let out: Vec<i32> = input
            .iter()
            .map(|&n| {
                if n == r_core::object::NA_INTEGER {
                    r_core::object::NA_INTEGER
                } else if n <= 1 {
                    1
                } else {
                    nextn0(n, &factor_values)
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Integer(out)));
    }
    let input = real_input.unwrap_or_default();
    let out: Vec<f64> = input
        .iter()
        .map(|&n| {
            if n.is_nan() {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else if n <= 1.0 {
                1.0
            } else {
                nextn0_u64(n as u64, &factor_values) as f64
            }
        })
        .collect();
    let _ = interner;
    Ok(heap.alloc(RObject::Real(out)))
}

pub(in crate::primitives) fn cfilter_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return invalid_input();
    }
    let (x, filter) = match (heap.object(values[0]), heap.object(values[1])) {
        (Some(RObject::Real(x)), Some(RObject::Real(filter))) => (x.clone(), filter.clone()),
        _ => return invalid_input(),
    };
    let sides = first_as_integer(heap, values[2]);
    let circular = first_as_logical(heap, values[3]).unwrap_or(r_core::object::NA_INTEGER);
    if sides == r_core::object::NA_INTEGER || circular == r_core::object::NA_INTEGER {
        return invalid_input();
    }
    let nx = x.len() as isize;
    let nf = filter.len() as isize;
    let nshift = if sides == 2 { nf / 2 } else { 0 };
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let mut out = vec![0.0; x.len()];
    if circular == 0 {
        for i in 0..nx {
            let mut z = 0.0;
            if i + nshift - (nf - 1) < 0 || i + nshift >= nx {
                out[i as usize] = na;
                continue;
            }
            let first = (nshift + i - nx).max(0);
            let last = nf.min(i + nshift + 1);
            let mut bad = false;
            for j in first..last {
                let tmp = x[(i + nshift - j) as usize];
                if tmp.is_nan() {
                    out[i as usize] = na;
                    bad = true;
                    break;
                }
                z = r_stats::blas_madd(filter[j as usize], tmp, z);
            }
            if !bad {
                out[i as usize] = z;
            }
        }
    } else {
        for i in 0..nx {
            let mut z = 0.0;
            let mut bad = false;
            for j in 0..nf {
                let mut ii = i + nshift - j;
                if ii < 0 {
                    ii += nx;
                }
                if ii >= nx {
                    ii -= nx;
                }
                let tmp = x[ii as usize];
                if tmp.is_nan() {
                    out[i as usize] = na;
                    bad = true;
                    break;
                }
                z = r_stats::blas_madd(filter[j as usize], tmp, z);
            }
            if !bad {
                out[i as usize] = z;
            }
        }
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub(in crate::primitives) fn rfilter_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return invalid_input();
    }
    let (x, filter, out_len) = match (
        heap.object(values[0]),
        heap.object(values[1]),
        heap.object(values[2]),
    ) {
        (Some(RObject::Real(x)), Some(RObject::Real(filter)), Some(RObject::Real(out))) => {
            (x.clone(), filter.clone(), out.len())
        }
        _ => return invalid_input(),
    };
    let nx = x.len();
    let nf = filter.len();
    if out_len < nf + nx {
        return invalid_input();
    }
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let Some(RObject::Real(out)) = heap.object_mut(values[2]) else {
        return invalid_input();
    };
    for i in 0..nx {
        let mut sum = x[i];
        if sum.is_nan() {
            out[nf + i] = na;
            continue;
        }
        let mut bad = false;
        for j in 0..nf {
            let tmp = out[nf + i - j - 1];
            if tmp.is_nan() {
                out[nf + i] = na;
                bad = true;
                break;
            }
            sum = r_stats::blas_madd(tmp, filter[j], sum);
        }
        if !bad {
            out[nf + i] = sum;
        }
    }
    Ok(values[2])
}

/// Typed adapter for stats' registered Cdqrls .Call symbol. The numerical
/// core is the LINPACK dqrls solver in r-stats; this layer owns only the
/// GNU object/attribute contract and finite-input diagnostics.
pub(in crate::primitives) fn cdqrls_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(EvalError::TypeError("Cdqrls expects 4 arguments").into());
    }
    // Both lm.fit and the lower-level .lm.fit need safe dimensions, even
    // when the caller has already checked the R-level matrix contract.
    let Some((n, p)) = matrix_rows_cols(heap, interner, values[0]) else {
        return Err(EvalError::TypeError("'x' is not a matrix").into());
    };
    if n == 0 {
        return Err(EvalError::TypeError("0 (non-NA) cases").into());
    }
    // The QR kernel owns its working copies. Borrow dense input buffers
    // instead of cloning the entire design and response before that copy.
    let numeric = |id| -> Result<std::borrow::Cow<'_, [f64]>, RSignal> {
        match heap.object(id) {
            Some(RObject::Real(v)) => Ok(std::borrow::Cow::Borrowed(v.as_slice())),
            _ => Ok(std::borrow::Cow::Owned(reals_of_value(heap, id)?)),
        }
    };
    let x = numeric(values[0])?;
    if n.checked_mul(p) != Some(x.len()) {
        return Err(EvalError::TypeError("invalid matrix dimensions").into());
    }
    let y = numeric(values[1])?;
    let ny = y.len() / n;
    if n * ny != y.len() {
        return Err(EvalError::Condition(format!(
            "dimensions of 'x' ({n},{p}) and 'y' ({}) do not match",
            y.len()
        ))
        .into());
    }
    if x.iter().any(|value| !value.is_finite()) {
        return Err(EvalError::TypeError("NA/NaN/Inf in 'x'").into());
    }
    if y.iter().any(|value| !value.is_finite()) {
        return Err(EvalError::TypeError("NA/NaN/Inf in 'y'").into());
    }
    let tol = reals_of_value(heap, values[2])
        .ok()
        .and_then(|items| items.first().copied())
        .unwrap_or(f64::NAN);
    // A wide design and multiple responses can produce a coefficient
    // matrix much larger than either input. Account for QR, both response
    // copies, coefficients, qraux, work and the integer pivot vector.
    let doubles = x
        .len()
        .saturating_add(y.len().saturating_mul(2))
        .saturating_add(p.saturating_mul(ny))
        .saturating_add(p.saturating_mul(3));
    let bytes = doubles
        .saturating_mul(size_of::<f64>())
        .saturating_add(p.saturating_mul(size_of::<i32>()));
    heap.check_allocation(bytes, 1)?;
    heap.check_numerical_limits()?;
    let fit = r_stats::qr::cdqrls_data(&x, n, p, &y, ny, tol);

    let qr = heap.alloc(RObject::Real(fit.qr));
    copy_shallow_attributes(heap, values[0], qr);
    let coefficients = heap.alloc(RObject::Real(fit.coefficients));
    let coefficients = if ny > 1 {
        let dim = heap.alloc(RObject::Integer(vec![p as i32, ny as i32]));
        copy_with_attrib(heap, interner, coefficients, "dim", dim).map_err(RSignal::from)?
    } else {
        coefficients
    };
    let residuals = heap.alloc(RObject::Real(fit.residuals));
    copy_shallow_attributes(heap, values[1], residuals);
    let effects = heap.alloc(RObject::Real(fit.effects));
    copy_shallow_attributes(heap, values[1], effects);
    let rank = heap.alloc(RObject::Integer(vec![fit.rank]));
    let pivot = heap.alloc(RObject::Integer(fit.pivot));
    let qraux = heap.alloc(RObject::Real(fit.qraux));
    let pivoted = heap.alloc(RObject::Logical(vec![fit.pivoted as i32]));
    named_list(
        heap,
        interner,
        vec![
            ("qr", qr),
            ("coefficients", coefficients),
            ("residuals", residuals),
            ("effects", effects),
            ("rank", rank),
            ("pivot", pivot),
            ("qraux", qraux),
            ("tol", values[2]),
            ("pivoted", pivoted),
        ],
    )
}

/// GNU stats permdist.c's two-sample Streitberg-Röhmel shift algorithm.
/// `scores` is the integer-scaled rank vector and `m` the size of the sample
/// whose leading-score sum is distributed. The returned density starts at
/// score zero and is normalized by the permutation count exactly as the C
/// routine arranges.
pub(in crate::primitives) fn dpermdist2_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return invalid_input();
    }
    let overflow = || {
        RSignal::error(EvalError::Condition(
            "overflow error; cannot compute exact distribution".to_string(),
        ))
    };
    let Some(scores) = strict_integer_vector(heap, values[0]) else {
        return invalid_input();
    };
    let Some(ms) = strict_integer_vector(heap, values[1]) else {
        return invalid_input();
    };
    let Some(&m0) = ms.first() else {
        return invalid_input();
    };
    if m0 < 0 || scores.iter().any(|&score| score < 0) {
        return invalid_input();
    }
    let n = scores.len();
    let m = m0 as usize;
    if m > n {
        return invalid_input();
    }
    let mut sum_b = 0usize;
    for &score in scores.iter().skip(n.saturating_sub(m)) {
        sum_b = sum_b.checked_add(score as usize).ok_or_else(overflow)?;
    }
    let stride = sum_b.checked_add(1).ok_or_else(overflow)?;
    let cells = (m + 1).checked_mul(stride).ok_or_else(overflow)?;
    heap.check_allocation(cells, std::mem::size_of::<f64>())?;
    let mut h = vec![0.0f64; cells];
    h[0] = 1.0;
    let mut s_a = 0usize;
    let mut s_b = 0usize;
    for &score in &scores {
        let score = score as usize;
        s_a += 1;
        s_b = s_b.checked_add(score).ok_or_else(overflow)?;
        let min_b = sum_b.min(s_b);
        for i in (1..=m.min(s_a)).rev() {
            let row = i * stride;
            let prior = (i - 1) * stride;
            for j in (score..=min_b).rev() {
                h[row + j] += h[prior + j - score];
            }
        }
    }
    let row = m * stride;
    let mut out = Vec::with_capacity(sum_b);
    let mut total = 0.0f64;
    for j in 0..sum_b {
        let value = h[row + j + 1];
        if !value.is_finite() {
            return Err(overflow());
        }
        out.push(value);
        total += value;
    }
    if !total.is_finite() || total == 0.0 {
        return Err(overflow());
    }
    for value in &mut out {
        *value /= total;
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// GNU stats permdist.c's one-sample shift algorithm, normalized over all
/// sign assignments and including the zero realization in the density.
pub(in crate::primitives) fn dpermdist1_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 1 {
        return invalid_input();
    }
    let overflow = || {
        RSignal::error(EvalError::Condition(
            "overflow error: cannot compute exact distribution".to_string(),
        ))
    };
    let Some(scores) = strict_integer_vector(heap, values[0]) else {
        return invalid_input();
    };
    if scores.iter().any(|&score| score < 0) {
        return invalid_input();
    }
    let mut sum = 0usize;
    for &score in &scores {
        sum = sum.checked_add(score as usize).ok_or_else(overflow)?;
    }
    heap.check_allocation(sum + 1, std::mem::size_of::<f64>())?;
    let mut out = vec![0.0f64; sum + 1];
    out[0] = 1.0;
    let mut reached = 0usize;
    for &score in &scores {
        let score = score as usize;
        reached = reached.checked_add(score).ok_or_else(overflow)?;
        for i in (score..=reached).rev() {
            out[i] += out[i - score];
        }
    }
    let total: f64 = out.iter().sum();
    if !total.is_finite() || total == 0.0 || out.iter().any(|v| !v.is_finite()) {
        return Err(overflow());
    }
    for value in &mut out {
        *value /= total;
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// `polyroot` — polynomial roots in ascending-coefficient order exactly
/// as GNU's contract: z solves c[1] + c[2] z + ... + c[n+1] z^n = 0.
/// The iteration is Durand-Kerner's simultaneous method with Newton
/// polishing — deflation-free, so exact coefficient structure survives
/// precisely as the clustered-root regression asserts.
pub fn polyroot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let coeffs = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
    // GNU's degree detection exactly: the highest index carrying a
    // nonzero coefficient, trailing zeros stripped of root structure.
    let mut degree = 0usize;
    for (i, z) in coeffs.iter().enumerate() {
        if z.r != 0.0 || z.i != 0.0 {
            degree = i;
        }
    }
    if degree == 0 {
        return Ok(heap.alloc(RObject::Complex(Vec::new())));
    }
    // Coefficients reverse into DECREASING powers exactly as GNU's
    // do_polyroot arranges for the cpoly entry contract.
    let n = degree + 1;
    let mut opr = vec![0.0f64; n];
    let mut opi = vec![0.0f64; n];
    for i in 0..n {
        if !coeffs[i].r.is_finite() || !coeffs[i].i.is_finite() {
            return Err(EvalError::Condition("invalid polynomial coefficient".to_string()).into());
        }
        opr[degree - i] = coeffs[i].r;
        opi[degree - i] = coeffs[i].i;
    }
    let (roots, fail) = r_stats::cpoly::r_cpolyroot(&opr, &opi, degree);
    if fail {
        return Err(EvalError::Condition("root finding code failed".to_string()).into());
    }
    let out: Vec<RComplex> = roots
        .iter()
        .map(|(r, i)| RComplex { r: *r, i: *i })
        .collect();
    Ok(heap.alloc(RObject::Complex(out)))
}

/// Previously stored primitive IDs still resolve through the public
/// stats closure. New calls go directly to the package binding.
pub fn legacy_stats_closure(
    name: &str,
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let ns = roots.protect(load_namespace_impl(heap, interner, "stats")?);
    let symbol = interner.intern_symbol(name);
    let binding = r_core::env::lookup_in_frame(heap, ns, symbol).ok_or(EvalError::NotCallable)?;
    let fun = roots.protect(force_if_promise(heap, interner, binding.value)?);
    let Some(RObject::Closure { formals, body, env }) = heap.object(fun).cloned() else {
        return Err(EvalError::NotCallable.into());
    };
    r_core::eval::apply_closure_with_id(heap, interner, formals, body, env, args, caller_env, fun)
}

/// `pansari(q, m, n)` — the exact Ansari-Bradley cumulative distribution
/// through GNU's cansari recursion, exposed for the R-level test wrapper.
pub fn pansari_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["q", "m", "n"])?;
    let q = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(f64::NAN);
    let m = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as i64;
    let n = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as i64;
    let p = r_stats::ansari::pansari(q, m, n);
    Ok(heap.alloc(RObject::Real(vec![p])))
}

/// `.stl_fit(y, np, ns, nt, nl, isdeg, itdeg, ildeg, nsjump, ntjump,
/// nljump, ni, no)` — GNU's stl decomposition exactly.
pub fn stl_fit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 13)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let get_int =
        |heap: &Heap, v: ValueId| -> f64 { get_reals(heap, v).first().copied().unwrap_or(0.0) };
    let y = get_reals(heap, operands[0]);
    let np = get_int(heap, operands[1]) as usize;
    let ns = get_int(heap, operands[2]) as usize;
    let nt = get_int(heap, operands[3]) as usize;
    let nl = get_int(heap, operands[4]) as usize;
    let isdeg = get_int(heap, operands[5]) as i32;
    let itdeg = get_int(heap, operands[6]) as i32;
    let ildeg = get_int(heap, operands[7]) as i32;
    let nsjump = get_int(heap, operands[8]) as usize;
    let ntjump = get_int(heap, operands[9]) as usize;
    let nljump = get_int(heap, operands[10]) as usize;
    let ni = get_int(heap, operands[11]) as usize;
    let no = get_int(heap, operands[12]) as usize;
    let (rw, season, trend) = r_stats::stl::stl(
        &y, np, ns, nt, nl, isdeg, itdeg, ildeg, nsjump, ntjump, nljump, ni, no,
    );
    let rw_o = heap.alloc(RObject::Real(rw));
    let season_o = heap.alloc(RObject::Real(season));
    let trend_o = heap.alloc(RObject::Real(trend));
    Ok(heap.alloc(RObject::List(vec![rw_o, season_o, trend_o])))
}
