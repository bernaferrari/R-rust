//! Registered LOWESS (stats/src/lowess.c) and kernel smoothing
//! (stats/src/ksmooth.c). Public ordering and defaults live in R.
use super::*;
use r_core::object::{NA_INTEGER, NA_REAL_BITS};
use r_stats::blas_madd;

// asReal reads one element and reports conversion warnings in the caller.
fn real_arg(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: ValueId,
    env: ValueId,
) -> Result<f64, RSignal> {
    let Some(object) = heap.object(id) else {
        return Ok(f64::NAN);
    };
    if let Some(x) = real_elt(object, 0) {
        return Ok(x);
    }
    if let Some(x) = int_elt(object, 0) {
        return Ok(if x == NA_INTEGER { f64::NAN } else { x as f64 });
    }
    let Some(atom) = first_atom(object) else {
        return Ok(f64::NAN);
    };
    let roots = heap.eval.eval_roots.frame();
    let input = roots.protect(heap.alloc(atom));
    let result = coercion::coerce_double(heap, names, input, Some(env))?;
    Ok(first_real(heap, result).unwrap_or(f64::NAN))
}

// The pinned Darwin arm64 stats library computes its lowess.c moment
// sums in groups of eight: separate products, sequential additions, then
// a fused scalar remainder. With tied observations a rounding difference can
// change all subsequent robust fits. Other targets retain blas_madd.
fn moment(weights: &[f64], values: &[f64], term: impl Fn(f64) -> f64) -> f64 {
    let split = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        weights.len() / 8 * 8
    } else {
        0
    };
    let mut result = 0.;
    for (&w, &v) in weights[..split].iter().zip(values) {
        result += w * term(v);
    }
    for (&w, &v) in weights[split..].iter().zip(&values[split..]) {
        result = blas_madd(w, term(v), result);
    }
    result
}

// The innermost loop also scans past the nominal right endpoint to take
// all ties into account. A zero total weight retains the input observation.
struct Lowess<'a> {
    heap: &'a Heap,
    x: &'a [f64],
    y: &'a [f64],
}

impl Lowess<'_> {
    fn lowest(
        &self,
        i: usize,
        left: usize,
        right: usize,
        w: &mut [f64],
        robust: Option<&[f64]>,
    ) -> Result<f64, EvalError> {
        let x = self.x;
        let h = (x[i] - x[left]).max(x[right] - x[i]);
        let mut end = left;
        let mut sum = 0.;
        while end < x.len() {
            if end.is_multiple_of(4096) {
                self.heap.check_numerical_limits()?;
            }
            let distance = (x[end] - x[i]).abs();
            w[end] = 0.;
            if distance <= 0.999 * h {
                let mut weight = if distance <= 0.001 * h {
                    1.0
                } else {
                    let ratio = distance / h;
                    let t = 1.0 - ratio * ratio * ratio;
                    t * t * t
                };
                if let Some(rw) = robust {
                    weight *= rw[end];
                }
                w[end] = weight;
                sum += weight;
            } else if x[end] > x[i] {
                break;
            }
            end += 1;
        }
        if sum <= 0. {
            return Ok(self.y[i]);
        }
        let weights = &mut w[left..end];
        let local_x = &x[left..end];
        for v in weights.iter_mut() {
            *v /= sum;
        }
        if h > 0. {
            let mean = moment(weights, local_x, |v| v);
            let var = moment(weights, local_x, |v| {
                let d = v - mean;
                d * d
            });
            if var.sqrt() > 0.001 * (x[x.len() - 1] - x[0]) {
                let slope = (x[i] - mean) / var;
                for (u, &v) in weights.iter_mut().zip(local_x) {
                    *u *= blas_madd(slope, v - mean, 1.);
                }
            }
        }
        Ok(moment(weights, &self.y[left..end], |v| v))
    }

    fn fit(&self, f: f64, nsteps: i32, delta: f64) -> Result<Vec<f64>, EvalError> {
        let x = self.x;
        let n = x.len();
        check_size(self.heap, n, 3 * size_of::<f64>())?;
        let mut fit = buffer(n)?;
        fit.resize(n, 0.);
        if n == 1 {
            fit[0] = self.y[0];
            return Ok(fit);
        }
        let mut robust = buffer(n)?;
        let mut work = buffer(n)?;
        robust.resize(n, 0.);
        work.resize(n, 0.);
        let span = ((f * n as f64 + 1e-7) as usize).clamp(2, n);
        // A zero-based inclusive range avoids overflowing iter + 1.
        for step in 0..=nsteps {
            let (mut left, mut right) = (0, span - 1);
            let (mut last, mut i) = (0, 0);
            loop {
                self.heap.check_numerical_limits()?;
                while right + 1 < n && x[i] - x[left] > x[right + 1] - x[i] {
                    left += 1;
                    right += 1;
                }
                fit[i] = self.lowest(i, left, right, &mut work, (step > 0).then_some(&robust))?;
                if last + 1 < i {
                    let width = x[i] - x[last];
                    for j in last + 1..i {
                        let alpha = (x[j] - x[last]) / width;
                        fit[j] = blas_madd(alpha, fit[i], (1. - alpha) * fit[last]);
                    }
                }
                last = i;
                let cut = x[last] + delta;
                let mut next = i + 1;
                while next < n {
                    if x[next] > cut {
                        break;
                    }
                    if x[next] == x[last] {
                        fit[next] = fit[last];
                        last = next;
                    }
                    next += 1;
                }
                if last == n - 1 {
                    break;
                }
                i = (last + 1).max(next - 1);
            }
            if step == nsteps {
                break;
            }
            let mut scale = 0.;
            for ((res, &y), &fitted) in work.iter_mut().zip(self.y).zip(&fit) {
                *res = (y - fitted).abs();
                scale += *res;
            }
            // Select the middle residuals in-place. Reusing the two scratch
            // vectors avoids sorting and allocating on every robust pass.
            robust.copy_from_slice(&work);
            let (below, middle, _) = robust.select_nth_unstable_by(n / 2, f64::total_cmp);
            let cmad = if n.is_multiple_of(2) {
                let lower = below
                    .iter()
                    .copied()
                    .max_by(f64::total_cmp)
                    .unwrap_or(*middle);
                3. * (*middle + lower)
            } else {
                6. * *middle
            };
            if cmad < 1e-7 * (scale / n as f64) {
                break;
            }
            for (weight, &r) in robust.iter_mut().zip(&work) {
                *weight = if r <= 0.001 * cmad {
                    1.
                } else if r <= 0.999 * cmad {
                    let t = r / cmad;
                    let u = 1. - t * t;
                    u * u
                } else {
                    0.
                };
            }
        }
        Ok(fit)
    }
}

pub(in crate::primitives) fn lowess(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [x, y, span, iterations, delta] = arguments(values, "lowess")?;
    let n = vector_length(heap, x).unwrap_or(0);
    if n == 0
        || n > i32::MAX as usize
        || vector_length(heap, y).unwrap_or(0) < n
        || r_core::prim::type_name(heap, x) != "double"
        || r_core::prim::type_name(heap, y) != "double"
    {
        return Err(EvalError::TypeError("invalid input").into());
    }
    let f = real_arg(heap, names, span, env)?;
    if !f.is_finite() || f <= 0. {
        return Err(EvalError::TypeError("'f' must be finite and > 0").into());
    }
    let iter = integer_arg(heap, names, iterations, env)?;
    if iter < 0 {
        return Err(EvalError::TypeError("'iter' must be finite and >= 0").into());
    }
    let delta = real_arg(heap, names, delta, env)?;
    if !delta.is_finite() || delta < 0. {
        return Err(EvalError::TypeError("'delta' must be finite and > 0").into());
    }
    materialize_operand(heap, x)?;
    materialize_operand(heap, y)?;
    let kernel = Lowess {
        heap,
        x: real_data(heap, x)?,
        y: real_data(heap, y)?,
    };
    let fit = kernel.fit(f, iter, delta)?;
    Ok(heap.alloc(RObject::Real(fit)))
}

fn doubles(heap: &mut Heap, names: &mut SymbolInterner, id: ValueId, env: ValueId) -> EvalResult {
    if r_core::prim::type_name(heap, id) == "double" {
        return materialize_operand(heap, id);
    }
    check_size(heap, vector_length(heap, id).unwrap_or(0), size_of::<f64>())?;
    let result = coercion::coerce_double(heap, names, id, Some(env))?;
    copy_shallow_attributes(heap, id, result);
    materialize_operand(heap, result)
}

pub(in crate::primitives) fn ksmooth(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [x, y, points, kind, bw] = arguments(values, "ksmooth")?;
    let kind = integer_arg(heap, names, kind, env)?;
    let bw = real_arg(heap, names, bw, env)?;
    let (width, cutoff) = match kind {
        1 => (0.5 * bw, 0.5 * bw),
        2 => {
            let sd = 0.3706506 * bw;
            (sd, 4. * sd)
        }
        _ => (bw, 0.),
    };
    let roots = heap.eval.eval_roots.frame();
    let x = roots.protect(doubles(heap, names, x, env)?);
    let y = roots.protect(doubles(heap, names, y, env)?);
    let points = roots.protect(doubles(heap, names, points, env)?);
    let x = real_data(heap, x)?;
    let y = real_data(heap, y)?;
    let xp = real_data(heap, points)?;
    if y.len() < x.len() {
        return Err(EvalError::TypeError("invalid input").into());
    }
    check_size(heap, xp.len(), size_of::<f64>())?;
    let mut yp = buffer(xp.len())?;
    let mut first = 0;
    if let Some(&start) = xp.first() {
        while first < x.len() && x[first] < start - cutoff {
            if first.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            first += 1;
        }
    }
    for &target in xp {
        heap.check_numerical_limits()?;
        let mut num = 0.;
        let mut den = 0.;
        let start = first;
        for i in start..x.len() {
            if i.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            if x[i] < target - cutoff {
                first = i;
                continue;
            }
            if x[i] > target + cutoff {
                break;
            }
            let weight = match kind {
                1 => 1.,
                2 => {
                    let u = (x[i] - target).abs() / width;
                    (-0.5 * u * u).exp()
                }
                _ => 0.,
            };
            num = blas_madd(weight, y[i], num);
            den += weight;
        }
        yp.push(if den > 0. {
            num / den
        } else {
            f64::from_bits(NA_REAL_BITS)
        });
    }
    let output = roots.protect(heap.alloc(RObject::Real(yp)));
    named_list(heap, names, vec![("x", points), ("y", output)])
}
