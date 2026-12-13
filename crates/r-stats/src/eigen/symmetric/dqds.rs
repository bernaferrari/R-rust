//! Differential quotient differences with shifts (DLASQ2–6). The four
//! entries per row are the two alternating q slots followed by the two e
//! slots. A nonpositive e terminates a block and stores its negated shift.
//! Based on the netlib LAPACK bundled with R. See symmetric.rs.

use super::{TINY, blas_madd};

type Row = [f64; 4];
const EPS: f64 = f64::EPSILON;
const TOL: f64 = 100. * EPS;
const TOL2: f64 = TOL * TOL;

// DLASQ2, N=2. q1,q2 are magnitudes of the pivots and e is the
// squared subdiagonal of the corresponding bidiagonal factor.
pub(super) fn dqds_pair(q1: f64, e: f64, q2: f64) -> (f64, f64) {
    let (mut hi, mut lo) = (q1.max(q2), q1.min(q2));
    if e > lo * TOL2 {
        let t = 0.5 * ((hi - lo) + e);
        let s = lo * (e / t);
        let divisor = if s <= t {
            t * (1. + (1. + s / t).sqrt())
        } else {
            blas_madd(t.sqrt(), (t + s).sqrt(), t)
        };
        let next = hi + blas_madd(lo, e / divisor, e);
        lo *= hi / next;
        hi = next;
    }
    (hi, lo)
}

// DLASQ4: the last three d values and their running minima determine
// which shift estimate is valid after zero, one, or two deflations.
#[derive(Default)]
struct Shift {
    tail: [f64; 3],
    min: [f64; 3],
    tau: f64,
    kind: i32,
    fraction: f64,
}

fn ratio(num: f64, den: f64) -> Option<f64> {
    (num <= den && den > 0.).then(|| num / den)
}

impl Shift {
    fn estimate(&mut self, rows: &[Row], p: usize, lost: usize) -> Option<f64> {
        let [d, d1, d2] = self.min;
        let [dn, dn1, dn2] = self.tail;
        if d <= 0. {
            self.kind = -1;
            return Some(-d);
        }
        // In the formulas below index 0 is the last active row.
        let end = rows.len() - 1;
        let q = |k: usize| rows[end - k][p];
        let e = |k: usize| rows[end - k][p + 2];
        let old_q = |k: usize| rows[end - k][1 - p];
        let old_e = |k: usize| rows[end - k][3 - p];
        if lost == 0 {
            if d == dn && d1 == dn1 {
                let b1 = q(0).sqrt() * e(1).sqrt();
                let b2 = q(1).sqrt() * e(2).sqrt();
                let a2 = q(1) + e(1);
                let gap2 = d2 - a2 - 0.25 * d2;
                let gap1 = if gap2 > b2 {
                    blas_madd(-b2 / gap2, b2, a2 - dn)
                } else {
                    a2 - dn - (b1 + b2)
                };
                if gap1 > b1 {
                    self.kind = -2;
                    return Some(blas_madd(-b1 / gap1, b1, dn).max(0.5 * d));
                }
                self.kind = -3;
                let mut s = (dn - b1).max(0.);
                if a2 > b1 + b2 {
                    s = s.min(a2 - (b1 + b2));
                }
                return Some(s.max(0.333 * d));
            }
            if d == dn || d == dn1 || d == dn2 {
                self.kind = -4;
                let (start, mut sum) = if d == dn {
                    (1, 0.)
                } else if d == dn1 {
                    (2, ratio(old_e(1), old_q(0))?)
                } else {
                    self.kind = -5;
                    (
                        3,
                        ratio(old_e(2), old_q(1))? * (1. + ratio(old_e(1), old_q(0))?),
                    )
                };
                if start <= end {
                    let mut term = e(start) / q(start);
                    if start < 3 && e(start) > q(start) {
                        return None;
                    }
                    sum += term;
                    for k in start + 1..=end {
                        if term == 0. {
                            break;
                        }
                        let old = term;
                        term *= ratio(e(k), q(k))?;
                        sum += term;
                        if 100. * old.max(term) < sum || sum > 0.563 {
                            break;
                        }
                    }
                    sum *= 1.05;
                }
                return Some(if sum < 0.563 {
                    d * (1. - sum.sqrt()) / (1. + sum)
                } else {
                    0.25 * d
                });
            }
            self.fraction = match self.kind {
                -6 => blas_madd(0.333, 1. - self.fraction, self.fraction),
                -18 => 0.25 * 0.333,
                _ => 0.25,
            };
            self.kind = -6;
            return Some(self.fraction * d);
        }
        if lost > 2 {
            self.kind = -12;
            return Some(0.);
        }
        if lost == 1 && (d1 != dn1 || d2 != dn2) {
            self.kind = -9;
            return Some(if d1 == dn1 { 0.5 * d1 } else { 0.25 * d1 });
        }
        if lost == 2 && (d2 != dn2 || 2. * e(1) >= q(1)) {
            self.kind = -11;
            return Some(0.25 * d2);
        }
        self.kind = if lost == 1 { -7 } else { -10 };
        let mut term = ratio(e(1), q(1))?;
        let mut sum = term;
        for k in 2..=end {
            if term == 0. {
                break;
            }
            let prev = term;
            term *= ratio(e(k), q(k))?;
            sum += term;
            if 100. * (if lost == 1 { term.max(prev) } else { term }) < sum {
                break;
            }
        }
        let b = (1.05 * sum).sqrt();
        let base = self.min[lost];
        let a = base / blas_madd(b, b, 1.);
        let gap = if lost == 1 {
            0.5 * d2 - a
        } else {
            blas_madd(-q(2).sqrt(), e(2).sqrt(), q(1) + e(2)) - a
        };
        let correction = if gap > b * a {
            blas_madd(-1.01 * a * (b / gap), b, 1.)
        } else {
            if lost == 1 {
                self.kind = -8;
            }
            blas_madd(-1.01, b, 1.)
        };
        Some((0.333 * base).max(a * correction))
    }

    // DLASQ5 and the unshifted, overflow-safe DLASQ6 retry. As in the
    // reference, the final two updates use the unrolled division order.
    fn transform(&mut self, rows: &mut [Row], p: usize, sigma: f64, safe: bool) {
        let end = rows.len() - 1;
        let threshold = EPS * (sigma + self.tau);
        if safe || self.tau < threshold * 0.5 {
            self.tau = 0.;
        }
        let mut d = rows[0][p] - self.tau;
        let mut min = d;
        let mut emin = rows[1][p];
        for i in 0..end {
            let edge = rows[i][p + 2];
            let sum = d + edge;
            let next = rows[i + 1][p];
            rows[i][1 - p] = sum;
            let tail = end - i <= 2;
            if tail {
                self.tail[end - i] = d;
                self.min[end - i] = min;
            }
            if safe && sum == 0. {
                rows[i][3 - p] = 0.;
                d = next;
                min = d;
                emin = 0.;
            } else if (safe && TINY * next < sum && TINY * sum < next) || (!safe && !tail) {
                let temp = next / sum;
                rows[i][3 - p] = edge * temp;
                d = blas_madd(d, temp, -self.tau);
                if !safe && self.tau == 0. && d < threshold {
                    d = 0.;
                }
            } else {
                rows[i][3 - p] = next * (edge / sum);
                d = blas_madd(next, d / sum, -self.tau);
            }
            if !tail {
                emin = emin.min(rows[i][3 - p]);
            }
            min = if d.is_nan() || min.is_nan() {
                f64::NAN
            } else {
                min.min(d)
            };
        }
        self.tail[0] = d;
        self.min[0] = min;
        rows[end][1 - p] = d;
        rows[end][3 - p] = emin;
    }
    fn step(&mut self, rows: &mut [Row], p: usize, sigma: f64, lost: usize) -> bool {
        if let Some(tau) = self.estimate(rows, p, lost) {
            self.tau = tau;
        }
        // DLASQ3: retry rejected shifts, then fall back to a zero shift.
        for _ in 0..5 {
            self.transform(rows, p, sigma, false);
            let [min, prev, _] = self.min;
            if min >= 0. && prev >= 0. {
                return true;
            }
            if min < 0. {
                if prev > 0.
                    && rows[rows.len() - 2][3 - p] < TOL * (sigma + self.tail[1])
                    && self.tail[0].abs() < TOL * sigma
                {
                    rows[rows.len() - 1][1 - p] = 0.;
                    self.min[0] = 0.;
                    return true;
                }
                if self.kind < -22 {
                    self.tau = 0.;
                } else if prev > 0. {
                    self.tau = (self.tau + min) * (1. - 2. * EPS);
                    self.kind -= 11;
                } else {
                    self.tau *= 0.25;
                    self.kind -= 12;
                }
            } else if min.is_nan() && self.tau != 0. {
                self.tau = 0.
            } else {
                break;
            }
        }
        self.transform(rows, p, sigma, true);
        self.min[0] >= 0. && self.min[0].is_finite()
    }
}

fn flip(rows: &mut [Row]) {
    let end = rows.len() - 1;
    for i in 0..rows.len() / 2 {
        let j = end - i;
        let (a, b) = rows.split_at_mut(j);
        a[i][..2].swap_with_slice(&mut b[0][..2]);
        if i + 1 < j {
            let (a, b) = rows.split_at_mut(j - 1);
            a[i][2..].swap_with_slice(&mut b[0][2..]);
        }
    }
}

fn initial(rows: &mut [Row], p: usize) {
    let end = rows.len() - 1;
    let mut d = rows[end][p];
    for row in rows[..end].iter_mut().rev() {
        if row[p + 2] <= TOL2 * d {
            row[p + 2] = -0.;
            d = row[p];
        } else {
            d = row[p] * (d / (d + row[p + 2]));
        }
    }
    d = rows[0][p];
    for i in 0..end {
        let next = rows[i + 1][p];
        let edge = rows[i][p + 2];
        let sum = d + edge;
        rows[i][1 - p] = sum;
        if edge <= TOL2 * d {
            rows[i][p + 2] = -0.;
            rows[i][1 - p] = d;
            rows[i][3 - p] = 0.;
            d = next;
        } else if TINY * next < sum && TINY * sum < next {
            let ratio = next / sum;
            rows[i][3 - p] = edge * ratio;
            d *= ratio;
        } else {
            rows[i][3 - p] = next * (edge / sum);
            d = next * (d / sum);
        }
    }
    rows[end][1 - p] = d;
}

// DLASQ2. Destructive work takes place in the caller's four linear
// buffers. A failed step leaves the original tridiagonal available.
pub(super) fn solve<E>(rows: &mut [Row], poll: &impl Fn() -> Result<(), E>) -> Result<bool, E> {
    let n = rows.len();
    if 1.5 * rows[0][0] < rows[n - 1][0] {
        flip(rows);
    }
    initial(rows, 0);
    initial(rows, 1);
    let mut shift = Shift::default();
    let mut stop = n;
    while stop > 0 {
        poll()?;
        let mut sigma = if stop == n { 0. } else { -rows[stop - 1][2] };
        if sigma < 0. {
            return Ok(false);
        }
        let mut error = 0.;
        let mut qmin = rows[stop - 1][0];
        let mut qmax = qmin;
        let mut emax = 0.;
        let mut first = stop - 1;
        while first > 0 {
            let e = rows[first - 1][2];
            if e <= 0. {
                break;
            }
            if qmin >= 4. * emax {
                qmin = qmin.min(rows[first][0]);
                emax = e.max(emax);
            }
            qmax = qmax.max(rows[first - 1][0] + e);
            first -= 1;
        }
        let mut flipped = false;
        if stop - first > 2 {
            let mut d = rows[first][0];
            let mut min = d;
            let mut k = first;
            for i in first + 1..stop {
                d = rows[i][0] * (d / (d + rows[i - 1][2]));
                if d <= min {
                    min = d;
                    k = i;
                }
            }
            if (k - first) * 2 < stop - k - 1 && min <= 0.5 * rows[stop - 1][0] {
                flip(&mut rows[first..stop]);
                flipped = true;
            }
        }
        shift.min[0] = -blas_madd(-2. * qmin.sqrt(), emax.sqrt(), qmin).max(0.);
        let mut p = 0;
        let mut budget = 100 * (stop - first);
        while first < stop {
            poll()?;
            if budget == 0 {
                return Ok(false);
            }
            budget -= 1;
            let before = stop;
            // DLASQ3. Deflate trailing singleton and two-row blocks first.
            while !flipped && first < stop {
                let i = stop - 1;
                if i == first
                    || (i > first + 1
                        && (rows[i - 1][2 + p] <= TOL2 * (sigma + rows[i][p])
                            || rows[i - 1][3 - p] <= TOL2 * rows[i - 1][p]))
                {
                    rows[i][0] = rows[i][p] + sigma;
                    stop -= 1;
                } else if i == first + 1
                    || rows[i - 2][2 + p] <= TOL2 * sigma
                    || rows[i - 2][3 - p] <= TOL2 * rows[i - 2][p]
                {
                    let (hi, lo) = dqds_pair(rows[i - 1][p], rows[i - 1][2 + p], rows[i][p]);
                    rows[i - 1][0] = hi + sigma;
                    rows[i][0] = lo + sigma;
                    stop -= 2;
                } else {
                    break;
                }
            }
            flipped = false;
            if first == stop {
                break;
            }
            let block = &mut rows[first..stop];
            let last = block.len() - 1;
            if (shift.min[0] <= 0. || stop < before) && 1.5 * block[0][p] < block[last][p] {
                flip(block);
                if last <= 4 {
                    block[last][2] = block[0][2];
                    block[last][3] = block[0][3];
                }
                shift.min[2] = shift.min[2].min(block[last][2 + p]);
                for j in [2, 3] {
                    block[last][j] = block[last][j].min(block[0][j]).min(block[1][j]);
                }
                qmax = qmax.max(block[0][p]).max(block[1][p]);
                shift.min[0] = -0.;
            }
            if !shift.step(block, p, sigma, before - stop) {
                return Ok(false);
            }
            let tau = shift.tau;
            if tau < sigma {
                error += tau;
                let t = sigma + error;
                error -= t - sigma;
                sigma = t;
            } else {
                let t = sigma + tau;
                error += sigma - (t - tau);
                sigma = t;
            }
            p = 1 - p;
            if p == 0
                && last >= 3
                && (block[last][3] <= TOL2 * qmax || block[last][2] <= TOL2 * sigma)
            {
                qmax = block[0][0];
                let mut emin = block[0][2];
                let mut old = block[0][3];
                let mut split = 0;
                for i in 0..=last - 3 {
                    if block[i][3] <= TOL2 * block[i][0] || block[i][2] <= TOL2 * sigma {
                        block[i][2] = -sigma;
                        split = i + 1;
                        qmax = 0.;
                        emin = block[i + 1][2];
                        old = block[i + 1][3];
                    } else {
                        qmax = qmax.max(block[i + 1][0]);
                        emin = emin.min(block[i][2]);
                        old = old.min(block[i][3]);
                    }
                }
                block[last][2] = emin;
                block[last][3] = old;
                first += split;
            }
        }
    }
    Ok(rows.iter().all(|x| x[0].is_finite() && x[0] >= 0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_singular_value_retains_relative_precision() {
        // Squared bidiagonal entries of [ 1 1 0 ; 0 1 1 ; 0 0 1e-100 ].
        // The two limiting nonzero eigenvalues are 3 and 1. The determinant
        // of B'B is 1e-200, which fixes the small eigenvalue to first order.
        let mut rows = [[1., 0., 1., 0.], [1., 0., 1., 0.], [1e-200, 0., 0., 0.]];
        assert!(solve(&mut rows, &|| Ok::<_, ()>(())).unwrap());
        let mut values = rows.map(|row| row[0]);
        values.sort_unstable_by(f64::total_cmp);
        for (v, target) in values.into_iter().zip([1e-200 / 3., 1., 3.]) {
            assert!((v / target - 1.).abs() < 16. * EPS);
        }
    }

    #[test]
    fn deflation_polls_in_the_inner_loop() {
        let mut rows = [[1., 0., 1., 0.], [2., 0., 1., 0.], [3., 0., 0., 0.]];
        let calls = std::cell::Cell::new(0);
        let poll = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                Err("interrupted")
            } else {
                Ok(())
            }
        };
        assert_eq!(solve(&mut rows, &poll), Err("interrupted"));
    }
}
