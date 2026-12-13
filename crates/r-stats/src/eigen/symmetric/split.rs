//! Split the symmetric tridiagonal at negligible couplings before QL/QR.
//! Work in the original scale of the reduced matrix. An isolated pair
//! can be solved here without a recursive eigenvector representation.

use super::{TINY, blas_madd, hypot, pair, rotate};

// DSTEMR uses DLARRR's diagonal-dominance test before splitting a
// tridiagonal matrix. If relative accuracy isn't feasible, DLARRA
// measures a coupling against the global Gershgorin diameter instead.
// This test deals only with the off-diagonal, never with the signs
// or magnitudes of computed eigenvalues.
pub(super) fn split_tridiagonal<E>(
    d: &mut [f64],
    e: &mut [f64],
    z: &mut [f64],
    poll: &impl Fn() -> Result<(), E>,
) -> Result<(), E> {
    let minimum = (TINY / f64::EPSILON).sqrt();
    let mut relative = true;
    let mut previous = 0.;
    let mut previous_ratio = 0.;
    let (mut low, mut high) = (d[0], d[0]);
    for (i, &diag) in d.iter().enumerate() {
        let next = e.get(i).copied().unwrap_or(0.).abs();
        let radius = previous + next;
        low = low.min(diag - radius);
        high = high.max(diag + radius);
        let scale = diag.abs().sqrt();
        if scale < minimum {
            relative = false;
        } else if relative && i > 0 {
            let ratio = previous / (d[i - 1].abs().sqrt() * scale);
            // DLARRR's RELCOND limits the scaled off-diagonal row sum.
            relative = previous_ratio + ratio < 0.999;
            previous_ratio = ratio;
        }
        previous = next;
    }
    let diameter = high - low;
    let n = d.len();
    let emax = e.iter().fold(1.0f64, |m, x| m.max(x.abs()));
    let piv = TINY * (emax * emax);
    let mut start = 0;
    let mut prev = 0.;
    for j in 0..n {
        let next = e.get(j).copied().unwrap_or(0.).abs();
        if j + 1 < n {
            let bound = if relative {
                f64::EPSILON * d[j].abs().sqrt() * d[j + 1].abs().sqrt()
            } else {
                f64::EPSILON * diameter
            };
            if next > bound {
                continue;
            }
            e[j] = 0.;
        }
        if !relative && start + 1 == j {
            poll()?;
            let (a, b, c) = (d[start], e[start], d[j]);
            let gl = (a - (prev + b.abs())).min(c - (b.abs() + next));
            let gu = (a + (prev + b.abs())).max(c + (b.abs() + next));
            if let Some((hi, lo, x, y)) = shifted_pair(a, b, c, gl, gu, piv, n) {
                rotate(z, n, start, x, y);
                d[start] = hi;
                d[j] = lo;
                e[start] = 0.;
            }
        }
        prev = next;
        start = j + 1;
    }
    Ok(())
}

// DLARRK. Bracket an extremal root of an isolated two-row block by
// Sturm bisection. The original Gershgorin bounds include both edges
// discarded by DLARRA. Return None if bisection makes no progress.
fn bracket(a: f64, b: f64, c: f64, gl: f64, gu: f64, piv: f64, index: usize) -> Option<f64> {
    let eps = f64::EPSILON;
    let pad = 4. * gl.abs().max(gu.abs()) * eps;
    let mut left = gl - pad - 4. * piv;
    let mut right = gu + pad + 4. * piv;
    let safe = |x: f64| if x.abs() < piv { -piv } else { x };
    // Twice the binary64 exponent range bounds bisection, including subnormals.
    for _ in 0..=2048 {
        let mid = (left + right) * 0.5;
        if right - left < (4. * piv).max(eps.sqrt() * left.abs().max(right.abs())) {
            let error = (right - left) * 0.5;
            let sign = if index == 1 { -1. } else { 1. };
            let edge = mid + sign * error;
            return Some(blas_madd(sign * 100. * eps, edge.abs(), edge).clamp(gl, gu));
        }
        if mid == left || mid == right {
            return None;
        }
        let first = safe(a - mid);
        let second = safe(c - b * b / first - mid);
        if usize::from(first <= 0.) + usize::from(second <= 0.) >= index {
            right = mid;
        } else {
            left = mid;
        }
    }
    None
}

// DLARNV with IDIST=2 and ISEED=(1,1,1,1), restarted per block.
// The representation perturbation must not consume R's RNG stream.
fn perturbations() -> [f64; 3] {
    let mut seed = (1_u64 << 36) | (1 << 24) | (1 << 12) | 1;
    std::array::from_fn(|_| {
        seed = seed.wrapping_mul(33952834046453) & ((1 << 48) - 1);
        seed as f64 / (1u64 << 47) as f64 - 1.
    })
}

// DLASQ2, N=2. q1,q2 are magnitudes of the pivots and e is the
// squared subdiagonal of the corresponding bidiagonal factor.
fn dqds_pair(q1: f64, e: f64, q2: f64) -> (f64, f64) {
    let (mut hi, mut lo) = (q1.max(q2), q1.min(q2));
    if e > lo * (100. * f64::EPSILON).powi(2) {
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

// DLARRE for a separated two-row subproblem of a larger tridiagonal.
// Factor against the upper end of the spectrum. If a stable negative
// definite representation isn't available, use the ordinary QL path.
fn shifted_pair(
    a: f64,
    b: f64,
    c: f64,
    gl: f64,
    gu: f64,
    piv: f64,
    n: usize,
) -> Option<(f64, f64, f64, f64)> {
    let eps = f64::EPSILON;
    if !gl.is_finite() || !gu.is_finite() || gl >= gu {
        return None;
    }
    let left = bracket(a, b, c, gl, gu, piv, 1)?;
    let right = bracket(a, b, c, gl, gu, piv, 2)?;
    let span = right - left;
    // DLARRC counts roots below the two quarter points. For a
    // separated two-row problem both counts are one and DLARRE
    // chooses the right shift. Use QL if the estimates overlap.
    let separates = |point: f64| {
        let first = a - point;
        let last = c - point - b * b / first;
        (first <= 0.) != (last <= 0.) && !last.is_nan()
    };
    if span <= 0. || !separates(left + 0.25 * span) || !separates(right - 0.25 * span) {
        return None;
    }
    let mut sigma = right;
    let mut tau = blas_madd(span * eps, n as f64, 2. * piv).max(2. * eps * sigma.abs());
    // Use the first five negative-definite attempts from DLARRE.
    // The sixth (Gershgorin) fallback is unnecessary with QL available.
    for _ in 0..5 {
        let first = a - sigma;
        let l = b * (1. / first);
        let last = blas_madd(-l, b, c - sigma);
        if first < 0. && last <= 0. && first.abs().max(last.abs()) <= 64. * span {
            let [r, s, t] = perturbations();
            let first = first * blas_madd(8. * eps, r, 1.);
            let last = last * blas_madd(4. * eps, s, 1.);
            let l = l * blas_madd(8. * eps, t, 1.);
            let e = l * l * first.abs();
            // DLARRV would need a new representation for a cluster. Avoid
            // that recursion and use the QL fallback in this case.
            let (hi, lo) = dqds_pair(first.abs(), e, last.abs());
            if !(hi.is_finite() && lo.is_finite()) || hi - lo < 0.001 * hi {
                return None;
            }
            let (x, y) = pair_rotation(first, first * l, last - e);
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            return Some((sigma - lo, sigma - hi, x, y));
        }
        sigma += tau;
        tau *= 2.;
    }
    None
}

// Isolated two-row subproblem. Build its larger algebraic root's
// eigenvector from the longer column of A - lambda_min I. The other
// eigenvector is the orthogonal complement. Using the longer column
// avoids cancellation when the diagonal entries differ widely.
pub(super) fn isolated_pair(a: f64, b: f64, c: f64) -> (f64, f64, f64, f64) {
    let (r1, r2, _, _) = pair(a, b, c);
    let (x, y) = pair_rotation(a, b, c);
    (r1.max(r2), r1.min(r2), x, y)
}

fn pair_rotation(a: f64, b: f64, c: f64) -> (f64, f64) {
    let delta = (a - c) * 0.5;
    let radius = hypot(delta, b);
    let (x, y) = if delta >= 0. {
        (radius + delta, b)
    } else {
        (b.abs(), (radius - delta).copysign(b))
    };
    let norm = hypot(x, y);
    (x / norm, y / norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_precedes_isolated_pair_rotation() {
        let mut d = [1., 1., 0.];
        let mut e = [1., 0.];
        let mut z = [0.; 9];
        assert_eq!(
            split_tridiagonal(&mut d, &mut e, &mut z, &|| Err("cancelled")),
            Err("cancelled")
        );
        assert_eq!(d, [1., 1., 0.]);
        assert_eq!(z, [0.; 9]);
    }

    fn ok() -> Result<(), ()> {
        Ok(())
    }

    #[test]
    fn splitting_distinguishes_well_scaled_blocks_from_singular_ones() {
        // With strong diagonal dominance the tiny pair must stay
        // coupled even though another block sets a much larger scale.
        let mut e = [1e-100, 0.];
        split_tridiagonal(&mut [2e-100, 2e-100, 1.], &mut e, &mut [0.; 9], &ok).unwrap();
        assert_eq!(e, [1e-100, 0.]);
        let mut e = [1., 1., f64::EPSILON];
        split_tridiagonal(&mut [1., 1., 1., 0.], &mut e, &mut [0.; 16], &ok).unwrap();
        assert_eq!(e, [1., 1., 0.]);
    }

    #[test]
    fn separated_two_row_blocks_reconstruct_for_either_rotation() {
        for (a, b, c) in [
            (2., -1., 4.),
            (-1., 3., -4.),
            (3., 2., 3.),
            (1e-110, 1e-110, -2e-110),
        ] {
            let (hi, lo, x, y) = isolated_pair(a, b, c);
            let bound = 16. * f64::EPSILON * hi.abs().max(lo.abs());
            assert!(hi >= lo);
            assert!((x * x + y * y - 1.).abs() < 8. * f64::EPSILON);
            assert!((hi * x * x + lo * y * y - a).abs() <= bound);
            assert!(((hi - lo) * x * y - b).abs() <= bound);
            assert!((hi * y * y + lo * x * x - c).abs() <= bound);
        }
    }
}
