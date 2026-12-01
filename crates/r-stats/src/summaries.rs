//! Statistical summaries — covariance, correlation, quantiles, median
//! absolute deviation, and weighted means.

use r_core::eval::{EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args, reals_of_value};

/// Extract finite pairs from two equal-length numeric vectors — the
/// complete-case discipline cor and cov share exactly as GNU's
/// default use="everything" treats NA by propagation.
pub fn finite_pairs(xs: &[f64], ys: &[f64]) -> Vec<(f64, f64)> {
    xs.iter()
        .copied()
        .zip(ys.iter().copied())
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect()
}

/// cov(x, y) — GNU's sample covariance exactly: centered cross
/// products over n-1, with cov(x) the variance exactly as var.
pub fn cov_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "y"])?;
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let ys = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) => v,
        None => xs.clone(),
    };
    if xs.len() < 2 || ys.len() != xs.len() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let pairs = finite_pairs(&xs, &ys);
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let cross: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    Ok(heap.alloc(RObject::Real(vec![cross / (n - 1.0)])))
}

/// cor(x, y) — Pearson exactly as GNU: covariance over the product
/// of standard deviations computed on the same complete pairs.
pub fn cor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "y"])?;
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let ys = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) => v,
        None => xs.clone(),
    };
    let pairs = finite_pairs(&xs, &ys);
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let cross: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let vx: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.0 - mx)).sum();
    let vy: f64 = pairs.iter().map(|p| (p.1 - my) * (p.1 - my)).sum();
    let denom = (vx * vy).sqrt();
    let answer = if denom == 0.0 {
        f64::NAN
    } else {
        cross / denom
    };
    Ok(heap.alloc(RObject::Real(vec![answer])))
}

/// quantile(x, probs) — GNU's type 7 exactly as the default: linear
/// interpolation at h = 1 + (n-1)p, type 7 being the continuous
/// mode of Hyndman and Fan's taxonomy.
pub fn quantile_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "probs", "na.rm", "names"],
    )?;
    let mut xs: Vec<f64> = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.is_finite())
        .collect();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let probs = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) if !v.is_empty() => v,
        _ => vec![0.0, 0.25, 0.5, 0.75, 1.0],
    };
    let n = xs.len() as f64;
    let out: Vec<f64> = probs
        .iter()
        .map(|p| {
            let h = 1.0 + (n - 1.0) * p;
            let lo = h.floor().max(1.0).min(n) as usize;
            let hi = (lo + 1).min(n as usize);
            let frac = h - lo as f64;
            let xlo = xs[lo - 1];
            let xhi = xs[hi - 1];
            xlo + frac * (xhi - xlo)
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    // the names flag exactly as GNU arranges — FALSE strips the percent
    // labels entirely
    let want_names = match slots[3].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::Logical(x)) => x.first().copied().unwrap_or(1) != 0,
        Some(RObject::Real(x)) => x.first().copied().unwrap_or(1.0) != 0.0,
        None => true,
        _ => true,
    };
    if !want_names {
        return Ok(result);
    }
    // GNU names every quantile with its percent — integer percents print
    // bare exactly as format(100*p) trims trailing zeros.
    let names: Vec<_> = probs
        .iter()
        .map(|p| {
            let pct = 100.0 * p;
            let text = if pct.fract() == 0.0 && pct.abs() < 1e15 {
                format!("{}%", pct as i64)
            } else {
                let mut t = format!("{:.7}", pct);
                while t.contains('.') && t.ends_with('0') {
                    t.pop();
                }
                if t.ends_with('.') {
                    t.pop();
                }
                format!("{}%", t)
            };
            interner.intern_string(&text)
        })
        .collect();
    let names_val = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_val).map_err(RSignal::Error)
}

/// mad(x, center, constant) — GNU's median absolute deviation exactly:
/// constant times the median of absolute deviations from center,
/// center defaulting to the median itself.
pub fn mad_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "center", "constant"],
    )?;
    let xs: Vec<f64> = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.is_finite())
        .collect();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let median_of = |values: &mut Vec<f64>| -> f64 {
        values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = values.len();
        if n % 2 == 1 {
            values[n / 2]
        } else {
            (values[n / 2 - 1] + values[n / 2]) / 2.0
        }
    };
    let center = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or_else(|| median_of(&mut xs.clone()));
    let constant = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.4826);
    let mut devs: Vec<f64> = xs.iter().map(|x| (x - center).abs()).collect();
    let mad = median_of(&mut devs);
    Ok(heap.alloc(RObject::Real(vec![constant * mad])))
}

/// weighted.mean(x, w) — GNU's weighted average exactly: weights
/// recycle against x, zero total weight answers NaN.
pub fn weighted_mean_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "w"])?;
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let ws = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) if !v.is_empty() => v,
        _ => vec![1.0; xs.len()],
    };
    let mut total = 0.0;
    let mut weight = 0.0;
    for i in 0..xs.len() {
        let w = ws[i % ws.len()];
        if xs[i].is_finite() && w.is_finite() {
            total += xs[i] * w;
            weight += w;
        }
    }
    let answer = if weight == 0.0 {
        f64::NAN
    } else {
        total / weight
    };
    Ok(heap.alloc(RObject::Real(vec![answer])))
}
