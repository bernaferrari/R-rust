//! Tukey's resistant line, stats/src/line.c. Group membership is by
//! abscissa threshold, so tied observations stay together at either cut.
use super::*;
use r_stats::blas_madd;

fn order(x: &mut [f64]) {
    // R_rsort places missing and NaN values last.
    x.sort_unstable_by(|a, b| {
        a.partial_cmp(b)
            .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
    });
}

// The reference takes a half sum of the two bounding order statistics,
// not a weighted quantile. The input is sorted and nonempty.
fn midpoint(x: &[f64], fraction: f64) -> f64 {
    let at = (x.len() - 1) as f64 * fraction;
    0.5 * (x[at.floor() as usize] + x[at.ceil() as usize])
}

fn group_median(
    x: &[f64],
    values: &[f64],
    work: &mut Vec<f64>,
    member: impl Fn(f64) -> bool,
) -> Result<f64, EvalError> {
    work.clear();
    for (&xi, &value) in x.iter().zip(values) {
        if member(xi) {
            work.push(value);
        }
    }
    if work.is_empty() {
        return Err(EvalError::TypeError("insufficient observations"));
    }
    order(work);
    Ok(midpoint(work, 0.5))
}

pub(in crate::primitives) fn fit(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [x, y, iterations, call] = arguments(values, "tukeyline")?;
    let n = vector_length(heap, x).unwrap_or(0);
    if n < 2 {
        return Err(EvalError::TypeError("insufficient observations").into());
    }
    let iterations = integer_arg(heap, names, iterations, env)?;
    prepare_real(heap, x)?;
    prepare_real(heap, y)?;
    let x = real_data(heap, x)?;
    let y = real_data(heap, y)?;
    if x.len() != n || y.len() != n {
        return Err(EvalError::TypeError("'x' and 'y' lengths differ").into());
    }
    check_size(heap, n, 2 * size_of::<f64>())?;
    let mut work = buffer(n)?;
    work.extend_from_slice(x);
    order(&mut work);
    let first = midpoint(&work, 1. / 3.);
    let last = midpoint(&work, 2. / 3.);
    let left = |v: f64| v <= first;
    let right = |v: f64| v >= last;
    let xl = group_median(x, x, &mut work, left)?;
    let xr = group_median(x, x, &mut work, right)?;

    let mut fit = buffer(n)?;
    fit.extend_from_slice(y);
    let mut slope = 0_f64;
    for iteration in 0..iterations {
        heap.check_numerical_limits()?;
        let yl = group_median(x, &fit, &mut work, left)?;
        let yr = group_median(x, &fit, &mut work, right)?;
        let old = slope;
        slope += (yr - yl) / (xr - xl);
        // After the first update the working response depends only on
        // the slope. An unchanged bit pattern is therefore a fixed point.
        if iteration > 0 && old.to_bits() == slope.to_bits() {
            break;
        }
        for i in 0..n {
            fit[i] = blas_madd(-slope, x[i], y[i]);
        }
    }
    order(&mut fit);
    let intercept = midpoint(&fit, 0.5);
    work.clear();
    for i in 0..n {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        fit[i] = blas_madd(slope, x[i], intercept);
        work.push(y[i] - fit[i]);
    }
    let roots = heap.eval.eval_roots.frame();
    let coefficients = roots.protect(heap.alloc(RObject::Real(vec![intercept, slope])));
    let residuals = roots.protect(heap.alloc(RObject::Real(work)));
    let fitted = roots.protect(heap.alloc(RObject::Real(fit)));
    named_list(
        heap,
        names,
        vec![
            ("call", call),
            ("coefficients", coefficients),
            ("residuals", residuals),
            ("fitted.values", fitted),
        ],
    )
}
