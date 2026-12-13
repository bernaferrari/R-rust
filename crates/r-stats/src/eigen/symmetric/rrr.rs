//! Shifted representations of an unreduced tridiagonal. This follows
//! DLARRE, DLARRV, DLARRB, DLARRF and DLAR1V from the version
//! of LAPACK cited in symmetric.rs. The original block is retained for
//! implicit QL when a cluster needs another level or refinement fails.

use super::{blas_madd, dqds, rotate, split::pair_rotation};
const EPS: f64 = f64::EPSILON;

pub(super) struct Block<'a> {
    pub d: &'a mut [f64],
    pub e: &'a mut [f64],
    pub start: usize,
    pub order: usize,
    pub pivmin: f64,
    pub first_edge: f64,
    pub last_edge: f64,
}
impl Block<'_> {
    fn bounds(&self) -> (f64, f64) {
        let mut previous = self.first_edge;
        let (mut lo, mut hi) = (self.d[0], self.d[0]);
        for (i, &v) in self.d.iter().enumerate() {
            let next = self.e.get(i).map_or(self.last_edge, |x| x.abs());
            lo = lo.min(v - (next + previous));
            hi = hi.max(v + (next + previous));
            previous = next;
        }
        (lo, hi)
    }

    // DLARRK uses guarded pivots, unlike DLARRC's unguarded counts.
    fn count(&self, point: f64, guard: bool) -> usize {
        let pivot = |x: f64| {
            if guard && x.abs() < self.pivmin {
                -self.pivmin
            } else {
                x
            }
        };
        let mut p = pivot(self.d[0] - point);
        let mut count = usize::from(p <= 0.);
        for (&d, &e) in self.d[1..].iter().zip(self.e.iter()) {
            let v = e * e / p;
            p = pivot(if guard { d - v - point } else { d - point - v });
            count += usize::from(p <= 0.);
        }
        count
    }

    fn bracket<E>(
        &self,
        gl: f64,
        gu: f64,
        index: usize,
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<Option<f64>, E> {
        let pad = 2. * gl.abs().max(gu.abs()) * EPS * self.d.len() as f64;
        let mut left = gl - pad - 4. * self.pivmin;
        let mut right = gu + pad + 4. * self.pivmin;
        // Bounded even when the interval contains a subnormal root.
        for step in 0..=2048 {
            if step % 16 == 0 {
                poll()?;
            }
            let mid = 0.5 * (left + right);
            if right - left < (4. * self.pivmin).max(EPS.sqrt() * left.abs().max(right.abs())) {
                let sign = if index == 1 { -1. } else { 1. };
                let edge = mid + sign * (0.5 * (right - left));
                return Ok(Some(
                    blas_madd(sign * 100. * EPS, edge.abs(), edge).clamp(gl, gu),
                ));
            }
            if mid == left || mid == right {
                break;
            }
            if self.count(mid, true) >= index {
                right = mid
            } else {
                left = mid
            }
        }
        Ok(None)
    }

    fn factor<E>(
        &self,
        d: &mut [f64],
        l: &mut [f64],
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<Option<(f64, f64)>, E> {
        let n = d.len();
        let (gl, gu) = self.bounds();
        if !gl.is_finite() || !gu.is_finite() || gl >= gu {
            return Ok(None);
        }
        let Some(left) = self.bracket(gl, gu, 1, poll)? else {
            return Ok(None);
        };
        let Some(right) = self.bracket(gl, gu, n, poll)? else {
            return Ok(None);
        };
        let span = right - left;
        if span <= 0. {
            return Ok(None);
        }
        let lc = self.count(left + 0.25 * span, false);
        let rc = self.count(right - 0.25 * span, false);
        let (mut sigma, sign) = if lc + rc > n {
            (left, 1.)
        } else {
            (right, -1.)
        };
        let mut tau =
            blas_madd(span * EPS, self.order as f64, 2. * self.pivmin).max(2. * EPS * sigma.abs());
        for attempt in 0..6 {
            poll()?;
            d[0] = self.d[0] - sigma;
            for i in 0..n - 1 {
                l[i] = self.e[i] * (1. / d[i]);
                d[i + 1] = blas_madd(-l[i], self.e[i], self.d[i + 1] - sigma);
            }
            if d.iter().all(|x| sign * x >= 0. && x.abs() <= 64. * span) {
                // DLARNV(2), seed (1,1,1,1) per block, independent of R's RNG.
                let mut seed = (1u64 << 36) | (1 << 24) | (1 << 12) | 1;
                let mut random = || {
                    seed = seed.wrapping_mul(33952834046453) & ((1 << 48) - 1);
                    seed as f64 / (1u64 << 47) as f64 - 1.
                };
                for (i, v) in d.iter_mut().enumerate() {
                    *v *= blas_madd(if i + 1 == n { 4. * EPS } else { 8. * EPS }, random(), 1.);
                }
                for v in &mut l[..n - 1] {
                    *v *= blas_madd(8. * EPS, random(), 1.);
                }
                return Ok(Some((sigma, sign)));
            }
            if attempt == 4 {
                let pad = 2. * span * EPS * self.order as f64;
                sigma = if sign > 0. {
                    gl - pad - 4. * self.pivmin
                } else {
                    gu + pad + 4. * self.pivmin
                };
            } else {
                sigma -= sign * tau;
                tau *= 2.;
            }
        }
        Ok(None)
    }

    pub(super) fn solve<E>(
        &mut self,
        z: &mut [f64],
        work: &mut [f64],
        poll: &impl Fn() -> Result<(), E>,
    ) -> Result<bool, E> {
        let n = self.d.len();
        let (d, work) = work.split_at_mut(n);
        let (l, work) = work.split_at_mut(n);
        let (w, work) = work.split_at_mut(n);
        let Some((sigma, sign)) = self.factor(d, l, poll)? else {
            return Ok(false);
        };
        if n == 2 {
            // For a pair use the closed dqds step and a Jacobi rotation
            // of the same representation, without inverse iteration.
            let edge = l[0] * l[0] * d[0].abs();
            let (hi, lo) = dqds::dqds_pair(d[0].abs(), edge, d[1].abs());
            let (x, y) = pair_rotation(d[0], d[0] * l[0], d[1] + sign * edge);
            if !(hi.is_finite() && lo.is_finite() && x.is_finite() && y.is_finite())
                || hi - lo < 0.001 * hi
            {
                return Ok(false);
            }
            rotate(z, self.order, self.start, x, y);
            let (large, small) = if sign > 0. { (hi, lo) } else { (-lo, -hi) };
            self.d[0] = sigma + large;
            self.d[1] = sigma + small;
            self.e[0] = 0.;
            return Ok(true);
        }
        let rows = work.as_chunks_mut::<4>().0;
        for (i, row) in rows.iter_mut().enumerate() {
            let q = d[i].abs();
            let e = if i + 1 == n { 0. } else { l[i] * l[i] * q };
            *row = [q, 0., e, 0.];
        }
        if !dqds::solve(rows, poll)? {
            return Ok(false);
        }
        for (v, row) in w.iter_mut().zip(rows.iter()) {
            *v = sign * row[0];
        }
        w.sort_unstable_by(f64::total_cmp);
        let tol = 4. * (n as f64).ln() * EPS;
        let gap = |a: f64, b: f64| (b - tol * b.abs()) - (a + tol * a.abs());
        let columns = &mut z[self.start * self.order..(self.start + n) * self.order];
        let parent = Representation { d, l };
        let (gl, gu) = self.bounds();
        let mut first = 0;
        let mut previous_gap = f64::INFINITY;
        // Reuse the ping-pong qd storage. Two linear arrays hold the
        // current child representation, the other two hold the transforms.
        let (cd, rest) = work.split_at_mut(n);
        let (cl, rest) = rest.split_at_mut(n);
        let rows = rest.as_chunks_mut::<2>().0;
        let error = |v: f64| tol * v.abs();
        let complete = 'basis: {
            while first < n {
                poll()?;
                // DSTEMR MINRGP. Use a child representation whenever an
                // adjacent pair lacks sufficient relative separation.
                let mut end = first;
                while end + 1 < n
                    && (w[end] == w[end + 1] || gap(w[end], w[end + 1]) < 0.001 * w[end].abs())
                {
                    end += 1;
                }
                let next_gap = if end + 1 < n {
                    gap(w[end], w[end + 1])
                } else {
                    f64::INFINITY
                };
                let (repr, shift) = if end > first {
                    let Some((lb, le)) = parent.bisect(first, w[first], error(w[first]), 2. * EPS)
                    else {
                        break 'basis false;
                    };
                    let Some((rb, re)) = parent.bisect(end, w[end], error(w[end]), 2. * EPS) else {
                        break 'basis false;
                    };
                    w[first] = lb;
                    w[end] = rb;
                    // DLARRF: first left shift. If it causes excessive element
                    // growth or leaves another cluster, use implicit QL.
                    let tau = blas_madd(-4. * EPS, (lb - le).abs(), lb - le);
                    let mut s = -tau;
                    for j in 0..n {
                        cd[j] = d[j] + s;
                        if !cd[j].is_finite()
                            || cd[j].abs() < self.pivmin
                            || cd[j].abs() > 8. * (gu - gl)
                        {
                            break 'basis false;
                        }
                        if j + 1 < n {
                            cl[j] = (d[j] * l[j]) / cd[j];
                            s = blas_madd(s * cl[j], l[j], -tau);
                        }
                    }

                    let child = Representation { d: cd, l: cl };
                    for (i, v) in w.iter_mut().enumerate().take(end + 1).skip(first) {
                        poll()?;
                        let rel = *v - tau;
                        let original = if i == first {
                            le
                        } else if i == end {
                            re
                        } else {
                            error(*v)
                        };
                        let radius = original + (3. * EPS * v.abs() + 4. * EPS * rel.abs());
                        let Some((lambda, err)) = child.bisect(i, rel, radius, EPS.sqrt() * 5e-3)
                        else {
                            break 'basis false;
                        };
                        *v = lambda;
                        // The vector column is still empty. Store the bisection
                        // interval radius there until inverse iteration starts.
                        columns[i * self.order + self.start] = err;
                    }
                    if w[first..=end]
                        .windows(2)
                        .any(|v| v[0] == v[1] || gap(v[0], v[1]) < 0.001 * v[0].abs())
                    {
                        break 'basis false;
                    }
                    (child, sigma + tau)
                } else {
                    (Representation { d, l }, sigma)
                };
                for i in first..=end {
                    poll()?;
                    let lambda = w[i];
                    let right = if i == end {
                        next_gap
                    } else {
                        gap(lambda, w[i + 1])
                    };
                    let sep = if i == 0 || i + 1 == n {
                        EPS * (lambda.abs() + error(lambda))
                    } else {
                        right.min(previous_gap)
                    };
                    let offset = i * self.order + self.start;
                    let vector = &mut columns[offset..offset + n];
                    let Some(value) = repr.eigenvector(
                        lambda,
                        sep,
                        if end > first {
                            vector[0]
                        } else {
                            tol * lambda.abs()
                        },
                        i,
                        vector,
                        rows,
                    ) else {
                        break 'basis false;
                    };
                    w[i] = value + shift;
                    previous_gap = right;
                }

                first = end + 1;
            }
            true
        };
        if !complete {
            for (j, col) in columns.chunks_exact_mut(self.order).enumerate() {
                col[self.start..self.start + n].fill(0.);
                col[self.start + j] = 1.;
            }
            return Ok(false);
        }
        self.d.copy_from_slice(w);
        self.e.fill(0.);
        Ok(true)
    }
}

struct Representation<'a> {
    d: &'a [f64],
    l: &'a [f64],
}
impl Representation<'_> {
    // DLANEG, twist at the final row. Recover the limiting quotient
    // on an infinite pivot as in the reference slow path.
    fn neg(&self, x: f64) -> usize {
        let mut t = -x;
        let mut neg = 0;
        for i in 0..self.d.len() - 1 {
            let p = self.d[i] + t;
            if p < 0. {
                neg += 1;
            }
            let lld = (self.d[i] * self.l[i]) * self.l[i];
            let ratio = t / p;
            t = blas_madd(if ratio.is_nan() { 1. } else { ratio }, lld, -x);
        }
        neg + usize::from((t + x) + (self.d[self.d.len() - 1] - x) < 0.)
    }
    // DLARRB. Expand to a valid Sturm interval, then bisect. Failed
    // brackets or insufficient separation defer the entire block to QL.
    fn bisect(&self, index: usize, x: f64, err: f64, rtol: f64) -> Option<(f64, f64)> {
        let mut lo = x - err;
        let mut hi = x + err;
        let mut back = err;
        for _ in 0..64 {
            if self.neg(lo) <= index {
                break;
            }
            lo -= back;
            back *= 2.;
        }
        back = err;
        for _ in 0..64 {
            if self.neg(hi) > index {
                break;
            }
            hi += back;
            back *= 2.;
        }
        if self.neg(lo) > index || self.neg(hi) <= index {
            return None;
        }
        for _ in 0..128 {
            let mid = (lo + hi) * 0.5;
            if hi - mid <= rtol * lo.abs().max(hi.abs()) {
                return Some((mid, hi - mid));
            }
            if self.neg(mid) <= index {
                lo = mid
            } else {
                hi = mid
            }
        }
        None
    }
    fn eigenvector(
        &self,
        mut lambda: f64,
        gap: f64,
        radius: f64,
        index: usize,
        vector: &mut [f64],
        work: &mut [[f64; 2]],
    ) -> Option<f64> {
        let n = self.d.len();
        let support = if index == 0 || index + 1 == n {
            0.
        } else {
            gap * EPS
        };
        let tol = 4. * (n as f64).ln() * EPS;
        let (mut lower, mut upper) = (lambda - radius, lambda + radius);
        let mut twist = None;
        for _ in 0..10 {
            // DLAR1V. The forward transform stores multipliers in slot
            // zero and Schur complements in slot one. Reuse each Schur
            // slot for the reverse multiplier once the twist test reads it.
            let mut negative = 0;
            let pivot = twist.unwrap_or(0);
            let mut s = -lambda;
            work[0][1] = 0.;
            for i in 0..twist.unwrap_or(n - 1) {
                let plus = self.d[i] + s;
                if i < pivot && plus < 0. {
                    negative += 1;
                }
                work[i][0] = self.l[i] * self.d[i] / plus;
                work[i + 1][1] = s * work[i][0] * self.l[i];
                s = work[i + 1][1] - lambda;
            }
            let mut reverse = self.d[n - 1] - lambda;
            let mut gamma = f64::INFINITY;
            let mut at = 0;
            for i in (pivot..n).rev() {
                let forward = work[i][1];
                if i + 1 < n {
                    let lld = (self.l[i] * self.d[i]) * self.l[i];
                    let minus = lld + reverse;
                    if minus < 0. {
                        negative += 1;
                    }
                    let ratio = self.d[i] / minus;
                    work[i][1] = self.l[i] * ratio;
                    reverse = blas_madd(reverse, ratio, -lambda);
                }
                if twist.is_some() && i != pivot {
                    continue;
                }
                let mut g = forward + reverse;
                if i == pivot && g < 0. {
                    negative += 1;
                }
                if g == 0. {
                    g = EPS * forward;
                }
                // Prefer the last index on ties, as in the forward scan.
                if g.abs() < gamma.abs() {
                    gamma = g;
                    at = i;
                }
            }
            if !gamma.is_finite() {
                return None;
            }
            twist = Some(at);
            vector.fill(0.);
            vector[at] = 1.;
            let mut norm = 1.;
            for i in (0..at).rev() {
                let t = -work[i][0] * vector[i + 1];
                if (t.abs() + vector[i + 1].abs()) * (self.l[i] * self.d[i]).abs() < support {
                    break;
                }
                vector[i] = t;
                norm = blas_madd(t, t, norm);
            }
            for i in at..n - 1 {
                let t = -work[i][1] * vector[i];
                if (t.abs() + vector[i].abs()) * (self.l[i] * self.d[i]).abs() < support {
                    break;
                }
                vector[i + 1] = t;
                norm = blas_madd(t, t, norm);
            }
            if !norm.is_finite() {
                return None;
            }
            let inv = (1. / norm).sqrt();
            let correction = gamma * (1. / norm);
            if gamma.abs() * inv <= tol * gap || correction.abs() <= 2. * EPS * lambda.abs() {
                for x in vector {
                    *x *= inv;
                }
                return Some(lambda);
            }
            // DLARRV's safeguarded Rayleigh quotient step. A correction that
            // crosses a bracket or moves against the inertia count requires
            // bisection. Fall back on the intact tridiagonal in that case.
            let next = lambda + correction;
            if index < negative {
                upper = lambda;
            } else {
                lower = lambda;
            }
            if next < lower || next > upper {
                return None;
            }
            lambda = next;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn block<'a>(d: &'a mut [f64], e: &'a mut [f64]) -> Block<'a> {
        Block {
            start: 0,
            order: d.len(),
            d,
            e,
            pivmin: f64::MIN_POSITIVE,
            first_edge: 0.,
            last_edge: 0.,
        }
    }

    #[test]
    fn resolves_separated_children_of_a_cluster() {
        let mut d = [0.; 4];
        let mut e = [1., 1e-8, 1.];
        let mut z = [0.; 16];
        assert!(
            block(&mut d, &mut e)
                .solve(&mut z, &mut [0.; 28], &|| Ok::<_, ()>(()))
                .unwrap()
        );
        for (i, target) in [-1. - 5e-9, -1. + 5e-9, 1. - 5e-9, 1. + 5e-9]
            .iter()
            .enumerate()
        {
            assert!((d[i] - target).abs() < 32. * EPS);
            for j in 0..4 {
                let dot = (0..4).map(|k| z[i * 4 + k] * z[j * 4 + k]).sum::<f64>();
                let expected = if i == j { 1. } else { 0. };
                assert!((dot - expected).abs() < 128. * EPS);
            }
        }
    }

    #[test]
    fn cluster_preserves_tridiagonal_and_basis_for_ql() {
        // Three weakly coupled pairs. The closer two need a second
        // representation even after shifting the outer cluster.
        let diag = [0.; 6];
        let edges = [1., 1e-8, 1., 1e-8, 1.0001];
        let basis = std::array::from_fn::<_, 36, _>(|i| if i % 7 == 0 { 1. } else { 0. });
        let (mut d, mut e, mut z) = (diag, edges, basis);
        assert!(
            !block(&mut d, &mut e)
                .solve(&mut z, &mut [0.; 42], &|| Ok::<_, ()>(()))
                .unwrap()
        );
        assert_eq!(d, diag);
        assert_eq!(e, edges);
        assert_eq!(z, basis);
    }

    #[test]
    fn poll_interrupts_representation_before_publication() {
        let mut d = [1., 2., 3., 4.];
        let mut e = [1., 1., 1.];
        let calls = Cell::new(0);
        let poll = || {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                Err("interrupted")
            } else {
                Ok(())
            }
        };
        assert_eq!(
            block(&mut d, &mut e).solve(&mut [0.; 16], &mut [0.; 28], &poll),
            Err("interrupted")
        );
        assert_eq!(d, [1., 2., 3., 4.]);
        assert_eq!(e, [1., 1., 1.]);
    }

    #[test]
    fn separated_eigenvectors_reconstruct_tridiagonal_for_either_shift() {
        for sign in [-1., 1.] {
            let diag = [2., -1., 4., 5., 3., 20.].map(|x| x * sign);
            let edges = [1., -2., 0.25, 1., -0.5];
            let (mut d, mut e, mut z) = (diag, edges, [0.; 36]);
            assert!(
                block(&mut d, &mut e)
                    .solve(&mut z, &mut [0.; 42], &|| Ok::<_, ()>(()))
                    .unwrap()
            );
            assert_eq!(e, [0.; 5]);
            for i in 0..6 {
                for j in 0..6 {
                    let dot = (0..6).map(|k| z[i * 6 + k] * z[j * 6 + k]).sum::<f64>();
                    let a = (0..6)
                        .map(|k| z[k * 6 + i] * d[k] * z[k * 6 + j])
                        .sum::<f64>();
                    let expected = if i == j {
                        diag[i]
                    } else if i.abs_diff(j) == 1 {
                        edges[i.min(j)]
                    } else {
                        0.
                    };
                    let identity = if i == j { 1. } else { 0. };
                    assert!((dot - identity).abs() < 128. * EPS);
                    assert!((a - expected).abs() < 128. * EPS * 20.);
                }
            }
        }
    }
}
