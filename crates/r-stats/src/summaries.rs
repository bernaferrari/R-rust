//! Statistical summaries — covariance, correlation, quantiles, median
//! absolute deviation, and weighted means.

use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_REAL_BITS, RObject};
use r_core::prim::{eval_matched_args, logical_scalar, reals_of_value};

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

/// Order statistics and interpolation for GNU's nine quantile types.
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
        &["x", "probs", "na.rm", "names", "type", "fuzz"],
    )?;
    let kind = match slots[4] {
        Some(value) => match reals_of_value(heap, value).ok().as_deref() {
            Some([kind]) if (1.0..=9.0).contains(kind) && kind.fract() == 0.0 => *kind as u8,
            _ => return Err(EvalError::TypeError("'type' must be an integer in 1..9").into()),
        },
        None => 7,
    };
    let fuzz = match slots[5] {
        Some(value) => match reals_of_value(heap, value).ok().as_deref() {
            Some([fuzz]) if fuzz.is_finite() && *fuzz >= 0.0 => *fuzz,
            _ => return Err(EvalError::TypeError("'fuzz' must be finite and non-negative").into()),
        },
        None if kind == 7 => 0.0,
        None => 4.0 * f64::EPSILON,
    };
    let input = slots[0].ok_or(EvalError::TypeError("quantile requires 'x'"))?;
    let mut values = if input == ValueId::NIL {
        Vec::new()
    } else {
        reals_of_value(heap, input)?
    };
    if slots[2].is_some_and(|flag| logical_scalar(heap, flag)) {
        values.retain(|value| !value.is_nan());
    } else if values.iter().any(|value| value.is_nan()) {
        return Err(EvalError::TypeError(
            "missing values and NaN's not allowed if 'na.rm' is FALSE",
        )
        .into());
    }
    values.sort_by(|a, b| a.partial_cmp(b).expect("missing values were removed"));
    let probs = match slots[1] {
        Some(value) if value == ValueId::NIL => Vec::new(),
        Some(value) => reals_of_value(heap, value)?,
        None => vec![0.0, 0.25, 0.5, 0.75, 1.0],
    };
    let eps = 100.0 * f64::EPSILON;
    if probs
        .iter()
        .any(|&p| !p.is_nan() && !(-eps..=1.0 + eps).contains(&p))
    {
        return Err(EvalError::TypeError("'probs' outside [0,1]").into());
    }
    let result: Vec<f64> = probs
        .iter()
        .map(|&p| {
            if p.is_nan() {
                return p;
            }
            if values.is_empty() {
                return f64::from_bits(NA_REAL_BITS);
            }
            let n = values.len() as f64;
            let p = p.clamp(0.0, 1.0);
            let floor_fuzz = |index: f64| (index * (1.0 + fuzz)).floor();
            let (j, h, upper) = if kind == 7 {
                let index = 1.0 + (n - 1.0) * p;
                let j = floor_fuzz(index);
                (j, index - j, index.ceil())
            } else {
                let index = match kind {
                    1 | 2 => n * p,
                    3 => n * p - 0.5,
                    _ => {
                        let (a, b) = match kind {
                            4 => (0.0, 1.0),
                            5 => (0.5, 0.5),
                            6 => (0.0, 0.0),
                            8 => (1.0 / 3.0, 1.0 / 3.0),
                            _ => (3.0 / 8.0, 3.0 / 8.0),
                        };
                        a + p * (n + 1.0 - a - b)
                    }
                };
                let j = floor_fuzz(index);
                let delta = index - j;
                let h = match kind {
                    1 => u8::from(index > j) as f64,
                    2 => {
                        if index > j {
                            1.0
                        } else {
                            0.5
                        }
                    }
                    3 => u8::from(index != j || j % 2.0 != 0.0) as f64,
                    _ if delta.abs() < fuzz => 0.0,
                    _ => delta,
                };
                (j, h, j + 1.0)
            };
            let lower = values[j.clamp(1.0, n) as usize - 1];
            let upper = values[upper.clamp(1.0, n) as usize - 1];
            if h == 1.0 {
                upper
            } else if h > 0.0 && h < 1.0 && lower != upper {
                (1.0 - h) * lower + h * upper
            } else {
                lower
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(result)))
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

/// weighted.mean(x, w, ..., na.rm) — GNU weighted.mean.default's exact
/// arithmetic behavior. Missing weights use the unweighted sum/length
/// branch; explicit weights must match x in length, na.rm filters only x
/// missingness (never w), zero-weight products are excluded, and missing
/// weights propagate exactly as GNU's `(x * w)[w != 0]` expression does.
pub fn weighted_mean_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "w", "na.rm"])?;
    let mut xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let na_rm = slots[2].is_some_and(|v| logical_scalar(heap, v));
    if slots[1].is_none() {
        if na_rm {
            xs.retain(|x| !x.is_nan());
        }
        if xs.is_empty() {
            return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
        }
        if xs.iter().any(|x| r_core::object::is_na_real(*x)) {
            return Ok(heap.alloc(RObject::Real(vec![f64::from_bits(NA_REAL_BITS)])));
        }
        let total: f64 = xs.iter().sum();
        return Ok(heap.alloc(RObject::Real(vec![total / xs.len() as f64])));
    }

    let mut ws = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    if ws.len() != xs.len() {
        return Err(
            EvalError::Condition("'x' and 'w' must have the same length".to_string()).into(),
        );
    }
    if na_rm {
        let mut kept_x = Vec::with_capacity(xs.len());
        let mut kept_w = Vec::with_capacity(ws.len());
        for (x, w) in xs.iter().copied().zip(ws.iter().copied()) {
            if !x.is_nan() {
                kept_x.push(x);
                kept_w.push(w);
            }
        }
        xs = kept_x;
        ws = kept_w;
    }

    let mut numerator = 0.0;
    let mut denominator = 0.0;
    let mut numerator_na = false;
    let mut denominator_na = false;
    for (x, w) in xs.iter().copied().zip(ws.iter().copied()) {
        if r_core::object::is_na_real(w) {
            denominator_na = true;
            // R's NA comparison in the index contributes an NA product.
            numerator_na = true;
        } else if w.is_nan() {
            denominator += w;
            numerator += x * w;
        } else {
            denominator += w;
            if w != 0.0 {
                let product = x * w;
                if r_core::object::is_na_real(product) {
                    numerator_na = true;
                } else {
                    numerator += product;
                }
            }
        }
    }
    let answer = if numerator_na || denominator_na {
        f64::from_bits(NA_REAL_BITS)
    } else {
        numerator / denominator
    };
    Ok(heap.alloc(RObject::Real(vec![answer])))
}
