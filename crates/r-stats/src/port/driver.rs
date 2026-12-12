//! Reverse-communication dispatch. State in IV/V persists between calls.
use super::*;
use algebra::{multiply, row, shift, transpose};
use assess::assess;

impl<'a> Iteration<'a> {
    /// Advance to the next callback request or terminal code. DITSUM is
    /// streamed before the next step can overwrite x.
    pub fn advance(self, trace: impl FnMut(i32, f64, &[f64])) -> Result<(), &'static str> {
        self.run(None, trace)
    }

    /// Advance DRMNH or DRMNHB. Supply the lower triangle packed by row
    /// after each gradient request. Keep it between objective requests.
    pub fn advance_hessian(
        self,
        h: &'a mut [f64],
        trace: impl FnMut(i32, f64, &[f64]),
    ) -> Result<(), &'static str> {
        self.run(Some(h), trace)
    }
    fn run(
        self,
        h: Option<&'a mut [f64]>,
        mut trace: impl FnMut(i32, f64, &[f64]),
    ) -> Result<(), &'static str> {
        let Self {
            bounds,
            d,
            fx,
            g,
            iv,
            v,
            x,
        } = self;
        let n = x.len();
        if n == 0
            || n > 46340
            || n != d.len()
            || g.as_ref().is_some_and(|a| a.len() != n)
            || bounds.is_some_and(|(a, b)| a.len() != n || b.len() != n)
        {
            return Err("invalid PORT vector dimensions");
        }
        if iv.is_empty() {
            return Err("empty PORT integer workspace");
        }
        if iv[0] == 0 {
            ivset(2, iv, v)?;
        }
        if iv.len() < PIVOT {
            iv[0] = 15;
            return Ok(());
        }
        if v.len() < L {
            iv[0] = 16;
            return Ok(());
        }
        if iv[50] != 2 {
            iv[0] = 67;
            return Ok(());
        }
        let bounded = bounds.is_some();
        let second = h.is_some();
        if second
            && (g.is_none()
                || h.as_ref()
                    .is_some_and(|matrix| matrix.len() != n * (n + 1) / 2))
        {
            return Err("invalid PORT Hessian dimensions or missing gradient");
        }
        let work = if second {
            Work::hessian(n, bounded)
        } else {
            Work::new(n, bounded)
        };
        let capacity = if second {
            work.newton + 4 * n + 7
        } else if g.is_some() {
            work.gradient - n - 6
        } else {
            work.gradient + n
        };
        let icap = PIVOT
            + if !bounded {
                0
            } else if second {
                3 * n
            } else {
                n
            };
        let initial = matches!(iv[0], 12 | 13);
        if initial {
            // Recompute offsets from vector sizes. The caller may have edited
            // control slots, but workspace pointers are never trusted.
            if iv[LMAT] != 72 || iv[PERM] != 60 || iv[48] != 47 {
                return Err("invalid PORT workspace offsets");
            }
            iv[43] = icap as i32;
            iv[44] = capacity as i32;
            iv[IVNEED] = 0;
            iv[VNEED] = 0;
        }
        if iv.len() < icap {
            iv[0] = 15;
            return Ok(());
        }
        if v.len() < capacity {
            iv[0] = 16;
            return Ok(());
        }
        if initial {
            iv[NEXTIV] = (icap + 1) as i32;
            iv[NEXTV] = 72;
            if iv[0] == 12 && g.is_some() {
                setup::check(iv, v, d);
                if iv[0] != 12 {
                    return Ok(());
                }
            }
            iv[X0] = (work.x0 + 1) as i32;
            iv[STEP] = (work.step + 1) as i32;
            if second {
                iv[DTOL] = (row(n) + 1) as i32;
            }
            if !bounded || !second {
                iv[STLSTG] = (work.saved + 1) as i32;
            }
            if !bounded && !second {
                iv[G0] = (work.g0 + 1) as i32;
            }
            iv[NWTSTP] = (work.newton + 1) as i32;
            iv[DG] = (work.dg + 1) as i32;
            iv[NEXTV] = (capacity + 1) as i32;
            if g.is_none() {
                iv[G] = (work.gradient + 1) as i32;
            }
            if iv[0] == 13 {
                iv[0] = 14;
                return Ok(());
            }
        }
        if iv[0] == 14 || (initial && g.is_none()) {
            setup::check(iv, v, d);
            if !matches!(iv[0], 12 | 14) {
                return Ok(());
            }
        } else if !initial {
            if !matches!(iv[0], 1 | 2)
                || iv[37] != n as i32
                || !matches!(iv[MODE], -1 | 0)
                || iv[NITER] < 0
                || iv[NGCALL] < 0
                || iv[NFCALL] < 1
                || iv[STGLIM] != 1
                || matches!(iv[STAGE], i32::MIN | i32::MAX)
            {
                return Err("invalid PORT continuation");
            }
            if bounded
                && (!(0..=n as i32).contains(&iv[NC])
                    || iv[PIVOT..PIVOT + n]
                        .iter()
                        .any(|&j| !(1..=n as i32).contains(&j)))
            {
                return Err("invalid PORT permutation");
            }
            if g.is_none() && !(-(3 * n as i32)..=n as i32).contains(&iv[SGIRC]) {
                return Err("invalid PORT gradient index");
            }
        }
        let mut drv = Driver {
            bounds,
            d,
            g: g.as_deref(),
            h,
            iv,
            v,
            x,
            work,
        };
        if initial || drv.iv[0] == 14 {
            drv.initialize();
            if drv.iv[0] > 2 {
                drv.report(&mut trace)
            }
            return Ok(());
        }
        // DRMNF/DRMNFB request further objective samples while the finite
        // difference gradient is incomplete, then resume DRMNG/DRMNGB.
        let mut fx = fx;
        if drv.g.is_none() && drv.iv[0] == 2 && drv.iv[TOOBIG] == 0 && drv.sample(&mut fx) {
            return Ok(());
        }
        loop {
            drv.iterate(fx, &mut trace)?;
            if drv.iv[0] != 2 || drv.g.is_some() {
                return Ok(());
            }
            drv.prepare_gradient();
            fx = drv.v[F];
            if drv.sample(&mut fx) {
                return Ok(());
            }
        }
    }
}

impl Driver<'_> {
    fn initialize(&mut self) {
        let n = self.work.n;
        let iv = &mut self.iv;
        iv[NITER] = 0;
        iv[NFCALL] = 1;
        iv[NGCALL] = 1;
        iv[NFGCAL] = 1;
        iv[MODE] = -1;
        iv[MODEL] = 1;
        iv[STGLIM] = 1;
        iv[STAGE] = 0;
        if self.g.is_none() {
            iv[SGIRC] = 0;
        }
        iv[TOOBIG] = 0;
        iv[CNVCOD] = 0;
        iv[RADINC] = 0;
        self.v[RAD0] = 0.0;
        if let Some((lo, hi)) = self.bounds {
            iv[NC] = n as i32;
            for i in 0..n {
                iv[PIVOT + i] = (i + 1) as i32;
                if lo[i] > hi[i] {
                    iv[0] = 82;
                    return;
                }
            }
        }
        if self.v[DINIT] >= 0.0 {
            self.d.fill(self.v[DINIT]);
        }
        if self.h.is_some() {
            self.v[STPPAR] = 0.0;
            let dtol = row(n);
            for (base, init) in [(dtol, self.v[38]), (dtol + n, self.v[39])] {
                if init > 0.0 {
                    self.v[base..base + n].fill(init);
                }
            }
        } else if iv[INITH] == 1 {
            self.v[L..self.work.x0].fill(0.0);
            for (i, &d) in self.d.iter().enumerate() {
                self.v[row(i) + i] = if d <= 0.0 { 1.0 } else { d };
            }
        }
        self.objective();
    }
    fn objective(&mut self) {
        self.iv[0] = 1;
        if let Some((lo, hi)) = self.bounds {
            for (i, xi) in self.x.iter_mut().enumerate() {
                if *xi < lo[i] {
                    *xi = lo[i];
                }
                if *xi > hi[i] {
                    *xi = hi[i];
                }
            }
        }
    }
    fn report(&self, trace: &mut impl FnMut(i32, f64, &[f64])) {
        let interval = self.iv[18];
        if interval != 0 && self.iv[NITER].checked_rem(interval) == Some(0) {
            trace(self.iv[NITER], self.v[F], self.x)
        }
    }
    fn relative_distance(&mut self) {
        let mut err = 0.0f64;
        let mut size = 0.0f64;
        for (i, &x) in self.x.iter().enumerate() {
            let x0 = self.v[self.work.x0 + i];
            err = err.max((self.d[i] * (x - x0)).abs());
            size = size.max(self.d[i] * (x.abs() + x0.abs()));
        }
        self.v[RELDX] = if size > 0.0 { err / size } else { 0.0 };
    }
    fn active_set(&mut self) {
        let Work { n, dg, newton, .. } = self.work;
        let mut free = n;
        if let Some((lo, hi)) = self.bounds {
            let fixed = n - self.iv[NC] as usize;
            for i in (0..n).rev() {
                let j = self.coord(i);
                if lo[j] >= hi[j]
                    || (self.x[j] <= lo[j] && self.grad(j) > 0.0)
                    || (self.x[j] >= hi[j] && self.grad(j) < 0.0)
                {
                    if i + 1 < free {
                        self.iv[PIVOT + i..PIVOT + free].rotate_left(1);
                        shift(self.v, i, free, newton + n);
                    }
                    free -= 1;
                } else if n - i <= fixed {
                    self.iv[CNVCOD] = 0;
                }
            }
            self.iv[NC] = free as i32;
        }
        self.v[DGNORM] = 0.0;
        if free > 0 {
            for i in 0..n {
                let j = self.coord(i);
                self.v[dg + i] = self.grad(j) / self.d[j];
            }
            self.v[DGNORM] = dnrm2(&self.v[dg..dg + free]);
        }
    }
    fn request_gradient(&mut self) {
        if self.h.is_some() {
            self.iv[NGCALL] = self.iv[NGCALL].saturating_add(1);
            self.iv[TOOBIG] = 0;
            self.objective();
            self.iv[0] = 2;
            return;
        }
        let Work { n, g0, .. } = self.work;
        if self.bounds.is_some() {
            for i in 0..n {
                self.v[g0 + i] = self.grad(i);
            }
            self.iv[TOOBIG] = 0;
        }
        self.iv[NGCALL] = self.iv[NGCALL].saturating_add(1);
        self.iv[0] = 2;
    }
    fn accepted(&mut self) {
        if self.h.is_some() {
            if self.iv[IRC] == 3 {
                self.predicted_gradient();
            }
            self.request_gradient();
            return;
        }
        let Work {
            n, x0, step, saved, ..
        } = self.work;
        if self.bounds.is_some() {
            for i in 0..n {
                self.v[step + i] = self.x[i] - self.v[x0 + i];
            }
            if self.iv[IRC] == 3 {
                for i in 0..n {
                    self.v[x0 + i] = self.v[step + self.coord(i)];
                }
                transpose(self.v, n, saved, x0);
                multiply(self.v, n, x0, saved);
                for i in 0..n {
                    let j = self.coord(i);
                    self.v[saved + j] = self.v[x0 + i];
                }
            }
        } else if self.iv[IRC] == 3 {
            transpose(self.v, n, saved, step);
            multiply(self.v, n, saved, saved);
        }
        self.request_gradient();
    }
    fn difference(&mut self) {
        let Work {
            n,
            g0,
            step,
            saved,
            x0,
            newton,
            ..
        } = self.work;
        for i in 0..n {
            self.v[g0 + i] = self.grad(i) - self.v[g0 + i];
        }
        if self.iv[IRC] == 3 {
            for i in 0..n {
                self.v[saved + i] = (self.v[saved + i] - self.v[g0 + i]) / self.d[i];
            }
            let g = self
                .g
                .unwrap_or_else(|| &self.v[self.work.gradient..self.work.gradient + n]);
            if dnrm2(&self.v[saved..saved + n]) <= self.v[DGNORM] * self.v[TUNER4]
                || ddot(g, &self.v[step..step + n]) < self.v[GTSTEP] * self.v[TUNER5]
            {
                self.v[RADFAC] = self.v[INCFAC];
            }
        }
        if self.bounds.is_some() {
            // DV7IPR uses a temporary copy. These two scratch vectors are
            // overwritten by DW7ZBF immediately after the permutation.
            self.v.copy_within(step..step + n, x0);
            self.v.copy_within(g0..g0 + n, newton);
            for i in 0..n {
                let j = self.coord(i);
                self.v[step + i] = self.v[x0 + j];
                self.v[g0 + i] = self.v[newton + j];
            }
        }
        self.update();
        self.iv[0] = 2;
    }
    fn finish(&mut self, trace: &mut impl FnMut(i32, f64, &[f64])) {
        self.iv[0] = self.iv[CNVCOD];
        self.iv[CNVCOD] = 0;
        self.report(trace);
    }
    fn iterate(
        &mut self,
        fx: f64,
        trace: &mut impl FnMut(i32, f64, &[f64]),
    ) -> Result<(), &'static str> {
        let Work {
            n,
            x0,
            step,
            saved,
            g0,
            ..
        } = self.work;
        let bounded = self.bounds.is_some();
        let mut assess_now = self.iv[0] == 1;
        if assess_now {
            self.v[F] = fx;
            if self.iv[MODE] < 0 {
                self.v[F0] = fx;
                self.iv[0] = 2;
                if self.iv[TOOBIG] != 0 {
                    self.iv[0] = 63;
                    self.report(trace);
                }
                return Ok(());
            }
        } else {
            if self.iv[TOOBIG] != 0 {
                self.iv[0] = 65;
                self.report(trace);
                return Ok(());
            }
            if self.h.is_some() {
                self.scale_hessian();
            } else {
                self.active_set();
            }
            if self.iv[CNVCOD] != 0 {
                self.finish(trace);
                return Ok(());
            }
            if self.iv[MODE] == 0 {
                if self.h.is_some() {
                    self.test_gradient();
                } else {
                    self.difference()
                }
            } else {
                self.v[RADIUS] = if self.h.is_some() {
                    self.v[LMAX0] / (1.0 + self.v[PHMXFC])
                } else {
                    self.v[LMAX0]
                };
                self.iv[MODE] = 0;
            }
            self.report(trace);
            let count = self.iv[NITER];
            if count >= self.iv[MXITER] {
                self.iv[0] = 10;
                self.report(trace);
                return Ok(());
            }
            self.iv[NITER] = count + 1;
            if count > 0 {
                let distance = if self.h.is_some() {
                    for i in 0..n {
                        self.v[step + i] *= self.d[i];
                    }
                    dnrm2(&self.v[step..step + n])
                } else {
                    self.v[DSTNRM]
                };
                let t = self.v[RADFAC] * distance;
                if !bounded || self.v[RADFAC] < 1.0 || t > self.v[RADIUS] {
                    self.v[RADIUS] = t;
                }
            }
            self.v[F0] = self.v[F];
            self.iv[IRC] = 4;
            self.iv[KAGQT] = -1;
            self.v[x0..x0 + n].copy_from_slice(self.x);
            if !bounded && self.h.is_none() {
                for i in 0..n {
                    self.v[g0 + i] = self.grad(i);
                }
            }
        }
        let mut singular = false;
        // A normal step returns at the next request. Bound the internal retry
        // path for malformed state or nonfinite calculations.
        for _ in 0..1024 {
            let mut restore = 3;
            if !assess_now {
                if !singular && self.iv[NFCALL] >= self.iv[MXFCAL] {
                    self.iv[0] = 9;
                    if self.v[F] >= self.v[F0] {
                        self.report(trace);
                    } else {
                        self.iv[CNVCOD] = 9;
                        self.request_gradient();
                    }
                    return Ok(());
                }
                if self.h.is_some() {
                    self.hessian_step()?;
                } else if let Some((lo, hi)) = self.bounds {
                    self.bounded_step(lo, hi)
                } else {
                    self.unbounded_step()
                }
                if self.iv[IRC] == 6 {
                    if self.iv[RESTOR] == 2 {
                        restore = 2;
                    }
                } else {
                    self.iv[TOOBIG] = 0;
                    // DRMNG skips the objective when DSTNRM <= 0. A NaN
                    // from nonfinite scales does not satisfy that comparison.
                    if self.v[DSTNRM].is_nan() || self.v[DSTNRM] > 0.0 {
                        if self.iv[IRC] == 5
                            && self.v[RADFAC] > 1.0
                            && self.v[PREDUC] <= 1.2 * self.v[FDIF]
                        {
                            if self.iv[RESTOR] == 2 {
                                restore = 0;
                            }
                        } else {
                            for i in 0..n {
                                self.x[i] = self.v[step + i] + self.v[x0 + i];
                            }
                            self.iv[NFCALL] += 1;
                            self.objective();
                            return Ok(());
                        }
                    }
                }
            }
            assess_now = false;
            self.relative_distance();
            assess(self.iv, self.v);
            match self.iv[RESTOR] {
                1 => self.x.copy_from_slice(&self.v[x0..x0 + n]),
                2 => {
                    if bounded {
                        self.v[saved..saved + n].copy_from_slice(self.x)
                    } else {
                        self.v.copy_within(step..step + n, saved)
                    }
                }
                3 => {
                    if bounded {
                        self.x.copy_from_slice(&self.v[saved..saved + n]);
                        for i in 0..n {
                            self.v[step + i] = self.x[i] - self.v[x0 + i];
                        }
                    } else {
                        self.v.copy_within(saved..saved + n, step);
                        for i in 0..n {
                            self.x[i] = self.v[step + i] + self.v[x0 + i];
                        }
                    }
                    self.relative_distance();
                    self.iv[RESTOR] = restore;
                }
                _ => {}
            }
            match self.iv[IRC] {
                1 | 5 => {
                    self.v[RADIUS] = self.v[RADFAC] * self.v[DSTNRM];
                    singular = false;
                }
                6 => {
                    self.v[RADIUS] = self.v[LMAXS];
                    singular = true;
                }
                2..=4 => {
                    self.accepted();
                    return Ok(());
                }
                7..=12 => {
                    self.iv[CNVCOD] = self.iv[IRC] - 4;
                    if self.v[F] >= self.v[F0] || self.iv[XIRC] == 14 {
                        self.finish(trace)
                    } else {
                        self.iv[XIRC] = 14;
                        self.accepted();
                    }
                    return Ok(());
                }
                _ => {
                    self.iv[0] = 64;
                    self.report(trace);
                    return Ok(());
                }
            }
        }
        Err("PORT step did not complete")
    }
}
