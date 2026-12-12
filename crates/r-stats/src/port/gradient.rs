//! DRMNF/DRMNFB workspace and DS7GRD/DS3GRD finite differences.
use super::*;
impl Driver<'_> {
    pub(super) fn prepare_gradient(&mut self) {
        let Work { n, gradient, .. } = self.work;
        if self.iv[NITER] == 0 {
            self.v[gradient..gradient + n].fill(0.0);
        }
        for i in 0..n {
            let j = self.coord(i);
            let r = &self.v[algebra::row(i)..algebra::row(i + 1)];
            self.v[gradient - n + j] = ddot(r, r);
        }
        self.iv[NGCALL] -= 1;
        self.iv[SGIRC] = 0;
    }
    fn sample_at(&mut self, i: usize, irc: i32, h: f64) -> bool {
        let w = self.work.gradient - self.work.n - 6;
        self.x[i] = self.v[w + 5] + h;
        self.v[w + 4] = h;
        self.iv[SGIRC] = irc;
        self.iv[NGCALL] = self.iv[NGCALL].saturating_add(1);
        true
    }
    // SGIRC is positive for a forward sample, negative for central or
    // off-center second order samples. The latter use two additional bands.
    pub(super) fn sample(&mut self, fx: &mut f64) -> bool {
        let Work { n, gradient: g, .. } = self.work;
        let w = g - n - 6;
        let p = n as i32;
        let irc = self.iv[SGIRC];
        let mut next = 0;
        if irc == 0 {
            self.v[w] = f64::EPSILON;
            self.v[w + 1] = f64::EPSILON.sqrt();
            self.v[w + 3] = *fx;
        } else {
            let i = (irc.unsigned_abs() as usize - 1) % n;
            let h = self.v[w + 4];
            if irc > 0 {
                self.v[g + i] = (*fx - self.v[w + 3]) / h;
            } else if irc < -2 * p {
                self.v[g + i] = (4.0 * self.v[w + 2] - *fx - 3.0 * self.v[w + 3]) / h;
            } else if irc < -p {
                self.v[w + 2] = *fx;
                return self.sample_at(i, irc - p, 2.0 * h);
            } else if h >= 0.0 {
                self.v[w + 2] = *fx;
                return self.sample_at(i, irc, -h);
            } else {
                self.v[g + i] = (self.v[w + 2] - *fx) / (-2.0 * h);
            }
            self.x[i] = self.v[w + 5];
            next = i + 1;
        }
        for i in next..n {
            let (lower, upper) = self
                .bounds
                .map_or((f64::NEG_INFINITY, f64::INFINITY), |(lo, hi)| {
                    (lo[i], hi[i])
                });
            if lower >= upper {
                self.v[g + i] = 0.0;
                continue;
            }
            let index = (i + 1) as i32;
            let afx = self.v[w + 3].abs();
            let eps = self.v[w];
            let h0 = self.v[w + 1];
            let hmin = 50.0 * eps;
            let xi = self.x[i];
            self.v[w + 5] = xi;
            let axi = xi.abs();
            let scale = axi.max(1.0 / self.d[i]);
            let gi = self.v[g + i];
            let agi = gi.abs();
            let mut eta = self.v[ETA0].abs();
            if afx > 0.0 {
                eta = eta.max(agi * axi * eps / afx);
            }
            let alpha = self.v[g - n + i];
            let mut h;
            if alpha == 0.0 {
                h = scale;
            } else if gi == 0.0 || *fx == 0.0 {
                h = h0 * scale;
            } else {
                let afxeta = afx * eta;
                let a = alpha.abs();
                if gi * gi > afxeta * a {
                    h = 2.0 * (afxeta / a).sqrt();
                    h *= 1.0 - a * h / (3.0 * a * h + 4.0 * agi);
                } else {
                    h = 2.0 * (afxeta * agi).powf(1.0 / 3.0) * a.powf(-2.0 / 3.0);
                    h *= 1.0 - 2.0 * agi / (3.0 * a * h + 4.0 * agi);
                }
                h = h.max(hmin * scale);
                if a * h > 0.002 * agi {
                    let discon = 2000.0 * afxeta;
                    h = discon / (agi + blas_madd(gi, gi, a * discon).sqrt());
                    h = h.max(hmin * scale);
                    if h >= 0.02 * scale {
                        h = scale * h0.powf(2.0 / 3.0);
                    }
                    if xi - h >= lower {
                        if xi + h <= upper {
                            return self.sample_at(i, -index, h);
                        }
                        h = -h;
                        if xi + 2.0 * h >= lower {
                            return self.sample_at(i, -index - p, h);
                        }
                    } else if xi + 2.0 * h <= upper {
                        return self.sample_at(i, -index - p, h);
                    }
                    self.iv[SGIRC] = index + p;
                    self.iv[TOOBIG] = 1;
                    *fx = self.v[w + 3];
                    return false;
                }
                if h >= 0.02 * scale {
                    h = h0 * scale;
                }
                if alpha * gi < 0.0 {
                    h = -h;
                }
            }
            for h in [h, -h] {
                if self.bounds.is_none()
                    || (h > 0.0 && xi + h <= upper)
                    || (h <= 0.0 && xi + h >= lower)
                {
                    return self.sample_at(i, index, h);
                }
            }
            self.iv[SGIRC] = index + p;
            self.iv[TOOBIG] = 1;
            *fx = self.v[w + 3];
            return false;
        }
        self.iv[SGIRC] = 0;
        *fx = self.v[w + 3];
        false
    }
}
