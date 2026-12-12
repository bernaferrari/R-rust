//! Packed Cholesky factor operations and double dogleg steps.
use super::*;

pub(super) fn row(i: usize) -> usize {
    L + i * (i + 1) / 2
}

// DL7TVM and DL7VML. The direction of traversal allows x == y.
pub(super) fn transpose(v: &mut [f64], n: usize, x: usize, y: usize) {
    for i in 0..n {
        let yi = v[y + i];
        v[x + i] = 0.0;
        for j in 0..=i {
            v[x + j] = blas_madd(yi, v[row(i) + j], v[x + j]);
        }
    }
}
pub(super) fn multiply(v: &mut [f64], n: usize, x: usize, y: usize) {
    for i in (0..n).rev() {
        v[x + i] = ddot(&v[row(i)..row(i + 1)], &v[y..=y + i]);
    }
}
// DL7IVM. Skip leading zero terms before the first nonzero pivot.
pub(super) fn solve(v: &mut [f64], n: usize, x: usize, y: usize) {
    let mut i = 0;
    while i < n && v[y + i] == 0.0 {
        v[x + i] = 0.0;
        i += 1;
    }
    if i == n {
        return;
    }
    v[x + i] = v[y + i] / v[row(i) + i];
    for j in i + 1..n {
        let t = ddot(&v[row(j)..row(j) + j], &v[x..x + j]);
        v[x + j] = (v[y + j] - t) / v[row(j) + j];
    }
}
// DL7ITV
pub(super) fn backsolve(v: &mut [f64], n: usize, x: usize) {
    for i in (0..n).rev() {
        let xi = v[x + i] / v[row(i) + i];
        v[x + i] = xi;
        if xi != 0.0 {
            for j in 0..i {
                v[x + j] = blas_madd(-xi, v[row(i) + j], v[x + j]);
            }
        }
    }
}

// DQ7RSH with HAVQTR false, including DH2RFG and DH2RFA.
pub(super) fn shift(v: &mut [f64], k: usize, p: usize, w: usize) {
    if k + 1 >= p {
        return;
    }
    v.copy_within(row(k)..row(k + 1), w);
    let mut wj = v[w + k];
    for j in k..p - 1 {
        let r = row(j + 1);
        v.copy_within(r..r + j, row(j));
        let a = v[r + j];
        let b = v[r + j + 1];
        let (x, z) = if b == 0.0 {
            v[r - 1] = a;
            (0.0, 0.0)
        } else {
            let t = a.abs() + b.abs();
            let mut a1 = a / t;
            let b1 = b / t;
            let mut c = blas_madd(a1, a1, b1 * b1).sqrt();
            if a1 > 0.0 {
                c = -c;
            }
            a1 -= c;
            let z = b1 / a1;
            let x = a1 / c;
            let y = b1 / c;
            v[r - 1] = t * c;
            for i in j + 2..p {
                let idx = row(i) + j;
                let h = blas_madd(v[idx], x, v[idx + 1] * y);
                v[idx] += h;
                v[idx + 1] = blas_madd(h, z, v[idx + 1]);
            }
            (x, z)
        };
        let t = x * wj;
        v[w + j] = wj + t;
        wj = t * z;
    }
    v[w + p - 1] = wj;
    v.copy_within(w..w + p, row(p - 1));
}

impl Driver<'_> {
    // DW7ZBF, followed by the in-place DL7UPD rank-two update.
    pub(super) fn update(&mut self) {
        let Work {
            n,
            step: s,
            newton: w,
            x0: z,
            g0: y,
            saved: beta,
            ..
        } = self.work;
        let v = &mut self.v;
        transpose(v, n, w, s);
        let shs = ddot(&v[w..w + n], &v[w..w + n]);
        let ys = ddot(&v[y..y + n], &v[s..s + n]);
        let (cy, cs) = if ys >= 0.1 * shs {
            (1.0 / (ys.sqrt() * shs.sqrt()), 1.0 / shs)
        } else {
            let theta = 0.9 * shs / (shs - ys);
            let epsrt = 0.1f64.sqrt();
            (theta / (shs * epsrt), (1.0 + (theta - 1.0) / epsrt) / shs)
        };
        solve(v, n, z, y);
        for i in 0..n {
            v[z + i] = blas_madd(cy, v[z + i], -cs * v[w + i]);
        }
        let mut nu = 1.0;
        let mut eta = 0.0;
        let mut sum = 0.0;
        for j in (0..n - 1).rev() {
            sum = blas_madd(v[w + j + 1], v[w + j + 1], sum);
            v[y + j] = sum;
        }
        for j in 0..n - 1 {
            let wj = v[w + j];
            let a = blas_madd(nu, v[z + j], -eta * wj);
            let theta = blas_madd(a, wj, 1.0);
            let t = a * v[y + j];
            let mut lj = blas_madd(theta, theta, a * t).sqrt();
            if theta > 0.0 {
                lj = -lj;
            }
            v[y + j] = lj;
            let b = blas_madd(theta, wj, t);
            v[s + j] = b * nu / lj;
            v[beta + j] = blas_madd(-b, eta, a) / lj;
            nu = -nu / lj;
            eta = -(eta + (a * a) / (theta - lj)) / lj;
        }
        let end = n - 1;
        v[y + end] = blas_madd(
            blas_madd(nu, v[z + end], -eta * v[w + end]),
            v[w + end],
            1.0,
        );
        for j in (0..n).rev() {
            let lj = v[y + j];
            let jj = row(j) + j;
            let ljj = v[jj];
            v[jj] = lj * ljj;
            let wj = v[w + j];
            v[w + j] = ljj * wj;
            let zj = v[z + j];
            v[z + j] = ljj * zj;
            for i in j + 1..n {
                let ij = row(i) + j;
                let lij = v[ij];
                // DL7UPD forms the inner sum as (lj*lij + bj*w(i)).
                v[ij] = blas_madd(
                    v[s + j],
                    v[z + i],
                    blas_madd(lj, lij, v[beta + j] * v[w + i]),
                );
                v[w + i] = blas_madd(lij, wj, v[w + i]);
                v[z + i] = blas_madd(lij, zj, v[z + i]);
            }
        }
    }

    // DD7DOG: full Newton, relaxed Newton, Cauchy or interpolated step.
    fn dogleg(&mut self, p: usize) {
        let Work {
            dg, newton, step, ..
        } = self.work;
        let v = &mut self.v;
        let nwtnrm = v[DST0];
        let ratio = if nwtnrm > 0.0 {
            v[RADIUS] / nwtnrm
        } else {
            1.0
        };
        let gnorm = v[DGNORM];
        let ghinvg = 2.0 * v[NREDUC];
        v[GRDFAC] = 0.0;
        v[NWTFAC] = 0.0;
        if ratio >= 1.0 {
            v[STPPAR] = 0.0;
            v[DSTNRM] = nwtnrm;
            v[GTSTEP] = -ghinvg;
            v[PREDUC] = v[NREDUC];
            v[NWTFAC] = -1.0;
            for i in 0..p {
                v[step + i] = -v[newton + i];
            }
            return;
        }
        v[DSTNRM] = v[RADIUS];
        let cfact = (gnorm / v[GTHG]).powi(2);
        let cnorm = gnorm * cfact;
        let relax = blas_madd(-v[BIAS], 1.0 - gnorm * cnorm / ghinvg, 1.0);
        if ratio >= relax {
            v[STPPAR] = 1.0 - (ratio - relax) / (1.0 - relax);
            v[GTSTEP] = -ratio * ghinvg;
            v[PREDUC] = ratio * (1.0 - 0.5 * ratio) * ghinvg;
            v[NWTFAC] = -ratio;
            for i in 0..p {
                v[step + i] = -ratio * v[newton + i];
            }
        } else if cnorm >= v[RADIUS] {
            let t = -v[RADIUS] / gnorm;
            v[GRDFAC] = t;
            v[STPPAR] = 1.0 + cnorm / v[RADIUS];
            v[GTSTEP] = -v[RADIUS] * gnorm;
            v[PREDUC] = v[RADIUS] * blas_madd(-0.5 * v[RADIUS], (v[GTHG] / gnorm).powi(2), gnorm);
            for i in 0..p {
                v[step + i] = t * v[dg + i];
            }
        } else {
            let ctrnwt = cfact * relax * ghinvg / gnorm;
            let t1 = blas_madd(-gnorm, cfact * cfact, ctrnwt);
            let t2 = blas_madd(-gnorm, cfact.powi(2), v[RADIUS] * (v[RADIUS] / gnorm));
            let t = relax * nwtnrm;
            let femnsq = blas_madd(t / gnorm, t, -ctrnwt) - t1;
            let t = t2 / (t1 + blas_madd(t1, t1, femnsq * t2).sqrt());
            let t1 = (t - 1.0) * cfact;
            let t2 = -t * relax;
            v[GRDFAC] = t1;
            v[NWTFAC] = t2;
            v[STPPAR] = 2.0 - t;
            v[GTSTEP] = blas_madd(t1, gnorm.powi(2), t2 * ghinvg);
            // DD7DOG has no previous prediction to accumulate. The first
            // product contracts with the second term on arm64, unlike DD7DGB.
            let t = blas_madd(
                -t1 * gnorm,
                (t2 + 1.0) * gnorm,
                -t2 * (1.0 + 0.5 * t2) * ghinvg,
            );
            v[PREDUC] = blas_madd(-0.5, (v[GTHG] * t1).powi(2), t);
            for i in 0..p {
                v[step + i] = blas_madd(t1, v[dg + i], t2 * v[newton + i]);
            }
        }
    }

    pub(super) fn unbounded_step(&mut self) {
        let Work {
            n,
            step,
            newton,
            dg,
            ..
        } = self.work;
        if self.iv[KAGQT] < 0 {
            for i in 0..n {
                self.v[newton + i] = self.grad(i);
            }
            let v = &mut self.v;
            solve(v, n, newton, newton);
            v[NREDUC] = 0.5 * ddot(&v[newton..newton + n], &v[newton..newton + n]);
            backsolve(v, n, newton);
            for i in 0..n {
                v[step + i] = v[newton + i] * self.d[i];
                v[dg + i] /= self.d[i];
            }
            v[DST0] = dnrm2(&v[step..step + n]);
            transpose(v, n, step, dg);
            v[GTHG] = dnrm2(&v[step..step + n]);
            self.iv[KAGQT] = 0;
        }
        self.dogleg(n);
    }

    // DD7DGB. Work in pivot order, removing a coordinate whenever the
    // current dogleg would cross its bound.
    pub(super) fn bounded_step(&mut self, lo: &[f64], hi: &[f64]) {
        let Work {
            n,
            x0,
            step,
            newton,
            dg,
            ..
        } = self.work;
        let td = x0 + n;
        let dst = step + n;
        let tg = dg + n;
        let w = newton + n;
        let pc = self.iv[NC] as usize;
        let saved = self.v[DGNORM];
        self.v[DSTNRM] = 0.0;
        let mut dnwtst = self.v[DST0];
        let mut nred = if self.iv[KAGQT] < 0 {
            0.0
        } else {
            self.v[NREDUC]
        };
        let mut pred = 0.0;
        self.v[STPPAR] = 0.0;
        let rad = self.v[RADIUS];
        let mut p = pc;
        if pc == 0 {
            dnwtst = 0.0;
        } else {
            for i in 0..n {
                let j = self.coord(i);
                self.v[td + i] = self.d[j];
                self.v[tg + i] = self.grad(j);
            }
            self.v[dst..dst + pc].fill(0.0);
        }
        while p > 0 {
            let v = &mut self.v;
            solve(v, p, newton, tg);
            let ghinvg = ddot(&v[newton..newton + p], &v[newton..newton + p]);
            v[NREDUC] = 0.5 * ghinvg;
            backsolve(v, p, newton);
            for i in 0..p {
                v[step + i] = v[newton + i] * v[td + i];
            }
            v[DST0] = dnrm2(&v[step..step + pc]);
            if self.iv[KAGQT] < 0 {
                self.iv[KAGQT] = 0;
                dnwtst = v[DST0];
                nred = v[NREDUC];
            }
            v[RADIUS] = rad - v[DSTNRM];
            if v[RADIUS] <= 0.0 {
                break;
            }
            for i in 0..p {
                v[dg + i] = v[tg + i] / v[td + i];
            }
            let gnorm = dnrm2(&v[dg..dg + p]);
            if gnorm <= 0.0 {
                break;
            }
            v[DGNORM] = gnorm;
            for i in 0..p {
                v[dg + i] /= v[td + i];
            }
            transpose(v, p, w, dg);
            v[GTHG] = dnrm2(&v[w..w + p]);
            self.iv[KAGQT] = self.iv[KAGQT].saturating_add(1);
            self.dogleg(p);
            let mut t = 1.0;
            let mut hit = None;
            for i in 0..p {
                let j = self.coord(i);
                let xi0 = self.v[x0 + j] + self.v[dst + i] / self.v[td + i];
                let xi = xi0 + self.v[step + i];
                let lower = xi < lo[j];
                if !lower && xi <= hi[j] {
                    continue;
                }
                let ti = ((if lower { lo[j] } else { hi[j] }) - xi0) / self.v[step + i];
                if ti < t {
                    t = ti;
                    hit = Some((i, lower));
                }
            }
            let v = &mut self.v;
            for i in 0..p {
                v[step + i] *= v[td + i];
                v[dst + i] = blas_madd(t, v[step + i], v[dst + i]);
            }
            v[DSTNRM] = dnrm2(&v[dst..dst + pc]);
            let t1 = t * v[GRDFAC];
            let t2 = t * v[NWTFAC];
            pred = prediction(pred, t1, t2, gnorm, ghinvg, v[GTHG]);
            let Some((j, lower)) = hit else { break };
            multiply(v, p, w, w);
            for i in 0..p {
                v[tg + i] = blas_madd(1.0 - t2, v[tg + i], -t1 * v[w + i]);
            }
            if j + 1 != p {
                shift(v, j, p, w);
                self.iv[PIVOT + j..PIVOT + p].rotate_left(1);
                for base in [tg, td, dst] {
                    v[base + j..base + p].rotate_left(1);
                }
            }
            p -= 1;
            if lower {
                self.iv[PIVOT + p] = -self.iv[PIVOT + p];
            }
        }
        self.v[step..step + n].fill(0.0);
        for i in 0..pc {
            let j = self.coord(i);
            self.v[step + j] = self.v[dst + i] / self.v[td + i];
        }
        if p < pc {
            for i in 0..n {
                self.v[td + i] = self.v[step + i] + self.v[x0 + i];
            }
            for i in p..pc {
                let j = self.coord(i);
                let t = if self.iv[PIVOT + i] < 0 { -2.0 } else { 2.0 } * f64::EPSILON;
                self.iv[PIVOT + i] = (j + 1) as i32;
                self.v[step + j] += t * self.v[td + j].abs().max(self.v[x0 + j].abs());
            }
        }
        self.v[DGNORM] = saved;
        self.v[NREDUC] = nred;
        self.v[PREDUC] = pred;
        self.v[RADIUS] = rad;
        self.v[DST0] = dnwtst;
        let g = self
            .g
            .unwrap_or_else(|| &self.v[self.work.gradient..self.work.gradient + n]);
        self.v[GTSTEP] = ddot(&self.v[step..step + n], g);
    }
}
fn prediction(pred: f64, t1: f64, t2: f64, gnorm: f64, ghinvg: f64, gthg: f64) -> f64 {
    let t = blas_madd(-t1 * gnorm, (t2 + 1.0) * gnorm, pred);
    let t = blas_madd(-t2 * (1.0 + 0.5 * t2), ghinvg, t);
    blas_madd(-0.5, (gthg * t1).powi(2), t)
}
