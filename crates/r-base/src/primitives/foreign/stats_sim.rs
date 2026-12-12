//! stats/src/chisqsim.c and family.c registered .Call entry points.
use super::*;

fn too_large() -> EvalError {
    EvalError::TypeError("allocation is too large")
}

fn buffer<T>(n: usize) -> Result<Vec<T>, EvalError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| too_large())?;
    Ok(v)
}

fn check_size(heap: &Heap, n: usize, bytes: usize) -> Result<(), EvalError> {
    heap.check_allocation(n, bytes)?;
    // Match the public random generators' fallback budget on uncapped hosts.
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
        return Err(too_large());
    }
    Ok(())
}

fn doubles(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> EvalResult {
    check_size(
        heap,
        vector_length(heap, value).unwrap_or(0),
        size_of::<f64>(),
    )?;
    let value = r_core::prim::materialize_operand(heap, value)?;
    if matches!(heap.object(value), Some(RObject::Real(_))) {
        return Ok(value);
    }
    let result = coercion::coerce_double(heap, interner, value, Some(env))?;
    r_core::prim::materialize_operand(heap, result)
}

fn reals(heap: &Heap, value: ValueId) -> Result<&[f64], EvalError> {
    match heap.object(value) {
        Some(RObject::Real(v)) => Ok(v),
        _ => Err(EvalError::TypeError("invalid numeric vector")),
    }
}

fn y_log_y(y: f64, mu: f64) -> f64 {
    if y == 0.0 { 0.0 } else { y * (y / mu).ln() }
}

pub(in crate::primitives) fn binomial_dev_resids(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let &[y, mu, wt] = values else {
        return Err(incorrect_foreign_count(
            "binomial_dev_resids",
            values.len(),
            3,
        ));
    };
    let roots = heap.eval.eval_roots.frame();
    let response = roots.protect(doubles(heap, interner, y, env)?);
    let mu = roots.protect(doubles(heap, interner, mu, env)?);
    let wt = roots.protect(doubles(heap, interner, wt, env)?);
    let response = reals(heap, response)?;
    let mu = reals(heap, mu)?;
    let wt = reals(heap, wt)?;
    let n = response.len();
    for (name, len) in [("mu", mu.len()), ("wt", wt.len())] {
        if len != 1 && len != n {
            return Err(EvalError::Condition(format!(
                "argument {name} must be a numeric vector of length 1 or length {n}"
            ))
            .into());
        }
    }
    check_size(heap, n, size_of::<f64>())?;
    let mut out = buffer(n)?;
    for (i, &yi) in response.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let mui = mu[if mu.len() == 1 { 0 } else { i }];
        let wi = wt[if wt.len() == 1 { 0 } else { i }];
        out.push(2. * wi * (y_log_y(yi, mui) + y_log_y(1. - yi, 1. - mui)));
    }
    Ok(real_copyback(heap, y, out))
}

fn margin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> Result<(Vec<i32>, i32), RSignal> {
    check_size(
        heap,
        vector_length(heap, value).unwrap_or(0),
        size_of::<i32>(),
    )?;
    let value = r_core::prim::materialize_operand(heap, value)?;
    let value = if matches!(heap.object(value), Some(RObject::Integer(_))) {
        value
    } else {
        coercion::coerce_integer(heap, interner, value, env)?
    };
    let Some(RObject::Integer(v)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid table margins").into());
    };
    if v.len() < 2 {
        return Err(EvalError::TypeError("invalid table dimensions").into());
    }
    let mut total = 0i32;
    for &count in v {
        if count < 0 {
            return Err(EvalError::TypeError("invalid table margins").into());
        }
        total = total.checked_add(count).ok_or_else(too_large)?;
    }
    heap.check_allocation(v.len(), size_of::<i32>())?;
    let mut out = buffer(v.len())?;
    out.extend_from_slice(v);
    Ok((out, total))
}

fn reps(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> Result<usize, RSignal> {
    // asInteger reads only the first value, including compact sequences.
    let n = match heap.object(value) {
        Some(x) if let Some(n) = r_core::altrep::int_elt(x, 0) => n,
        Some(x)
            if let Some(n) = r_core::altrep::real_elt(x, 0)
                && n.is_finite()
                && n.abs() < 2147483648.0 =>
        {
            n as i32
        }
        Some(RObject::String(v)) if !v.is_empty() => {
            let scalar = heap.alloc(RObject::String(vec![v[0]]));
            let id = coercion::coerce_integer(heap, interner, scalar, env)?;
            first_as_integer(heap, id)
        }
        Some(RObject::Complex(v)) if !v.is_empty() => {
            let scalar = heap.alloc(RObject::Complex(vec![v[0]]));
            let id = coercion::coerce_integer(heap, interner, scalar, env)?;
            first_as_integer(heap, id)
        }
        _ => -1,
    };
    usize::try_from(n)
        .map_err(|_| EvalError::TypeError("negative length vectors are not allowed").into())
}

pub(in crate::primitives) fn simulate(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    symbol: &str,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let arity = if symbol == "chisq_sim" { 4 } else { 3 };
    if values.len() != arity {
        return Err(incorrect_foreign_count(symbol, values.len(), arity));
    }
    let roots = heap.eval.eval_roots.frame();
    let (rows, total) = margin(heap, interner, values[0], env)?;
    let _row_charge = heap.reserve_diagnostic(size_of_val(rows.as_slice()))?;
    let (cols, col_total) = margin(heap, interner, values[1], env)?;
    let _col_charge = heap.reserve_diagnostic(size_of_val(cols.as_slice()))?;
    if total != col_total {
        return Err(EvalError::TypeError("invalid table margins").into());
    }
    let cells = rows.len().checked_mul(cols.len()).ok_or_else(too_large)?;
    let expected = if let Some(&value) = values.get(3) {
        let e = roots.protect(doubles(heap, interner, value, env)?);
        if reals(heap, e)?.len() < cells {
            return Err(EvalError::TypeError("invalid table dimensions").into());
        }
        Some(e)
    } else {
        None
    };
    let reps = reps(heap, interner, values[2], env)?;
    // A single table and factorial ladder are reused across all draws.
    // Admit their aggregate before reserving or advancing .Random.seed.
    let nf = total as usize + 1;
    let bytes = nf
        .checked_add(reps)
        .and_then(|n| n.checked_mul(size_of::<f64>()))
        .and_then(|a| {
            cells
                .checked_add(cols.len())?
                .checked_mul(size_of::<i32>())?
                .checked_add(a)
        })
        .ok_or_else(too_large)?;
    check_size(heap, bytes, 1)?;
    let workspace = heap.reserve_diagnostic(bytes)?;
    let mut fact = buffer(nf)?;
    fact.push(0.);
    for i in 1..nf {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        fact.push(fact[i - 1] + (i as f64).ln());
    }
    let mut table = buffer(cells)?;
    table.resize(cells, 0);
    let mut work = buffer(cols.len())?;
    work.resize(cols.len(), 0);
    let mut out = buffer(reps)?;
    r_core::rng::import_random_seed(heap, interner)?;
    for _ in 0..reps {
        heap.check_numerical_limits()?;
        r_stats::rcont2(
            &mut || heap.rng.unif(),
            rows.len(),
            cols.len(),
            &rows,
            &cols,
            total,
            &fact,
            &mut work,
            &mut table,
        );
        let mut score = 0.;
        if let Some(id) = expected {
            for (&count, &e) in table.iter().zip(reals(heap, id)?) {
                let d = f64::from(count) - e;
                score += d * d / e;
            }
        } else {
            for &count in &table {
                score -= fact[count as usize];
            }
        }
        out.push(score);
    }
    r_core::rng::sync_random_seed(heap, interner);
    drop((work, table, fact, workspace));
    Ok(heap.alloc(RObject::Real(out)))
}
