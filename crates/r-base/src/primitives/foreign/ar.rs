use super::*;

// stats/src/burg.c. Both variance estimators share the same forward
// and backward errors. Store the successive fits in column-major order.
pub(in crate::primitives) fn burg(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    let &[x, order] = values else {
        return Err(incorrect_foreign_count("Burg", values.len(), 2));
    };
    let invalid = || EvalError::TypeError("invalid Burg routine arguments");
    let p = usize::try_from(first_as_integer(heap, order)).map_err(|_| invalid())?;
    let n = match heap.object(x) {
        Some(RObject::Real(x)) => x.len(),
        Some(RObject::Integer(x)) => x.len(),
        _ => return Err(invalid().into()),
    };
    if p >= n {
        return Err(invalid().into());
    }
    let cells = p.checked_mul(p).ok_or_else(invalid)?;
    let work = cells
        .checked_add(n.checked_mul(2).ok_or_else(invalid)?)
        .and_then(|count| count.checked_add(2 * (p + 1)))
        .ok_or_else(invalid)?;
    if work > (256 << 20) / size_of::<f64>() {
        return Err(EvalError::TypeError("Burg workspace exceeds 256 MiB").into());
    }
    heap.check_allocation(work, size_of::<f64>())?;
    let mut u: Vec<f64> = match heap.object(x) {
        Some(RObject::Real(x)) => x.iter().rev().copied().collect(),
        Some(RObject::Integer(x)) => x
            .iter()
            .rev()
            .map(|&v| {
                if v == i32::MIN {
                    f64::NAN
                } else {
                    f64::from(v)
                }
            })
            .collect(),
        _ => return Err(invalid().into()),
    };
    let mut v = u.clone();
    let mut coefficients = vec![0.0; cells];
    let mut recursive = vec![0.; p + 1];
    recursive[0] = u.iter().rev().map(|x| x * x).sum::<f64>() / n as f64;
    let mut residual = recursive.clone();
    for k in 1..=p {
        heap.check_numerical_limits()?;
        let mut cross = 0.;
        let mut squares = 0.;
        for t in k..n {
            cross += v[t] * u[t - 1];
            squares += v[t] * v[t] + u[t - 1] * u[t - 1];
        }
        let phi = 2. * cross / squares;
        let row = k - 1;
        coefficients[row + p * row] = phi;
        for j in 0..row {
            coefficients[row + p * j] =
                coefficients[row - 1 + p * j] - phi * coefficients[row - 1 + p * (row - 1 - j)];
        }
        // Reverse iteration preserves the previous u[t-1] without a scratch copy.
        for t in (k..n).rev() {
            u[t] = u[t - 1] - phi * v[t];
            v[t] -= phi * u[t - 1];
        }
        recursive[k] = recursive[k - 1] * (1. - phi * phi);
        let sum = (k..n).map(|t| v[t] * v[t] + u[t] * u[t]).sum::<f64>();
        residual[k] = sum / (2. * (n - k) as f64);
    }
    let roots = heap.eval.eval_roots.frame();
    let mut result = Vec::with_capacity(3);
    for buffer in [coefficients, recursive, residual] {
        let value = heap.alloc(RObject::Real(buffer));
        roots.protect(value);
        result.push(value);
    }
    Ok(heap.alloc(RObject::List(result)))
}

// Port of stats/src/eureka.f. Solve the symmetric Toeplitz systems of
// successive orders, preserving the column-major coefficient matrix.
pub(super) fn eureka(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    args: &[ValueId],
) -> EvalResult {
    if args.len() != 6 {
        return Err(incorrect_foreign_count("eureka", args.len(), 6));
    }
    let invalid = || EvalError::TypeError("invalid eureka routine arguments");
    let Some(RObject::Integer(order)) = heap.object(args[0]) else {
        return Err(invalid().into());
    };
    let &[n] = order.as_slice() else {
        return Err(invalid().into());
    };
    let n = usize::try_from(n)
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(invalid)?;
    let cells = n.checked_mul(n).ok_or_else(invalid)?;
    let input = |i: usize, len| match heap.object(args[i]) {
        Some(RObject::Real(v)) if v.len() == len => Ok(v.as_slice()),
        _ => Err(invalid()),
    };
    let r = input(1, n + 1)?;
    let g = input(2, n + 1)?;
    let coefficients = input(3, cells)?;
    let variances = input(4, n)?;
    let work = input(5, n)?;
    heap.check_allocation(
        cells.checked_add(2 * n).ok_or_else(invalid)?,
        size_of::<f64>(),
    )?;
    let mut f = coefficients.to_vec();
    let mut var = variances.to_vec();
    let mut a = work.to_vec();
    let mut v = r[0];
    let mut d = r[1];
    a[0] = 1.;
    f[0] = g[1] / v;
    let mut q = f[0] * r[1];
    var[0] = (1. - f[0] * f[0]) * v;
    // k is the zero-based row being filled, corresponding to order k+1.
    for k in 1..n {
        heap.check_numerical_limits()?;
        let reflection = -d / v;
        a[k] = reflection;
        for j in 1..=(k - 1) / 2 {
            let old = a[j];
            a[j] += reflection * a[k - j];
            a[k - j] += reflection * old;
        }
        if k.is_multiple_of(2) {
            a[k / 2] *= 1. + reflection;
        }
        v += reflection * d;
        let diag = (g[k + 1] - q) / v;
        f[k + k * n] = diag;
        for j in 0..k {
            f[k + j * n] = f[k - 1 + j * n] + diag * a[k - j];
        }
        var[k] = var[k - 1] * (1. - diag * diag);
        if k + 1 < n {
            d = 0.;
            q = 0.;
            for i in 0..=k {
                d += a[i] * r[k - i + 1];
                q += f[k + i * n] * r[k - i + 1];
            }
        }
    }
    let roots = heap.eval.eval_roots.frame();
    let mut updates = Vec::new();
    for (i, values) in [(3, f), (4, var), (5, a)] {
        let value = heap.alloc(RObject::Real(values));
        roots.protect(value);
        copy_shallow_attributes(heap, args[i], value);
        updates.push((i, value));
    }
    foreign_copyback_result(heap, interner, tagged, args, &updates)
}

pub(super) fn multi_yw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "multi_yw";
    if values.len() != 10 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 10));
    }
    let n = foreign_dimension(heap, values, 1, SYMBOL, 1)?;
    let max_order = foreign_dimension(heap, values, 2, SYMBOL, 1)?;
    let series = foreign_dimension(heap, values, 3, SYMBOL, 1)?;
    let use_aic = foreign_scalar_integer(heap, values, 9, SYMBOL)? != 0;
    let lags = max_order + 1;
    let cube = series
        .checked_mul(series)
        .and_then(|v| v.checked_mul(lags))
        .ok_or(EvalError::TypeError("multi_yw workspace size overflow"))?;
    for i in [0, 4, 5, 6, 7] {
        let Some(RObject::Real(data)) = heap.object(values[i]) else {
            return Err(foreign_type_error(SYMBOL, i, "a double vector"));
        };
        require_foreign_length(SYMBOL, i, data.len(), if i == 7 { lags } else { cube })?;
    }
    let mut order = foreign_integer_arg(heap, values, 8, SYMBOL)?;
    require_foreign_length(SYMBOL, 8, order.len(), 1)?;
    let Some(RObject::Real(acf)) = heap.object(values[0]) else {
        return Err(foreign_type_error(SYMBOL, 0, "a double vector"));
    };
    let output =
        r_stats::mar_multi_burg::whittle(heap, &acf[..cube], n, series, max_order, use_aic)?;
    order[0] = output.order;
    let roots = heap.eval.eval_roots.frame();
    let mut updates = Vec::new();
    for (i, mut data) in [
        (4, output.coefficients),
        (5, output.partial),
        (6, output.variance),
        (7, output.aic),
    ] {
        if let Some(RObject::Real(original)) = heap.object(values[i]) {
            let tail = &original[data.len()..];
            heap.check_allocation(tail.len(), size_of::<f64>())?;
            data.extend_from_slice(tail);
        }
        let value = real_copyback(heap, values[i], data);
        roots.protect(value);
        updates.push((i, value));
    }
    let order = integer_copyback(heap, values[8], order);
    roots.protect(order);
    updates.push((8, order));
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

// stats/src/filter.c::acf0 accumulates the products in observation order.
// In particular, R's extended precision sum() changes downstream AR fits.
pub(in crate::primitives) fn acf(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[input, lag, correlation] = values else {
        return Err(incorrect_foreign_count("acf", values.len(), 3));
    };
    let invalid = || EvalError::TypeError("invalid acf routine arguments");
    let max_lag = usize::try_from(first_as_integer(heap, lag)).map_err(|_| invalid())?;
    let correlation = gnu_boolean_scalar(heap, interner, correlation)?;
    let length = match heap.object(input) {
        Some(RObject::Real(v)) => v.len(),
        Some(RObject::Integer(v) | RObject::Logical(v)) => v.len(),
        _ => return Err(invalid().into()),
    };
    let (rows, series) = if let Some(dim) = get_attrib(heap, interner, input, "dim") {
        let Some(RObject::Integer(dims)) = heap.object(dim) else {
            return Err(invalid().into());
        };
        let &[n, m] = dims.as_slice() else {
            return Err(invalid().into());
        };
        (
            usize::try_from(n).map_err(|_| invalid())?,
            usize::try_from(m).map_err(|_| invalid())?,
        )
    } else {
        (length, 1)
    };
    if rows.checked_mul(series) != Some(length)
        || series == 0
        || max_lag >= rows
        || max_lag >= i32::MAX as usize
    {
        return Err(invalid().into());
    }
    let lags = max_lag + 1;
    let cells = lags
        .checked_mul(series)
        .and_then(|v| v.checked_mul(series))
        .ok_or_else(invalid)?;
    let workspace = cells
        .checked_add(length)
        .and_then(|v| v.checked_add(series))
        .ok_or_else(invalid)?;
    if workspace > (256 << 20) / size_of::<f64>() {
        return Err(EvalError::TypeError("acf workspace exceeds 256 MiB").into());
    }
    heap.check_allocation(workspace, size_of::<f64>())?;
    let x = coerce_to_real_vec(heap, interner, input);
    let mut result = vec![f64::from_bits(r_core::object::NA_REAL_BITS); cells];
    for u in 0..series {
        for v in 0..series {
            for lag in 0..lags {
                heap.check_numerical_limits()?;
                let mut count = 0;
                let mut sum = 0.;
                for i in 0..rows - lag {
                    let a = x[rows * u + i + lag];
                    let b = x[rows * v + i];
                    if !a.is_nan() && !b.is_nan() {
                        sum = r_stats::blas_madd(a, b, sum);
                        count += 1;
                    }
                }
                if count != 0 {
                    result[lag + lags * (u + series * v)] = sum / (count + lag) as f64;
                }
            }
        }
    }
    if correlation {
        let diag = |u: usize| lags * (u + series * u);
        if rows == 1 {
            for u in 0..series {
                result[diag(u)] = 1.;
            }
        } else {
            let sd: Vec<_> = (0..series).map(|u| result[diag(u)].sqrt()).collect();
            for (index, block) in result.chunks_exact_mut(lags).enumerate() {
                let scale = sd[index % series] * sd[index / series];
                for value in block {
                    *value = (*value / scale).clamp(-1., 1.);
                }
            }
        }
    }
    let roots = heap.eval.eval_roots.frame();
    let out = heap.alloc(RObject::Real(result));
    roots.protect(out);
    let dim = heap.alloc(RObject::Integer(vec![
        lags as i32,
        series as i32,
        series as i32,
    ]));
    Ok(copy_with_attrib(heap, interner, out, "dim", dim)?)
}

/// stats/src/pacf.c artoma: seed the impulse response with the AR
/// coefficients and accumulate each lag's contribution in GNU order.
/// The C routine drops its final p+1 cells. Never allocate or update
/// that tail: its contributions cannot feed back into the requested lags.
pub(in crate::primitives) fn ar2ma(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[ar, count] = values else {
        return Err(incorrect_foreign_count("ar2ma", values.len(), 2));
    };
    let roots = heap.eval.eval_roots.frame();
    let ar = r_core::prim::materialize_operand(heap, ar)?;
    let p = vector_length(heap, ar).unwrap_or_default();
    heap.check_allocation(p, size_of::<f64>())?;
    let ar = roots.protect(coercion::coerce_double(
        heap,
        interner,
        ar,
        Some(caller_env),
    )?);
    let count = r_core::prim::materialize_operand(heap, count)?;
    let n = usize::try_from(first_as_integer(heap, count))
        .map_err(|_| EvalError::TypeError("invalid 'length' argument"))?;
    if n > (256 << 20) / size_of::<f64>() {
        return Err(EvalError::TypeError("ar2ma workspace exceeds 256 MiB").into());
    }
    heap.check_allocation(n, size_of::<f64>())?;
    let Some(RObject::Real(phi)) = heap.object(ar) else {
        return Err(EvalError::TypeError("invalid autoregressive coefficients").into());
    };
    let mut psi = vec![0.0; n];
    let seed = n.min(phi.len());
    if seed == 0 {
        return Ok(heap.alloc(RObject::Real(psi)));
    }
    psi[..seed].copy_from_slice(&phi[..seed]);
    for i in 0..n {
        let weight = psi[i];
        for (j, (lag, coefficient)) in psi[i + 1..].iter_mut().zip(phi).enumerate() {
            if j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            *lag += coefficient * weight;
        }
    }
    Ok(heap.alloc(RObject::Real(psi)))
}
