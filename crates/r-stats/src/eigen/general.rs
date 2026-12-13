//! Small real nonsymmetric eigenvalue problems, without eigenvectors.
//! Adapted from DGEEV, DGEBAL, DGEHD2, DLAHQR and DLANV2 in GNU R's
//! src/modules/lapack/dlapack.f at bac583951b728e97b9786804d3b4081f0fe18df5.
//! See docs/license-provenance.md for the netlib LAPACK license.

use super::symmetric::{hypot, reflector};
use crate::{blas_madd as madd, qr::dnrm2};
use std::ops::{Index, IndexMut, Range};

// DHSEQR uses the unblocked double-shift iteration up to IPARMQ's NMIN.
pub(super) const CROSSOVER: usize = 75;
type Root = (f64, f64);
struct Matrix<'a> {
    n: usize,
    data: &'a mut [f64],
}

impl Index<(usize, usize)> for Matrix<'_> {
    type Output = f64;
    fn index(&self, (i, j): (usize, usize)) -> &f64 {
        &self.data[i + j * self.n]
    }
}
impl IndexMut<(usize, usize)> for Matrix<'_> {
    fn index_mut(&mut self, (i, j): (usize, usize)) -> &mut f64 {
        &mut self.data[i + j * self.n]
    }
}

impl Matrix<'_> {
    fn exchange(&mut self, i: usize, j: usize) {
        if i != j {
            for k in 0..self.n {
                self.data.swap(i + k * self.n, j + k * self.n);
            }
            for k in 0..self.n {
                self.data.swap(k + i * self.n, k + j * self.n);
            }
        }
    }

    // DGEBAL, job B. Isolate eigenvalues that need no QR iteration.
    fn isolate(&mut self) -> Range<usize> {
        let (mut lo, mut hi) = (0, self.n);
        loop {
            let old = hi;
            for i in (0..old).rev() {
                if (0..hi).all(|j| i == j || self[(i, j)] == 0.) {
                    hi -= 1;
                    self.exchange(i, hi);
                }
            }
            if old == hi || hi <= 1 {
                break;
            }
        }
        loop {
            let old = lo;
            for j in old..hi {
                if (lo..hi).all(|i| i == j || self[(i, j)] == 0.) {
                    self.exchange(j, lo);
                    lo += 1;
                }
            }
            if old == lo {
                break;
            }
        }
        lo..hi
    }

    // Balance each row/column pair by reciprocal powers of two. An
    // unbalanced companion matrix can lose small eigenvalues to roundoff.
    fn balance<E>(
        &mut self,
        active: Range<usize>,
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<(), E> {
        let small = f64::MIN_POSITIVE / f64::EPSILON;
        let large = 1. / small;
        let mut scales = vec![1.; self.n];
        let mut row = vec![0.; active.len()];
        loop {
            poll()?;
            let mut changed = false;
            for i in active.clone() {
                let offset = i * self.n;
                let mut col = dnrm2(&self.data[offset + active.start..offset + active.end]);
                for (t, j) in row.iter_mut().zip(active.clone()) {
                    *t = self[(i, j)];
                }
                let mut r = dnrm2(&row);
                if col == 0. || r == 0. {
                    continue;
                }
                let mut ca = (0..active.end)
                    .map(|j| self[(j, i)].abs())
                    .fold(0., f64::max);
                let mut ra = (active.start..self.n)
                    .map(|j| self[(i, j)].abs())
                    .fold(0., f64::max);
                let total = col + r;
                let mut f = 1_f64;
                while col < 0.5 * r
                    && f.max(col).max(ca) < 0.5 * large
                    && (0.5 * r).min(ra) > 2. * small
                {
                    f *= 2.;
                    col *= 2.;
                    ca *= 2.;
                    r *= 0.5;
                    ra *= 0.5;
                }
                while 0.5 * col >= r
                    && r.max(ra) < 0.5 * large
                    && f.min(0.5 * col).min(ca) > 2. * small
                {
                    f *= 0.5;
                    col *= 0.5;
                    ca *= 0.5;
                    r *= 2.;
                    ra *= 2.;
                }
                if col + r >= 0.95 * total || scales[i] * f <= small || scales[i] * f >= large {
                    continue;
                }
                scales[i] *= f;
                changed = true;
                for j in active.start..self.n {
                    self[(i, j)] /= f;
                }
                for j in 0..active.end {
                    self[(j, i)] *= f;
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }

    // DGEHD2 and DLARF1F. Accumulate the reflector tail before adding
    // its implicit leading one. The left and right DGER updates multiply
    // different factors by tau before accumulating.
    fn hessenberg<E>(
        &mut self,
        active: Range<usize>,
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<(), E> {
        let end = active.end;
        for k in active.start..end.saturating_sub(2) {
            poll()?;
            let start = k + 1;
            let tail = start + 1..end;
            let offset = k * self.n;
            let (beta, tau) = reflector(&mut self.data[offset + start..offset + end]);
            if tau != 0. {
                for i in active.start..end {
                    let mut dot = 0.;
                    for j in tail.clone() {
                        dot = madd(self[(i, j)], self[(j, k)], dot);
                    }
                    dot += self[(i, start)];
                    self[(i, start)] = madd(-tau, dot, self[(i, start)]);
                    for j in tail.clone() {
                        self[(i, j)] = madd(-tau * self[(j, k)], dot, self[(i, j)]);
                    }
                }
                for j in start..end {
                    let mut dot = 0.;
                    for i in tail.clone() {
                        dot = madd(self[(i, j)], self[(i, k)], dot);
                    }
                    dot += self[(start, j)];
                    self[(start, j)] = madd(-tau, dot, self[(start, j)]);
                    for i in tail.clone() {
                        self[(i, j)] = madd(-tau * dot, self[(i, k)], self[(i, j)]);
                    }
                }
            }
            self[(start, k)] = beta;
            self.data[offset + start + 1..offset + end].fill(0.);
        }
        Ok(())
    }
}

// DLANV2. For a nearly repeated pair, first rotate the block to
// equal diagonal entries before deciding if the pair is complex.
fn pair(a: f64, b: f64, c: f64, d: f64) -> [Root; 2] {
    if c == 0. {
        return [(a, 0.), (d, 0.)];
    }
    if b == 0. {
        return [(d, 0.), (a, 0.)];
    }
    let mut middle = a;
    let (mut upper, mut lower) = (b, c);
    if a != d || b.signum() == c.signum() {
        let delta = a - d;
        let p = 0.5 * delta;
        let big = b.abs().max(c.abs());
        let small = b.abs().min(c.abs()) * b.signum() * c.signum();
        let scale = p.abs().max(big);
        let disc = madd(p / scale, p, (big / scale) * small);
        if disc >= 4. * f64::EPSILON {
            let z = p + (scale.sqrt() * disc.sqrt()).copysign(p);
            return [(d + z, 0.), (madd(-big / z, small, d), 0.)];
        }
        let mut sigma = b + c;
        let mut diff = delta;
        let low = 2_f64.powi(-485);
        for _ in 0..=20 {
            let m = sigma.abs().max(diff.abs());
            let f = if m >= 1. / low {
                low
            } else if m <= low {
                1. / low
            } else {
                break;
            };
            sigma *= f;
            diff *= f;
        }
        let norm = hypot(sigma, diff);
        let cs = (0.5 * (1. + sigma.abs() / norm)).sqrt();
        let sn = -(0.5 * diff / (norm * cs)) * sigma.signum();
        let aa = madd(a, cs, b * sn);
        let bb = madd(b, cs, -a * sn);
        let cc = madd(c, cs, d * sn);
        let dd = madd(d, cs, -c * sn);
        middle = 0.5 * (madd(aa, cs, cc * sn) + madd(dd, cs, -bb * sn));
        upper = bb * cs + dd * sn;
        lower = cc * cs - aa * sn;
        if upper != 0. && lower != 0. && upper.signum() == lower.signum() {
            let root = (upper.abs().sqrt() * lower.abs().sqrt()).copysign(lower);
            return [(middle + root, 0.), (middle - root, 0.)];
        }
    }
    let imag = upper.abs().sqrt() * lower.abs().sqrt();
    [(middle, imag), (middle, -imag)]
}

impl Matrix<'_> {
    // DLAHQR's two-part Ahues–Tisseur test avoids splitting a block
    // solely because one of its two off-diagonal elements is tiny.
    fn negligible(&self, k: usize, active: &Range<usize>, tiny: f64) -> bool {
        let sub = self[(k, k - 1)].abs();
        if sub <= tiny {
            return true;
        }
        let a = self[(k - 1, k - 1)];
        let b = self[(k, k)];
        let mut test = a.abs() + b.abs();
        if test == 0. {
            if k > active.start + 1 {
                test += self[(k - 1, k - 2)].abs();
            }
            if k + 1 < active.end {
                test += self[(k + 1, k)].abs();
            }
        }
        if sub > f64::EPSILON * test {
            return false;
        }
        let sup = self[(k - 1, k)].abs();
        let ab = sub.max(sup);
        let ba = sub.min(sup);
        let aa = b.abs().max((a - b).abs());
        let bb = b.abs().min((a - b).abs());
        let s = aa + ab;
        ba * (ab / s) <= tiny.max(f64::EPSILON * (bb * (aa / s)))
    }

    fn shifts(&self, lo: usize, hi: usize, iter: usize) -> Root {
        let (a, b, c, d) = if iter.is_multiple_of(10) {
            let (edge, s) = if iter.is_multiple_of(20) {
                (hi, self[(hi, hi - 1)].abs() + self[(hi - 1, hi - 2)].abs())
            } else {
                (lo, self[(lo + 1, lo)].abs() + self[(lo + 2, lo + 1)].abs())
            };
            let x = madd(0.75, s, self[(edge, edge)]);
            (x, -0.4375 * s, s, x)
        } else {
            (
                self[(hi - 1, hi - 1)],
                self[(hi - 1, hi)],
                self[(hi, hi - 1)],
                self[(hi, hi)],
            )
        };
        let scale = a.abs() + b.abs() + c.abs() + d.abs();
        if scale == 0. {
            return (0., 0.);
        }
        let (a, b, c, d) = (a / scale, b / scale, c / scale, d / scale);
        let tr = (a + d) * 0.5;
        let det = madd(a - tr, d - tr, -b * c);
        let root = det.abs().sqrt();
        if det >= 0. {
            (tr * scale, root * scale)
        } else {
            let x = if (tr + root - d).abs() <= (tr - root - d).abs() {
                tr + root
            } else {
                tr - root
            };
            (x * scale, 0.)
        }
    }

    // Find the first row of the implicit Francis step. A pair of small
    // subdiagonal elements permits starting partway down the block.
    fn start(&self, lo: usize, hi: usize, (re, im): Root) -> (usize, [f64; 3]) {
        let mut m = hi - 2;
        loop {
            let a = self[(m, m)];
            let d = self[(m + 1, m + 1)];
            let sub = self[(m + 1, m)];
            let scale = (a - re).abs() + im.abs() + sub.abs();
            let sub = sub / scale;
            let mut v = [
                madd(
                    im,
                    im / scale,
                    madd(sub, self[(m, m + 1)], (a - re) * ((a - re) / scale)),
                ),
                sub * (a + d - re - re),
                sub * self[(m + 2, m + 1)],
            ];
            let norm = v[0].abs() + v[1].abs() + v[2].abs();
            for x in &mut v {
                *x /= norm;
            }
            if m == lo
                || self[(m, m - 1)].abs() * (v[1].abs() + v[2].abs())
                    <= f64::EPSILON * v[0].abs() * (self[(m - 1, m - 1)].abs() + a.abs() + d.abs())
            {
                return (m, v);
            }
            m -= 1;
        }
    }

    fn sweep(&mut self, lo: usize, hi: usize, iter: usize) {
        let (first, mut v) = self.start(lo, hi, self.shifts(lo, hi, iter));
        for k in first..hi {
            let width = 3.min(hi + 1 - k);
            if k > first {
                let offset = k + (k - 1) * self.n;
                v[..width].copy_from_slice(&self.data[offset..offset + width]);
            }
            let (beta, tau) = reflector(&mut v[..width]);
            if k > first {
                self[(k, k - 1)] = beta;
                self[(k + 1, k - 1)] = 0.;
                if width == 3 {
                    self[(k + 2, k - 1)] = 0.;
                }
            } else if first > lo {
                self[(k, k - 1)] *= 1. - tau;
            }
            // Apply the same reflector from the left and the right. Only
            // three neighboring rows or columns participate in each update.
            let apply = |data: &mut [f64], index: usize, stride: usize| {
                let i = index;
                let j = i + stride;
                let sum = madd(v[1], data[j], data[i]);
                let sum = if width == 3 {
                    madd(v[2], data[j + stride], sum)
                } else {
                    sum
                };
                data[i] = madd(-sum, tau, data[i]);
                data[j] = madd(-sum, tau * v[1], data[j]);
                if width == 3 {
                    data[j + stride] = madd(-sum, tau * v[2], data[j + stride]);
                }
            };
            for j in k..=hi {
                apply(self.data, k + j * self.n, 1);
            }
            for i in lo..=(k + 3).min(hi) {
                apply(self.data, i + k * self.n, self.n);
            }
        }
    }

    fn roots<E>(
        &mut self,
        active: Range<usize>,
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<Option<Vec<Root>>, E> {
        let mut values: Vec<_> = (0..self.n).map(|i| (self[(i, i)], 0.)).collect();
        let tiny = f64::MIN_POSITIVE * (active.len() as f64 / f64::EPSILON);
        let limit = 30 * active.len().max(10);
        let mut end = active.end;
        while end > active.start {
            let hi = end - 1;
            let mut lo = active.start;
            let mut iter = 0;
            loop {
                poll()?;
                lo = (lo + 1..=hi)
                    .rev()
                    .find(|&k| self.negligible(k, &active, tiny))
                    .unwrap_or(lo);
                if lo > active.start {
                    self[(lo, lo - 1)] = 0.;
                }
                if lo == hi {
                    values[hi] = (self[(hi, hi)], 0.);
                    break;
                }
                if lo + 1 == hi {
                    let block = pair(
                        self[(lo, lo)],
                        self[(lo, hi)],
                        self[(hi, lo)],
                        self[(hi, hi)],
                    );
                    values[lo..=hi].copy_from_slice(&block);
                    break;
                }
                if iter > limit {
                    return Ok(None);
                }
                iter += 1;
                self.sweep(lo, hi, iter);
            }
            end = lo;
        }
        Ok(Some(values))
    }
}

pub(super) fn solve<E>(
    data: &mut [f64],
    n: usize,
    poll: impl Fn() -> Result<(), E>,
) -> Result<Option<Vec<Root>>, E> {
    if n == 0 || n > CROSSOVER || data.len() != n * n {
        return Ok(None);
    }
    poll()?;
    // DGEEV scales the input before balancing to keep the Hessenberg
    // and QR transformations away from underflow and overflow.
    let largest = data.iter().fold(0_f64, |m, x| m.max(x.abs()));
    let small = f64::MIN_POSITIVE.sqrt() / f64::EPSILON;
    let target = largest.clamp(small, 1. / small);
    let scaled = largest != 0. && target != largest;
    if scaled {
        let scale = target / largest;
        for x in &mut *data {
            *x *= scale;
        }
    }
    let mut h = Matrix { n, data };
    let active = h.isolate();
    h.balance(active.clone(), &poll)?;
    h.hessenberg(active.clone(), &poll)?;
    let Some(mut roots) = h.roots(active, &poll)? else {
        return Ok(None);
    };
    if scaled {
        let scale = largest / target;
        for (real, imag) in &mut roots {
            *real *= scale;
            *imag *= scale;
        }
    }
    Ok(Some(roots))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deflates_isolated_roots_and_tracks_conjugates() {
        let mut x = [
            1., 0., 0., 0., 2., 0., 1., 0., -2., -1., 0., 0., 3., 7., 8., 9.,
        ];
        let roots = solve(&mut x, 4, || Ok::<(), ()>(())).unwrap().unwrap();
        assert_eq!(roots, [(1., 0.), (0., 1.), (0., -1.), (9., 0.)]);
    }

    #[test]
    fn validates_dimensions_and_propagates_cancellation() {
        let ok = || Ok::<(), ()>(());
        for n in [0, 2, usize::MAX] {
            assert_eq!(solve(&mut [0.], n, ok), Ok(None));
        }
        let calls = std::cell::Cell::new(0);
        let mut a = [1., 2., 3., 4., 5., 6., 7., 8., 9.];
        let result = solve(&mut a, 3, || {
            calls.set(calls.get() + 1);
            if calls.get() == 4 {
                Err("cancelled")
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err("cancelled"));
    }
}
