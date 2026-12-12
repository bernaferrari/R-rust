//! Analytic Hessian paths shared by DRMNH/DRMNHB.
use super::*;
use algebra::{backsolve, row, shift, solve};
mod trust;

// DS7IPR. Once a permutation changes the ordering the previous Cholesky
// factor is invalid, so reuse its packed storage as a permutation buffer.
fn permute(h: &mut [f64], v: &mut [f64], map: &[i32]) {
    for (i, &pi) in map.iter().enumerate() {
        let a = pi as usize - 1;
        for (j, &pj) in map[..=i].iter().enumerate() {
            let b = pj as usize - 1;
            v[row(i) + j] = h[row(a.max(b)) - L + a.min(b)];
        }
    }
    h[..row(map.len()) - L].copy_from_slice(&v[L..row(map.len())]);
}

impl Driver<'_> {
    pub(super) fn scale_hessian(&mut self) {
        let Work { n, dg, .. } = self.work;
        let (Some(h), Some(g)) = (self.h.as_deref_mut(), self.g) else {
            return;
        };
        // DD7DUP. DTYPE 1 updates on every iteration, other positive
        // values only on initialization.
        if self.iv[DTYPE] > 0 && (self.iv[DTYPE] == 1 || self.iv[NITER] == 0) {
            for i in 0..n {
                let mut t = h[row(i) - L + i].abs().sqrt().max(self.v[40] * self.d[i]);
                let dtol = self.v[row(n) + i];
                if t < dtol {
                    t = dtol.max(self.v[row(n) + n + i]);
                }
                self.d[i] = t;
            }
        }
        for i in 0..n {
            let t = 1.0 / self.d[i];
            let start = row(i) - L;
            for (entry, scale) in h[start..=start + i].iter_mut().zip(self.d.iter()) {
                *entry = t * *entry / scale;
            }
        }
        let mut free = n;
        if let Some((lo, hi)) = self.bounds {
            for i in 0..n {
                let index = self.iv[PIVOT + i] as usize - 1;
                self.iv[PIVOT + n + index] = (i + 1) as i32;
            }
            let mut k = 0;
            for i in 0..n {
                if lo[i] >= hi[i]
                    || (self.x[i] <= lo[i] && g[i] > 0.0)
                    || (self.x[i] >= hi[i] && g[i] < 0.0)
                {
                    free -= 1;
                    self.iv[PIVOT + free] = (i + 1) as i32;
                } else {
                    self.iv[PIVOT + k] = (i + 1) as i32;
                    k += 1;
                    if self.iv[PIVOT + n + i] > self.iv[NC] {
                        self.iv[CNVCOD] = 0;
                    }
                }
            }
            self.iv[NC] = free as i32;
            permute(h, self.v, &self.iv[PIVOT..PIVOT + n]);
        }
        for i in 0..n {
            let j = self.coord(i);
            self.v[dg + i] = g[j] / self.d[j];
        }
        self.v[DGNORM] = dnrm2(&self.v[dg..dg + free]);
    }

    pub(super) fn predicted_gradient(&mut self) {
        let Work {
            n, x0, step, saved, ..
        } = self.work;
        let (Some(h), Some(g)) = (self.h.as_deref(), self.g) else {
            return;
        };
        let (input, output) = if self.bounds.is_some() {
            (saved, x0)
        } else {
            (x0, saved)
        };
        for i in 0..n {
            let j = self.coord(i);
            self.v[input + i] = self.d[j] * self.v[step + j];
        }
        // DS7LVM uses the lower triangle first, then adds the symmetric terms.
        for i in 0..n {
            self.v[output + i] = ddot(&h[row(i) - L..row(i + 1) - L], &self.v[input..=input + i]);
        }
        for i in 1..n {
            for j in 0..i {
                self.v[output + j] =
                    blas_madd(h[row(i) - L + j], self.v[input + i], self.v[output + j]);
            }
        }
        for i in 0..n {
            let j = self.coord(i);
            self.v[saved + j] = blas_madd(self.d[j], self.v[output + i], g[j]);
        }
    }
    pub(super) fn test_gradient(&mut self) {
        self.iv[0] = 2;
        if self.iv[IRC] != 3 {
            return;
        }
        let Work { n, step, saved, .. } = self.work;
        let Some(g) = self.g else { return };
        for (i, &gi) in g.iter().enumerate() {
            self.v[saved + i] = (self.v[saved + i] - gi) / self.d[i];
        }
        if dnrm2(&self.v[saved..saved + n]) <= self.v[DGNORM] * self.v[TUNER4]
            || ddot(g, &self.v[step..step + n]) < self.v[GTSTEP] * self.v[TUNER5]
        {
            self.v[RADFAC] = self.v[INCFAC];
        }
    }

    // DG7QSB. Repeat the trust-region step on a smaller free set when
    // DS7BQN temporarily exhausts the allowed radius.
    pub(super) fn hessian_step(&mut self) -> Result<(), &'static str> {
        let Work {
            n, x0, dg, step, ..
        } = self.work;
        let Some((lo, hi)) = self.bounds else {
            let h = self.h.as_deref_mut().ok_or("missing PORT Hessian")?;
            return trust::quadratic(&self.work, self.d, self.v, h, n, &mut self.iv[KAGQT], false);
        };
        let Some(g) = self.g else {
            return Err("missing PORT gradient");
        };
        let mut p = self.iv[NC] as usize;
        let mut nred = self.v[NREDUC];
        let mut ds0 = self.v[DST0];
        // DRMNHB uses the STLSTG slot for the preceding free dimension N0.
        if self.iv[KAGQT] < 0 {
            self.iv[STLSTG] = 0;
            self.iv[KAGQT] = -1;
        }
        let mut initial = if self.iv[STLSTG] == p as i32 {
            self.iv[KAGQT]
        } else {
            -1
        };
        self.v.copy_within(x0..x0 + n, x0 + n);
        let mut pred = 0.0;
        let rad = self.v[RADIUS];
        self.v[DSTNRM] = 0.0;
        if p == 0 {
            nred = 0.0;
            ds0 = 0.0;
            self.v[step..step + n].fill(0.0);
        } else {
            for i in 0..n {
                let j = self.coord(i);
                self.v[dg + n + i] = self.d[j];
                self.v[dg + i] = g[j] / self.d[j];
            }
            let mut first = true;
            loop {
                self.v[RADIUS] = rad - self.v[DSTNRM];
                let mut k = initial;
                initial = -1;
                let h = self.h.as_deref_mut().ok_or("missing PORT Hessian")?;
                trust::quadratic(&self.work, self.d, self.v, h, p, &mut k, true)?;
                self.iv[STLSTG] = p as i32;
                if self.iv[KAGQT] < 0 {
                    nred = self.v[NREDUC];
                    ds0 = self.v[DST0];
                }
                self.iv[KAGQT] = k;
                self.v[RADIUS] = rad;
                let old = p;
                let done = self.bound_newton(lo, hi, &mut p, first);
                first = false;
                pred += self.v[PREDUC];
                if done {
                    break;
                }
                if p == 0 || p >= old {
                    return Err("invalid PORT free-variable count");
                }
            }
        }
        self.v[DST0] = ds0;
        self.v[NREDUC] = nred;
        self.v[PREDUC] = pred;
        self.v[GTSTEP] = ddot(g, &self.v[step..step + n]);
        Ok(())
    }

    // DS7BQN. Store the step in scaled coordinates until the final
    // permutation and nudge bound hits by two machine epsilons.
    fn bound_newton(&mut self, lo: &[f64], hi: &[f64], free: &mut usize, first: bool) -> bool {
        let Work {
            n,
            x0,
            dg: tg,
            step,
            newton: w,
            ..
        } = self.work;
        let td = tg + n;
        let x = x0 + n;
        let dst = step + n;
        let map = PIVOT + n;
        let p0 = *free;
        let mut p = p0;
        let v = &mut self.v;
        let xmax = 1.0001 * (1.0 + v[PHMXFC]) * v[RADIUS];
        let xmin = (1.0 + v[PHMNFC]) * v[RADIUS];
        let mut norm = 0.0;
        let mut shifted = false;
        for i in 0..n {
            self.iv[map + i] = (i + 1) as i32;
            self.iv[map + n + i] = (i + 1) as i32;
        }
        for i in 0..p {
            v[w + i] = -v[step + i] * v[td + i];
        }
        let alpha = v[STPPAR].abs();
        v[PREDUC] = 0.0;
        let mut gts = -v[GTSTEP];
        if first {
            v[dst..dst + n].fill(0.0);
        }
        let mut done = true;
        while p > 0 {
            let mut t = 1.0f64;
            let mut hit = None;
            for i in 0..p {
                let j = self.iv[PIVOT + i] as usize - 1;
                let dx = v[w + i] / self.d[j];
                let xi = v[x + j] - dx;
                let low = xi < lo[j];
                if !low && xi <= hi[j] {
                    continue;
                }
                let ti = (v[x + j] - if low { lo[j] } else { hi[j] }) / dx;
                // DS7BQN records the last violated index and the minimum fraction.
                hit = Some((i, low));
                t = t.min(ti);
            }
            v.copy_within(dst + p..dst + n, step + p);
            for i in 0..p {
                v[step + i] = blas_madd(-t, v[w + i], v[dst + i]);
            }
            let last = norm;
            norm = dnrm2(&v[step..step + n]);
            if norm > xmax {
                if p < p0 {
                    done = last >= xmin;
                    break;
                }
                hit = None;
            }
            v[DSTNRM] = norm;
            v.copy_within(step..step + p, dst);
            for i in 0..p {
                v[tg + i] *= 1.0 - t;
                if alpha > 0.0 {
                    v[tg + i] = blas_madd(t * alpha, v[w + i], v[tg + i]);
                }
            }
            let ww = ddot(&v[w..w + p], &v[w..w + p]);
            v[PREDUC] = blas_madd(
                t,
                blas_madd(1.0 - 0.5 * t, gts, 0.5 * alpha * t * ww),
                v[PREDUC],
            );
            let Some((j, low)) = hit else { break };
            if j + 1 != p {
                shifted = true;
                self.iv[map + n + p - 1] = (j + 1) as i32;
                shift(v, j, p, w);
                self.iv[PIVOT + j..PIVOT + p].rotate_left(1);
                self.iv[map + j..map + p].rotate_left(1);
                v[tg + j..tg + p].rotate_left(1);
                v[dst + j..dst + p].rotate_left(1);
            }
            p -= 1;
            if low {
                self.iv[PIVOT + p] = -self.iv[PIVOT + p];
            }
            if p > 0 {
                solve(v, p, w, tg);
                gts = ddot(&v[w..w + p], &v[w..w + p]);
                backsolve(v, p, w);
            }
        }
        for i in 0..n {
            let j = self.iv[PIVOT + i].unsigned_abs() as usize - 1;
            v[step + j] = v[dst + i] / self.d[j];
        }
        for i in p..p0 {
            let entry = self.iv[PIVOT + i];
            let j = entry.unsigned_abs() as usize - 1;
            let t = if entry < 0 { -2.0 } else { 2.0 } * f64::EPSILON;
            self.iv[PIVOT + i] = entry.abs();
            v[step + j] += t * v[x + j].abs().max(v[x0 + j].abs());
        }
        for i in 0..n {
            v[x + i] = v[step + i] + v[x0 + i];
        }
        if shifted {
            for i in 0..p0 {
                v[td + i] = self.d[self.iv[PIVOT + i] as usize - 1];
            }
            if let Some(h) = self.h.as_deref_mut() {
                permute(h, v, &self.iv[map..map + p0]);
            }
            self.iv[STLSTG] = 0;
        }
        *free = p;
        done
    }
}
