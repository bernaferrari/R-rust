//! DG7QTS. More-Hebden trust region step with safeguards for
//! non-positive curvature and near-singular shifted Hessians.
use super::*;

fn packed(i: usize, j: usize) -> usize {
    row(i.max(j)) - L + i.min(j)
}

// DL7SRT. On failure return the first nonpositive leading minor.
fn factor(h: &[f64], v: &mut [f64], p: usize) -> Option<usize> {
    for i in 0..p {
        let mut sum = 0.0;
        for j in 0..i {
            let t = ddot(&v[row(i)..row(i) + j], &v[row(j)..row(j) + j]);
            let a = (h[packed(i, j)] - t) / v[row(j) + j];
            v[row(i) + j] = a;
            sum = blas_madd(a, a, sum);
        }
        let t = h[packed(i, i)] - sum;
        if t <= 0.0 {
            v[row(i) + i] = t;
            return Some(i);
        }
        v[row(i) + i] = t.sqrt();
    }
    None
}
fn lower_bound(v: &mut [f64], i: usize, w: usize, alpha: f64) -> f64 {
    let j = row(i) + i;
    let t = v[j];
    v[j] = 1.0;
    v[w..w + i].fill(0.0);
    v[w + i] = 1.0;
    backsolve(v, i + 1, w);
    let norm = dnrm2(&v[w..=w + i]);
    alpha - t / norm / norm
}

// DL7SVN estimates the smallest singular value of L. Its short,
// deterministic sign generator is local to each invocation.
fn smallest(v: &mut [f64], p: usize, x: usize, y: usize) -> f64 {
    let mut ix = 2;
    for j in (0..p).rev() {
        let diag = v[row(j) + j];
        if diag == 0.0 {
            return 0.0;
        }
        ix = (3432 * ix) % 9973;
        let b = 0.5 * (1.0 + f64::from(ix) / 9973.0);
        if j == p - 1 {
            let plus = b / diag;
            v[x + j] = plus;
            for i in 0..j {
                v[x + i] = plus * v[row(j) + i];
            }
            continue;
        }
        let plus = b - v[x + j];
        let minus = -b - v[x + j];
        let mut sp = plus.abs();
        let mut sm = minus.abs();
        let plus = plus / diag;
        let minus = minus / diag;
        for i in 0..j {
            sp += blas_madd(v[row(j) + i], plus, v[x + i]).abs();
            sm += blas_madd(v[row(j) + i], minus, v[x + i]).abs();
        }
        let chosen = if sm > sp { minus } else { plus };
        v[x + j] = chosen;
        for i in 0..j {
            v[x + i] = blas_madd(chosen, v[row(j) + i], v[x + i]);
        }
    }
    let t = 1.0 / dnrm2(&v[x..x + p]);
    for xi in &mut v[x..x + p] {
        *xi *= t;
    }
    for j in 0..p {
        let t = ddot(&v[row(j)..row(j) + j], &v[y..y + j]);
        v[y + j] = (v[x + j] - t) / v[row(j) + j];
    }
    1.0 / dnrm2(&v[y..y + p])
}

// Enhanced Gershgorin bounds at labels 70..200.
fn spectrum(h: &[f64], v: &mut [f64], w: usize, p: usize, diag: usize) -> (f64, f64) {
    for i in 0..p {
        let mut wi = 0.0;
        for j in 0..i {
            let t = h[packed(i, j)].abs();
            wi += t;
            v[w + j] += t;
        }
        v[w + i] = wi;
    }
    let bound = |upper: bool| {
        let mut k = 0;
        for i in 1..p {
            if if upper {
                v[diag + i] + v[w + i] > v[diag + k] + v[w + k]
            } else {
                v[diag + i] - v[w + i] < v[diag + k] - v[w + k]
            } {
                k = i;
            }
        }
        let akk = v[diag + k];
        let mut t = 0.0f64;
        for i in 0..p {
            if i == k {
                continue;
            }
            let aki = h[packed(k, i)].abs();
            let t1 = 0.5
                * if upper {
                    v[diag + i] + v[w + i] - aki - akk
                } else {
                    akk - v[diag + i] + v[w + i] - aki
                };
            t = t.max(t1 + blas_madd(t1, t1, v[w + k] * aki).sqrt());
        }
        if upper { akk + t } else { akk - t }
    };
    (bound(false), bound(true))
}
fn upper_bound(norm: f64, rad: f64, emin: f64) -> f64 {
    let mut uk = norm / rad - emin;
    if norm == 0.0 {
        uk = blas_madd(0.001, uk, uk + 0.001);
    }
    if uk <= 0.0 { 0.001 } else { uk }
}

pub(super) fn quadratic(
    work: &Work,
    d: &[f64],
    v: &mut [f64],
    h: &mut [f64],
    p: usize,
    ka: &mut i32,
    bounded: bool,
) -> Result<(), &'static str> {
    let Work {
        newton: w,
        dg,
        step,
        n,
        ..
    } = *work;
    let maxabs = w + p;
    let emax = maxabs + 1;
    let emin = emax + 1;
    let lk0 = emin + 1;
    let phipin = lk0 + 1;
    let uk0 = phipin + 1;
    let dstsav = uk0 + 1;
    let diag = dstsav + 1;
    let q = diag + p;
    let x = q + p;
    let rad = v[RADIUS];
    let radsq = rad * rad;
    let phimax = v[PHMXFC] * rad;
    let phimin = v[PHMNFC] * rad;
    let eps = v[EPSLON];
    let t = 2.0 * eps / (3.0 * (4.0 * (v[PHMNFC] + 1.0) * 3.0 + 2.0 + 2.0) * rad);
    let psifac = if t < f64::MAX * rad.min(1.0) {
        t / rad
    } else {
        f64::MAX
    };
    let mut oldphi = 0.0;
    let kalim = (*ka).max(0).saturating_add(50);
    let fresh = *ka < 0;
    if fresh {
        *ka = 0;
        v[DGNORM] = dnrm2(&v[dg..dg + p]);
        v[NREDUC] = 0.0;
        v[DST0] = 0.0;
        for i in 0..p {
            v[diag + i] = h[packed(i, i)];
        }
        v[maxabs] = h[..row(p) - L].iter().fold(0.0f64, |t, z| t.max(z.abs()));
    }
    let kamin = if v[DGNORM] == 0.0 {
        0
    } else {
        (*ka).saturating_add(3)
    };
    let mut lk = 0.0;
    let mut uk = -1.0;
    let mut alpha = 0.0;
    let mut gtsta = 0.0;
    let mut dst = 0.0;
    let mut phi = 0.0;
    let mut restart = false;
    let mut label = if fresh {
        30
    } else if v[DST0] > 0.0 && v[DST0] - rad <= phimax {
        restart = true;
        *ka = ka.saturating_add(1);
        for i in 0..p {
            h[packed(i, i)] = v[diag + i];
        }
        30
    } else if *ka == 0 {
        50
    } else {
        dst = v[dstsav];
        alpha = v[STPPAR].abs();
        phi = dst - rad;
        let t = v[DGNORM] / rad;
        uk = upper_bound(v[DGNORM], rad, v[emin]);
        if rad > v[RAD0] {
            if alpha > 0.0 {
                uk = uk.min(v[uk0]);
            }
            lk = 0.0f64.max(-v[DST0]).max(t - v[emax]);
        } else {
            if alpha > 0.0 {
                lk = v[lk0];
            }
            lk = lk.max(t - v[emax]);
        }
        if v[DST0] > 0.0 {
            lk = lk.max((v[DST0] - rad) * v[phipin]);
        }
        250
    };
    let mut failed = false;
    // KA normally allows 50 secular iterations. An additional guard
    // covers nonfinite input that repeatedly defeats factorization.
    for _ in 0..1024 {
        label = match label {
            30 => {
                if let Some(i) = factor(h, v, p) {
                    failed = true;
                    lk = lower_bound(v, i, w, 0.0);
                    v[DST0] = -lk;
                    if restart { 210 } else { 70 }
                } else {
                    50
                }
            }
            50 => {
                lk = 0.0;
                let t = smallest(v, p, q, q);
                if t < 1.0 && v[DGNORM] >= t * t * f64::MAX {
                    70
                } else {
                    solve(v, p, q, dg);
                    gtsta = ddot(&v[q..q + p], &v[q..q + p]);
                    v[NREDUC] = 0.5 * gtsta;
                    backsolve(v, p, q);
                    dst = dnrm2(&v[q..q + p]);
                    v[DST0] = dst;
                    phi = dst - rad;
                    if phi <= phimax {
                        alpha = 0.0;
                        270
                    } else if restart {
                        210
                    } else {
                        70
                    }
                }
            }
            70 => {
                (v[emin], v[emax]) = spectrum(h, v, w, p, diag);
                uk = upper_bound(v[DGNORM], rad, v[emin]);
                lk = lk.max(v[DGNORM] / rad - v[emax]);
                alpha = uk.min((v[STPPAR].abs() * v[RAD0] / rad).max(lk));
                if !failed {
                    solve(v, p, w, q);
                    let t = dnrm2(&v[w..w + p]);
                    v[phipin] = rad / t / t;
                    lk = lk.max(phi * v[phipin]);
                }
                210
            }
            210 => {
                *ka = ka.saturating_add(1);
                if -v[DST0] >= alpha || alpha < lk || alpha >= uk {
                    alpha = uk * 0.001f64.max((lk / uk).sqrt());
                }
                if alpha <= 0.0 {
                    alpha = 0.5 * uk;
                }
                if alpha <= 0.0 {
                    alpha = uk;
                }
                for i in 0..p {
                    h[packed(i, i)] = v[diag + i] + alpha;
                }
                if let Some(i) = factor(h, v, p) {
                    lk = lower_bound(v, i, w, alpha);
                    v[DST0] = -lk;
                    if uk < lk {
                        uk = lk;
                    }
                    if alpha >= lk {
                        let mut t = 0.001 * alpha;
                        if t <= 0.0 {
                            t = 0.001
                        }
                        lk = alpha + t;
                        if uk <= lk {
                            uk = lk + t;
                        }
                    }
                    210
                } else {
                    240
                }
            }
            240 => {
                solve(v, p, q, dg);
                gtsta = ddot(&v[q..q + p], &v[q..q + p]);
                backsolve(v, p, q);
                dst = dnrm2(&v[q..q + p]);
                phi = dst - rad;
                if (phi <= phimax && phi >= phimin) || phi == oldphi {
                    270
                } else {
                    oldphi = phi;
                    if phi < 0.0 { 330 } else { 250 }
                }
            }
            250 => {
                if *ka >= kalim {
                    270
                } else {
                    if phi < 0.0 {
                        uk = uk.min(alpha);
                    }
                    if kamin != 0 {
                        solve(v, p, w, q);
                        let t1 = dnrm2(&v[w..w + p]);
                        alpha = blas_madd((phi / t1) * (dst / t1), dst / rad, alpha);
                        lk = lk.max(alpha);
                        alpha = lk;
                    }
                    210
                }
            }
            270 => {
                for i in 0..p {
                    let scale = if bounded { v[dg + n + i] } else { d[i] };
                    v[step + i] = -v[q + i] / scale;
                }
                v[GTSTEP] = -gtsta;
                v[PREDUC] = 0.5 * blas_madd(alpha.abs() * dst, dst, gtsta);
                410
            }
            330 => {
                let delta = alpha + v[DST0].min(0.0);
                let twice = blas_madd(alpha * dst, dst, gtsta);
                if *ka >= kamin || psifac >= f64::MAX || delta < psifac * twice {
                    let sigma = smallest(v, p, x, w);
                    for wi in &mut v[w..w + p] {
                        *wi *= sigma;
                    }
                    backsolve(v, p, w);
                    let t2 = 1.0 / dnrm2(&v[w..w + p]);
                    for wi in &mut v[w..w + p] {
                        *wi *= t2;
                    }
                    let t = t2 * sigma;
                    let sw = ddot(&v[q..q + p], &v[w..w + p]);
                    let t1 = (rad + dst) * (rad - dst);
                    let mut root = blas_madd(sw, sw, t1).sqrt();
                    if sw < 0.0 {
                        root = -root
                    }
                    let si = t1 / (sw + root);
                    if (t2 * si).powi(2) <= eps * blas_madd(alpha, radsq, dst * dst) {
                        alpha = -alpha;
                        v[PREDUC] = 0.5 * twice;
                        let add = si
                            * blas_madd(
                                alpha,
                                sw,
                                -0.5 * si * blas_madd(t, ddot(&v[x..x + p], &v[w..w + p]), alpha),
                            );
                        let mut weight = 0.0;
                        if add >= eps * twice / 6.0 {
                            v[PREDUC] += add;
                            dst = rad;
                            weight = -si;
                        }
                        for i in 0..p {
                            v[q + i] = blas_madd(weight, v[w + i], -v[q + i]);
                            let scale = if bounded { v[dg + n + i] } else { d[i] };
                            v[step + i] = v[q + i] / scale;
                        }
                        v[GTSTEP] = ddot(&v[dg..dg + p], &v[q..q + p]);
                        label = 410;
                        continue;
                    }
                    if v[DST0] <= 0.0 {
                        v[DST0] = v[DST0].min(blas_madd(t2, t2, -alpha));
                    }
                    lk = lk.max(-v[DST0]);
                }
                if delta > 50.0 * f64::EPSILON * v[maxabs] {
                    250
                } else {
                    270
                }
            }
            _ => {
                v[DSTNRM] = dst;
                v[STPPAR] = alpha;
                v[lk0] = lk;
                v[uk0] = uk;
                v[RAD0] = rad;
                v[dstsav] = dst;
                for i in 0..p {
                    h[packed(i, i)] = v[diag + i];
                }
                return Ok(());
            }
        };
    }
    Err("PORT trust-region factorization did not converge")
}
