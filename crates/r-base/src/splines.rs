// SPDX-License-Identifier: GPL-2.0-or-later
#![allow(clippy::needless_range_loop)]
//! GNU stats' cubic spline coefficient and evaluation lattice.
//!
//! This is a transliteration of `src/library/stats/src/splines.c`: natural,
//! periodic and Forsythe-Malcolm-Moler coefficient construction, plus the
//! registered evaluator. Indexing inside the coefficient builders is kept
//! one-based exactly as the C lattice arranges after its pointer adjustment.
//! Explicit `mul_add` calls mirror Apple clang's AArch64 floating-point
//! contraction; this is part of the numerical contract, not an optimization.

/// AArch64 `fmsub(a, b, acc)` — `acc - a*b` with one fused rounding.
#[inline]
fn fmsub(a: f64, b: f64, acc: f64) -> f64 {
    (-a).mul_add(b, acc)
}

/// GNU/clang's `2.0 * (a + b)` shape: clang forms the sum and doubles it by
/// addition rather than emitting a multiplication.
#[inline]
fn twice_sum(a: f64, b: f64) -> f64 {
    let s = a + b;
    s + s
}

fn natural_spline(n: usize, x: &[f64], y: &[f64], b: &mut [f64], c: &mut [f64], d: &mut [f64]) {
    if n < 2 {
        return;
    }
    if n < 3 {
        let t = y[2] - y[1];
        b[1] = t / (x[2] - x[1]);
        b[2] = b[1];
        c[1] = 0.0;
        c[2] = 0.0;
        d[1] = 0.0;
        d[2] = 0.0;
        return;
    }

    let nm1 = n - 1;
    d[1] = x[2] - x[1];
    c[2] = (y[2] - y[1]) / d[1];
    for i in 2..n {
        d[i] = x[i + 1] - x[i];
        b[i] = twice_sum(d[i - 1], d[i]);
        c[i + 1] = (y[i + 1] - y[i]) / d[i];
        c[i] = c[i + 1] - c[i];
    }

    for i in 3..n {
        let t = d[i - 1] / b[i - 1];
        b[i] = fmsub(t, d[i - 1], b[i]);
        c[i] = fmsub(t, c[i - 1], c[i]);
    }

    c[nm1] /= b[nm1];
    for i in (2..=(n - 2)).rev() {
        c[i] = fmsub(d[i], c[i + 1], c[i]) / b[i];
    }

    c[1] = 0.0;
    c[n] = 0.0;

    // The C loop index is one at this point; this is why the first interval
    // coefficient reads d[1], a subtle but load-bearing part of GNU's lattice.
    b[1] = fmsub(d[1], c[2], (y[2] - y[1]) / d[1]);
    c[1] = 0.0;
    d[1] = c[2] / d[1];
    b[n] = d[nm1].mul_add(c[nm1], (y[n] - y[nm1]) / d[nm1]);
    for i in 2..n {
        let slope = (y[i + 1] - y[i]) / d[i];
        let curvature = 2.0f64.mul_add(c[i], c[i + 1]);
        b[i] = fmsub(d[i], curvature, slope);
        d[i] = (c[i + 1] - c[i]) / d[i];
        c[i] *= 3.0;
    }
    c[n] = 0.0;
    d[n] = 0.0;
}

fn fmm_spline(n: usize, x: &[f64], y: &[f64], b: &mut [f64], c: &mut [f64], d: &mut [f64]) {
    if n < 2 {
        return;
    }
    if n < 3 {
        let t = y[2] - y[1];
        b[1] = t / (x[2] - x[1]);
        b[2] = b[1];
        c[1] = 0.0;
        c[2] = 0.0;
        d[1] = 0.0;
        d[2] = 0.0;
        return;
    }

    let nm1 = n - 1;
    d[1] = x[2] - x[1];
    c[2] = (y[2] - y[1]) / d[1];
    for i in 2..n {
        d[i] = x[i + 1] - x[i];
        b[i] = twice_sum(d[i - 1], d[i]);
        c[i + 1] = (y[i + 1] - y[i]) / d[i];
        c[i] = c[i + 1] - c[i];
    }

    b[1] = -d[1];
    b[n] = -d[nm1];
    c[1] = 0.0;
    c[n] = 0.0;
    if n > 3 {
        c[1] = c[3] / (x[4] - x[2]) - c[2] / (x[3] - x[1]);
        c[n] = c[nm1] / (x[n] - x[n - 2]) - c[n - 2] / (x[nm1] - x[n - 3]);
        c[1] = ((c[1] * d[1]) * d[1]) / (x[4] - x[1]);
        c[n] = -(((c[n] * d[nm1]) * d[nm1]) / (x[n] - x[n - 3]));
    }

    for i in 2..=n {
        let t = d[i - 1] / b[i - 1];
        b[i] = fmsub(t, d[i - 1], b[i]);
        c[i] = fmsub(t, c[i - 1], c[i]);
    }

    c[n] /= b[n];
    for i in (1..=nm1).rev() {
        c[i] = fmsub(d[i], c[i + 1], c[i]) / b[i];
    }

    // clang contracts both the inner `c[n-1] + 2*c[n]` lattice and the
    // outer product-plus-slope in this endpoint coefficient.
    b[n] = d[n - 1].mul_add(2.0f64.mul_add(c[n], c[n - 1]), (y[n] - y[n - 1]) / d[n - 1]);
    for i in 1..=nm1 {
        let slope = (y[i + 1] - y[i]) / d[i];
        let curvature = 2.0f64.mul_add(c[i], c[i + 1]);
        b[i] = fmsub(d[i], curvature, slope);
        d[i] = (c[i + 1] - c[i]) / d[i];
        c[i] *= 3.0;
    }
    c[n] *= 3.0;
    d[n] = d[nm1];
}

fn periodic_spline(n: usize, x: &[f64], y: &[f64], b: &mut [f64], c: &mut [f64], d: &mut [f64]) {
    if n < 2 || y[1] != y[n] {
        return;
    }
    if n == 2 {
        b[1] = 0.0;
        b[2] = 0.0;
        c[1] = 0.0;
        c[2] = 0.0;
        d[1] = 0.0;
        d[2] = 0.0;
        return;
    }
    if n == 3 {
        let xspan = (-2.0f64).mul_add(x[2], x[1]) + x[3];
        let bb = (-(y[1] - y[2]) * xspan) / (x[3] - x[2]) / (x[2] - x[1]);
        b[1] = bb;
        b[2] = bb;
        b[3] = bb;
        let cc = ((-3.0) * (y[1] - y[2])) / (x[3] - x[2]) / (x[2] - x[1]);
        c[1] = cc;
        c[2] = -cc;
        c[3] = cc;
        d[1] = ((-2.0) * cc / 3.0) / (x[2] - x[1]);
        d[2] = -d[1] * (x[2] - x[1]) / (x[3] - x[2]);
        d[3] = d[1];
        return;
    }

    let nm1 = n - 1;

    // A = b, B = d, C = c during matrix setup.
    d[1] = x[2] - x[1];
    d[nm1] = x[n] - x[nm1];
    b[1] = twice_sum(d[1], d[nm1]);
    c[1] = (y[2] - y[1]) / d[1] - (y[n] - y[nm1]) / d[nm1];
    for i in 2..n {
        d[i] = x[i + 1] - x[i];
        b[i] = twice_sum(d[i], d[i - 1]);
        c[i] = (y[i + 1] - y[i]) / d[i] - (y[i] - y[i - 1]) / d[i - 1];
    }

    // Cholesky decomposition: L = b, M = d, E is a scratch one-based vector.
    let mut e = vec![0.0; n + 1];
    b[1] = b[1].sqrt();
    e[1] = (x[n] - x[nm1]) / b[1];
    let mut s = 0.0;
    for i in 1..=(nm1 - 2) {
        d[i] /= b[i];
        if i != 1 {
            e[i] = (-e[i - 1] * d[i - 1]) / b[i];
        }
        b[i + 1] = fmsub(d[i], d[i], b[i + 1]).sqrt();
        s = e[i].mul_add(e[i], s);
    }
    d[nm1 - 1] = fmsub(e[nm1 - 2], d[nm1 - 2], d[nm1 - 1]) / b[nm1 - 1];
    b[nm1] = (fmsub(d[nm1 - 1], d[nm1 - 1], b[nm1]) - s).sqrt();

    // Forward elimination: Y and D are both c.
    c[1] /= b[1];
    s = 0.0;
    for i in 2..=(nm1 - 1) {
        c[i] = fmsub(d[i - 1], c[i - 1], c[i]) / b[i];
        s = e[i - 1].mul_add(c[i - 1], s);
    }
    c[nm1] = (fmsub(d[nm1 - 1], c[nm1 - 1], c[nm1]) - s) / b[nm1];

    // Back substitution: X, Y and D are all c.
    c[nm1] /= b[nm1];
    c[nm1 - 1] = fmsub(d[nm1 - 1], c[nm1], c[nm1 - 1]) / b[nm1 - 1];
    for i in (1..=(nm1 - 2)).rev() {
        let mut numerator = fmsub(d[i], c[i + 1], c[i]);
        numerator = fmsub(e[i], c[nm1], numerator);
        c[i] = numerator / b[i];
    }
    c[n] = c[1];

    for i in 1..=nm1 {
        let span = x[i + 1] - x[i];
        let slope = (y[i + 1] - y[i]) / span;
        let curvature = 2.0f64.mul_add(c[i], c[i + 1]);
        b[i] = fmsub(span, curvature, slope);
        d[i] = (c[i + 1] - c[i]) / span;
        c[i] *= 3.0;
    }
    b[n] = b[1];
    c[n] = c[1];
    d[n] = d[1];
}

/// Compute spline coefficients for GNU methods 1=periodic, 2=natural,
/// 3=fmm. Input slices are the ordinary zero-based public vectors; output
/// vectors are zero-based as well.
pub fn spline_coef(method: i32, x_in: &[f64], y_in: &[f64]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = x_in.len();
    let mut x = vec![0.0; n + 2];
    let mut y = vec![0.0; n + 2];
    let mut b = vec![0.0; n + 2];
    let mut c = vec![0.0; n + 2];
    let mut d = vec![0.0; n + 2];
    x[1..=n].copy_from_slice(x_in);
    y[1..=n].copy_from_slice(y_in);
    match method {
        1 => periodic_spline(n, &x, &y, &mut b, &mut c, &mut d),
        2 => natural_spline(n, &x, &y, &mut b, &mut c, &mut d),
        3 => fmm_spline(n, &x, &y, &mut b, &mut c, &mut d),
        _ => {}
    }
    (
        b[1..=n].to_vec(),
        c[1..=n].to_vec(),
        d[1..=n].to_vec(),
    )
}

/// Evaluate the registered spline object lattice exactly as `SplineEval`.
#[allow(clippy::too_many_arguments)]
pub fn spline_eval(
    method: i32,
    u: &[f64],
    x: &[f64],
    y: &[f64],
    b: &[f64],
    c: &[f64],
    d: &[f64],
) -> Vec<f64> {
    let n = x.len();
    let mut v = Vec::with_capacity(u.len());
    if method == 1 && n > 1 {
        let dx = x[n - 1] - x[0];
        for &uvalue in u {
            let mut wrapped = (uvalue - x[0]) % dx;
            if wrapped < 0.0 {
                wrapped += dx;
            }
            v.push(wrapped + x[0]);
        }
    } else {
        v.extend_from_slice(u);
    }

    let n_1 = n.saturating_sub(1);
    let mut i = 0usize;
    for value in &mut v {
        let ul = *value;
        if ul < x[i] || (i < n_1 && x[i + 1] < ul) {
            i = 0;
            let mut j = n;
            loop {
                let k = (i + j) / 2;
                if ul < x[k] {
                    j = k;
                } else {
                    i = k;
                }
                if j <= i + 1 {
                    break;
                }
            }
        }
        let dx = ul - x[i];
        let tmp = if method == 2 && ul < x[0] { 0.0 } else { d[i] };
        let inner2 = dx.mul_add(tmp, c[i]);
        let inner1 = dx.mul_add(inner2, b[i]);
        *value = dx.mul_add(inner1, y[i]);
    }
    v
}

/// Fritsch-Carlson monotone-slope adjustment behind `monoFC_m`.
/// Input is copied by the caller exactly as the registered adapter arranges;
/// this lattice mutates the copy in place.
pub fn mono_fc_mod(m: &mut [f64], slopes: &[f64]) {
    let n = m.len();
    for k in 0..n.saturating_sub(1) {
        let sk = slopes[k];
        let k1 = k + 1;
        if sk == 0.0 {
            m[k] = 0.0;
            m[k1] = 0.0;
        } else {
            let alpha = m[k] / sk;
            let beta = m[k1] / sk;
            let a2b3 = 2.0f64.mul_add(alpha, beta) - 3.0;
            let ab23 = 2.0f64.mul_add(beta, alpha) - 3.0;
            if a2b3 > 0.0
                && ab23 > 0.0
                && alpha * (a2b3 + ab23) < a2b3 * a2b3
            {
                let norm = alpha.mul_add(alpha, beta * beta).sqrt();
                let tau_s = (3.0 * sk) / norm;
                m[k] = tau_s * alpha;
                m[k1] = tau_s * beta;
            }
        }
    }
}
