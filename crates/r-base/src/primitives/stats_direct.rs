//! Registered .Call routines from the stats package.
//! The public wrappers supply defaults and labels. Direct calls still need
//! type, dimension, and workspace validation before entering the kernels.
use super::*;

pub(super) mod bandwidth;
pub(super) mod brent;
pub(super) mod smooth;
pub(super) mod tukeyline;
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

fn first_atom(object: &RObject) -> Option<RObject> {
    match object {
        RObject::String(v) => Some(RObject::String(vec![*v.first()?])),
        RObject::Complex(v) => Some(RObject::Complex(vec![*v.first()?])),
        RObject::Raw(v) => Some(RObject::Raw(vec![*v.first()?])),
        _ => Some(RObject::Real(vec![real_elt(object, 0)?])),
    }
}

// asReal reads one element and reports conversion warnings in the caller.
fn real_arg(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: ValueId,
    env: ValueId,
) -> Result<f64, RSignal> {
    use r_core::object::{NA_INTEGER, NA_REAL_BITS};
    let na = f64::from_bits(NA_REAL_BITS);
    let Some(object) = heap.object(id) else {
        return Ok(na);
    };
    if let Some(x) = real_elt(object, 0) {
        return Ok(x);
    }
    if let Some(x) = int_elt(object, 0) {
        return Ok(if x == NA_INTEGER { na } else { x as f64 });
    }
    let Some(atom) = first_atom(object) else {
        return Ok(na);
    };
    let roots = heap.eval.eval_roots.frame();
    let input = roots.protect(heap.alloc(atom));
    let result = coercion::coerce_double(heap, names, input, Some(env))?;
    Ok(first_real(heap, result).unwrap_or(na))
}

// asInteger reads only the first element, even on a compact vector.
fn integer_arg(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: ValueId,
    env: ValueId,
) -> Result<i32, RSignal> {
    let Some(obj) = heap.object(id) else {
        return Ok(r_core::object::NA_INTEGER);
    };
    if let Some(n) = int_elt(obj, 0) {
        return Ok(n);
    }
    let Some(atom) = first_atom(obj) else {
        return Ok(r_core::object::NA_INTEGER);
    };
    let roots = heap.eval.eval_roots.frame();
    let value = roots.protect(heap.alloc(atom));
    let converted = coerce_integer(heap, names, value, env)?;
    Ok(coercion::first_as_integer(heap, converted))
}

pub(super) fn arma_to_ma(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [ar, ma, lag] = arguments(values, "ARMAtoMA")?;
    let n = integer_arg(heap, names, lag, env)?;
    if n <= 0 {
        return Err(EvalError::TypeError("invalid value of lag.max").into());
    }
    let n = n as usize;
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

// stats/src/dblcen.c modifies its argument, including aliases, and keeps
// the input attributes. Compute both sets of means before publishing the
// result, so a failed allocation or cancellation cannot leave half a matrix.
pub(super) fn double_centre(
    heap: &mut Heap,
    names: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let [matrix] = arguments(values, "DoubleCentre")?;
    prepare_real(heap, matrix)?;
    let x = real_data(heap, matrix)?;
    let invalid = || EvalError::TypeError("invalid matrix dimensions");
    let n = match get_attrib(heap, names, matrix, "dim") {
        None => x.len(),
        Some(dim) => heap
            .object(dim)
            .and_then(|d| int_elt(d, 0))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?,
    };
    if n == 0 {
        return Ok(matrix);
    }
    // GNU uses nrows(A) for both dimensions. Check the full extent
    // before touching data, even when a direct caller bypasses cmdscale.
    let size = n.checked_mul(n).ok_or_else(invalid)?;
    let x = x.get(..size).ok_or_else(invalid)?;
    check_size(heap, n, 2 * size_of::<f64>())?;
    let mut rows = buffer(n)?;
    rows.resize(n, 0.);
    let mut cols = buffer(n)?;

    // Accumulate in ordinary binary64, first across rows, then down
    // columns after subtracting each row mean. Combining these means
    // into one subtraction changes the small eigenvalues of the result.
    for column in x.chunks_exact(n) {
        heap.check_numerical_limits()?;
        for (sum, &value) in rows.iter_mut().zip(column) {
            *sum += value;
        }
    }
    for mean in &mut rows {
        *mean /= n as f64;
    }
    for column in x.chunks_exact(n) {
        heap.check_numerical_limits()?;
        let mut sum = 0.;
        for (&value, &row) in column.iter().zip(&rows) {
            sum += value - row;
        }
        cols.push(sum / n as f64);
    }
    heap.check_numerical_limits()?;
    let Some(RObject::Real(x)) = heap.object_mut(matrix) else {
        return Err(invalid().into());
    };
    for (column, col) in x[..size].chunks_exact_mut(n).zip(cols) {
        for (value, &row) in column.iter_mut().zip(&rows) {
            *value = (*value - row) - col;
        }
    }
    Ok(matrix)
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

// random.c reads only the first element of n. Do not expand a compact
// count vector, or let the primitive's stricter scalar requirement leak.
pub(super) fn r2dtable(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [n, r, c] = arguments(values, "r2dtable")?;
    for (id, minimum) in [(n, 1), (r, 2), (c, 2)] {
        if r_core::prim::type_name(heap, id) != "integer"
            || is_factor(heap, names, id)
            || vector_length(heap, id).unwrap_or(0) < minimum
        {
            return Err(EvalError::TypeError("invalid arguments").into());
        }
    }
    let count = heap
        .object(n)
        .and_then(|v| int_elt(v, 0))
        .ok_or(EvalError::TypeError("invalid arguments"))?;
    r_stats::r2dtable_native(heap, names, env, count, r, c)
}

// stats/src/random.c::do_rmultinom. Unlike random1/2/3, a vector of
// sample counts contributes only its first element, not its length.
pub(super) fn rmultinom(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [n, size, prob] = arguments(values, "rmultinom")?;
    let n = integer_arg(heap, names, n, env)?;
    let size = integer_arg(heap, names, size, env)?;
    let draws =
        usize::try_from(n).map_err(|_| EvalError::TypeError("invalid first argument 'n'"))?;
    if size < 0 {
        return Err(EvalError::TypeError("invalid second argument 'size'").into());
    }
    let roots = heap.eval.eval_roots.frame();
    let labels = roots.protect(attributes::raw_names(heap, names, prob)?);
    let source = if r_core::prim::type_name(heap, prob) == "double" {
        prob
    } else {
        check_size(
            heap,
            vector_length(heap, prob).unwrap_or(0),
            size_of::<f64>(),
        )?;
        roots.protect(coercion::coerce_double(heap, names, prob, Some(env))?)
    };
    materialize_operand(heap, source)?;
    let k = real_data(heap, source)?.len();
    let rows = i32::try_from(k).map_err(|_| too_large())?;
    let scratch = k.checked_mul(2 * size_of::<f64>()).ok_or_else(too_large)?;
    check_size(heap, scratch, 1)?;
    let _charge = heap.reserve_workspace(scratch)?;
    let mut probabilities = buffer(k)?;
    let mut total = 0.;
    // FixupProb uses ordinary binary64 accumulation. The per-column
    // sampler subsequently uses compensated summation (PR 18693).
    for (i, &p) in real_data(heap, source)?.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        if !p.is_finite() {
            return Err(EvalError::TypeError("NA in probability vector").into());
        }
        if p < 0. {
            return Err(EvalError::TypeError("negative probability").into());
        }
        total += p;
        probabilities.push(p);
    }
    if total == 0. {
        return Err(EvalError::TypeError("no positive probabilities").into());
    }
    if draws != 0 && !total.is_finite() {
        return Err(EvalError::TypeError("rbinom: probability sum should be 1, but is 0").into());
    }
    for p in &mut probabilities {
        *p /= total;
    }
    let cells = k.checked_mul(draws).ok_or_else(too_large)?;
    check_size(heap, cells, size_of::<i32>())?;
    let mut output = buffer(cells)?;
    let mut column = buffer(k)?;
    column.resize(k, 0.);
    r_core::rng::import_random_seed(heap, names)?;
    for _ in 0..draws {
        heap.check_numerical_limits()?;
        let rng = &mut heap.rng;
        r_math::dist::multinom::rmultinom_inner(
            &mut || rng.unif(),
            &mut heap.math,
            size,
            &probabilities,
            &mut column,
        );
        output.extend(column.iter().map(|&x| x as i32));
    }
    r_core::rng::sync_random_seed(heap, names);
    let result = roots.protect(heap.alloc(RObject::Integer(output)));
    let dims = roots.protect(heap.alloc(RObject::Integer(vec![rows, n])));
    arithmetic::install_attribute_in_place(heap, names, result, "dim", dims);
    if labels != ValueId::NIL {
        let dimnames = roots.protect(heap.alloc(RObject::List(vec![labels, ValueId::NIL])));
        arithmetic::install_attribute_in_place(heap, names, result, "dimnames", dimnames);
    }
    Ok(result)
}
