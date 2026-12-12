//! Registered .Call routines from stats/src/{pacf,isoreg,hclust-utils}.c.
//! The public wrappers supply defaults and labels. Direct calls still need
//! type, dimension, and workspace validation before entering the kernels.
use super::*;
use r_core::altrep::{int_elt, real_elt};

fn arguments<const N: usize>(values: &[ValueId], name: &str) -> Result<[ValueId; N], RSignal> {
    values.try_into().map_err(|_| {
        EvalError::Condition(format!(
            "Incorrect number of arguments ({}), expecting {N} for '{name}'",
            values.len()
        ))
        .into()
    })
}

fn too_large() -> EvalError {
    EvalError::TypeError("allocation is too large")
}

fn check_size(heap: &Heap, n: usize, bytes: usize) -> Result<(), EvalError> {
    heap.check_numerical_limits()?;
    heap.check_allocation(n, bytes)?;
    // Use the same uncapped-host fallback as the stats simulation adapters.
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / bytes {
        return Err(too_large());
    }
    Ok(())
}

fn buffer<T>(n: usize) -> Result<Vec<T>, EvalError> {
    let mut data = Vec::new();
    data.try_reserve_exact(n).map_err(|_| too_large())?;
    Ok(data)
}

fn real_data(heap: &Heap, id: ValueId) -> Result<&[f64], EvalError> {
    if let Some(RObject::Real(x)) = heap.object(id) {
        Ok(x)
    } else {
        Err(EvalError::Condition(format!(
            "REAL() can only be applied to a 'numeric', not a '{}'",
            r_core::prim::type_name(heap, id)
        )))
    }
}

fn prepare_real(heap: &mut Heap, id: ValueId) -> Result<(), RSignal> {
    if r_core::prim::type_name(heap, id) == "double" {
        materialize_operand(heap, id)?;
    }
    real_data(heap, id)?;
    Ok(())
}

// asInteger reads only the first element, even on a compact vector.
fn lag_max(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: ValueId,
    env: ValueId,
) -> Result<usize, RSignal> {
    let invalid = || EvalError::TypeError("invalid value of lag.max");
    let obj = heap.object(id).ok_or_else(invalid)?;
    let lag = if let Some(n) = int_elt(obj, 0) {
        n
    } else {
        let atom = match obj {
            RObject::String(v) if !v.is_empty() => RObject::String(vec![v[0]]),
            RObject::Complex(v) if !v.is_empty() => RObject::Complex(vec![v[0]]),
            RObject::Raw(v) if !v.is_empty() => RObject::Raw(vec![v[0]]),
            _ => RObject::Real(vec![real_elt(obj, 0).ok_or_else(invalid)?]),
        };
        let roots = heap.eval.eval_roots.frame();
        let value = roots.protect(heap.alloc(atom));
        let converted = coerce_integer(heap, names, value, env)?;
        coercion::first_as_integer(heap, converted)
    };
    if lag <= 0 {
        return Err(invalid().into());
    }
    Ok(lag as usize)
}

pub(super) fn arma_to_ma(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [ar, ma, lag] = arguments(values, "ARMAtoMA")?;
    let n = lag_max(heap, names, lag, env)?;
    prepare_real(heap, ar)?;
    prepare_real(heap, ma)?;
    let phi = real_data(heap, ar)?;
    let theta = real_data(heap, ma)?;
    check_size(heap, n, size_of::<f64>())?;
    let mut psi: Vec<f64> = buffer(n)?;
    for i in 0..n {
        let mut sum = theta.get(i).copied().unwrap_or(0.0);
        for (j, &coef) in phi.iter().take(i + 1).enumerate() {
            if j != 0 && j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            sum = r_stats::blas_madd(coef, if i == j { 1.0 } else { psi[i - j - 1] }, sum);
        }
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        psi.push(sum);
    }
    Ok(heap.alloc(RObject::Real(psi)))
}

pub(super) fn isoreg(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let [y] = arguments(values, "isoreg")?;
    if y == ValueId::NIL {
        return Err(EvalError::TypeError("LENGTH or similar applied to NULL object").into());
    }
    let input = if vector_length(heap, y) == Some(0) {
        &[][..]
    } else {
        prepare_real(heap, y)?;
        real_data(heap, y)?
    };
    let n = input.len();
    if n > i32::MAX as usize {
        return Err(too_large().into());
    }
    check_size(heap, n + 1, 2 * size_of::<f64>() + size_of::<i32>())?;
    let mut yc = buffer(n + 1)?;
    let mut total = 0.0;
    yc.push(total);
    for (i, &value) in input.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        total += value;
        yc.push(total);
    }
    if !total.is_finite() {
        let value = if total.is_nan() {
            "nan"
        } else if total.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        };
        return Err(
            EvalError::Condition(format!("non-finite sum(y) == {value} is not allowed")).into(),
        );
    }
    // The first minimum slope determines the next knot. GNU keeps separate
    // knots on ties and uses the rounded cumulative sums for every slope.
    let mut yf = buffer(n)?;
    let mut knots = buffer(n)?;
    let mut start = 0;
    while start < n {
        heap.check_numerical_limits()?;
        let mut slope = f64::INFINITY;
        let mut end = start + 1;
        for i in start + 1..=n {
            if i.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let candidate = (yc[i] - yc[start]) / (i - start) as f64;
            if candidate < slope {
                slope = candidate;
                end = i;
            }
        }
        yf.resize(end, slope);
        knots.push(end as i32);
        start = end;
    }
    let roots = heap.eval.eval_roots.frame();
    let yc = roots.protect(heap.alloc(RObject::Real(yc)));
    let yf = roots.protect(heap.alloc(RObject::Real(yf)));
    let knots = roots.protect(heap.alloc(RObject::Integer(knots)));
    named_list(
        heap,
        names,
        vec![("y", y), ("yc", yc), ("yf", yf), ("iKnots", knots)],
    )
}

fn integers(heap: &mut Heap, names: &mut SymbolInterner, id: ValueId, env: ValueId) -> EvalResult {
    let id = materialize_operand(heap, id)?;
    if matches!(heap.object(id), Some(RObject::Integer(_))) {
        return Ok(id);
    }
    check_size(heap, vector_length(heap, id).unwrap_or(0), size_of::<i32>())?;
    coerce_integer(heap, names, id, env)
}

fn invalid_tree() -> EvalError {
    EvalError::TypeError("invalid 'tree' ('merge' component)")
}

pub(super) fn cutree(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [merge, which] = arguments(values, "cutree")?;
    let Some(RObject::Integer(dim)) =
        get_attrib(heap, names, merge, "dim").and_then(|dim| heap.object(dim))
    else {
        return Err(invalid_tree().into());
    };
    let &[rows, 2] = dim.as_slice() else {
        return Err(invalid_tree().into());
    };
    let n = usize::try_from(rows.checked_add(1).ok_or_else(invalid_tree)?)
        .map_err(|_| invalid_tree())?;
    if n == 0 {
        return Err(invalid_tree().into());
    }
    let roots = heap.eval.eval_roots.frame();
    let merge = roots.protect(integers(heap, names, merge, env)?);
    let which = roots.protect(integers(heap, names, which, env)?);
    let (Some(RObject::Integer(merge)), Some(RObject::Integer(which))) =
        (heap.object(merge), heap.object(which))
    else {
        return Err(invalid_tree().into());
    };
    if merge.len() != 2 * (n - 1) {
        return Err(invalid_tree().into());
    }
    let columns = i32::try_from(which.len()).map_err(|_| too_large())?;
    if which.iter().any(|&k| k < 1 || k > n as i32) {
        return Err(
            EvalError::Condition(format!("elements of 'k' must be between 1 and {n}")).into(),
        );
    }
    let cells = n.checked_mul(which.len()).ok_or_else(too_large)?;
    let nodes = 2 * n - 1;
    let bytes = cells
        .checked_mul(size_of::<i32>())
        .and_then(|x| x.checked_add(nodes.checked_mul(size_of::<usize>() + size_of::<i32>())?))
        .ok_or_else(too_large)?;
    check_size(heap, bytes, 1)?;
    let mut result = buffer(cells)?;
    result.resize(cells, 0i32);
    let mut parent: Vec<usize> = buffer(nodes)?;
    parent.extend(0..nodes);
    let mut labels = buffer(nodes)?;
    labels.resize(nodes, 0i32);
    // Each leaf or earlier merge can be consumed once. Restrict references
    // to live roots so malformed trees can neither cycle nor index past n.
    for step in 0..n {
        heap.check_numerical_limits()?;
        if step > 0 {
            let node = n + step - 1;
            for child in [merge[step - 1], merge[n + step - 2]] {
                let id = if child < 0 {
                    let leaf = child.unsigned_abs() as usize - 1;
                    if leaf >= n {
                        return Err(invalid_tree().into());
                    }
                    leaf
                } else {
                    if child == 0 || child as usize >= step {
                        return Err(invalid_tree().into());
                    }
                    n + child as usize - 1
                };
                if parent[id] != id {
                    return Err(invalid_tree().into());
                }
                parent[id] = node;
            }
        }
        let mut previous: Option<usize> = None;
        for (col, &k) in which.iter().enumerate() {
            if k as usize != n - step {
                continue;
            }
            let offset = col * n;
            if let Some(first) = previous {
                result.copy_within(first..first + n, offset);
                continue;
            }
            previous = Some(offset);
            labels.fill(0);
            let mut count = 0;
            for (leaf, slot) in result[offset..offset + n].iter_mut().enumerate() {
                if leaf.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                let mut id = leaf;
                while parent[id] != id {
                    parent[id] = parent[parent[id]];
                    id = parent[id];
                }
                if labels[id] == 0 {
                    count += 1;
                    labels[id] = count;
                }
                *slot = labels[id];
            }
        }
    }
    let out = roots.protect(heap.alloc(RObject::Integer(result)));
    let dim = roots.protect(heap.alloc(RObject::Integer(vec![n as i32, columns])));
    arithmetic::install_attribute_in_place(heap, names, out, "dim", dim);
    Ok(out)
}
