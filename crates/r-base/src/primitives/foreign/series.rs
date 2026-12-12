use super::*;

// stats/src/PPsum.c. REALSXP arguments can be read directly, even with
// attributes. Keep coerced arguments rooted through subsequent conversions.
fn doubles(heap: &mut Heap, interner: &mut SymbolInterner, x: ValueId) -> EvalResult {
    if matches!(heap.object(x), Some(RObject::Real(_))) {
        return Ok(x);
    }
    heap.check_allocation(
        r_core::prim::vector_length(heap, x).unwrap_or(0),
        size_of::<f64>(),
    )?;
    coerce_real(heap, interner, x)
}

pub(in crate::primitives) fn pp_sum(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[series, lag] = values else {
        return Err(incorrect_foreign_count("pp_sum", values.len(), 2));
    };
    let roots = heap.eval.eval_roots.frame();
    let input = roots.protect(doubles(heap, interner, series)?);
    let l = first_as_integer(heap, lag).max(0) as usize;
    let Some(RObject::Real(x)) = heap.object(input) else {
        return Err(EvalError::TypeError("invalid time series").into());
    };
    let mut total = 0.;
    // Higher lags have no overlapping samples but still determine the weights.
    for i in 1..=l.min(x.len().saturating_sub(1)) {
        heap.check_numerical_limits()?;
        let mut product = 0.;
        for j in i..x.len() {
            if j % 16384 == 0 {
                heap.check_numerical_limits()?;
            }
            product += x[j] * x[j - i];
        }
        total += product * (1.0 - i as f64 / (l as f64 + 1.0));
    }
    let trm = 2.0 * total / x.len() as f64;
    Ok(heap.alloc(RObject::Real(vec![trm])))
}

pub(in crate::primitives) fn intgrt_vec(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[series, initial, lag] = values else {
        return Err(incorrect_foreign_count("intgrt_vec", values.len(), 3));
    };
    let roots = heap.eval.eval_roots.frame();
    let input = roots.protect(doubles(heap, interner, series)?);
    let initial = roots.protect(doubles(heap, interner, initial)?);
    let lag = usize::try_from(first_as_integer(heap, lag))
        .map_err(|_| EvalError::TypeError("invalid lag"))?;
    let (Some(RObject::Real(x)), Some(RObject::Real(xi))) =
        (heap.object(input), heap.object(initial))
    else {
        return Err(EvalError::TypeError("invalid time series").into());
    };
    let prefix = xi
        .get(..lag)
        .ok_or(EvalError::TypeError("invalid initial values"))?;
    let n = x
        .len()
        .checked_add(lag)
        .ok_or(EvalError::TypeError("result is too long"))?;
    heap.check_allocation(n, size_of::<f64>())?;
    let mut y = Vec::new();
    y.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    y.extend_from_slice(prefix);
    for (i, &value) in x.iter().enumerate() {
        if i % 16384 == 0 {
            heap.check_numerical_limits()?;
        }
        y.push(if lag == 0 { value } else { value + y[i] });
    }
    Ok(heap.alloc(RObject::Real(y)))
}
