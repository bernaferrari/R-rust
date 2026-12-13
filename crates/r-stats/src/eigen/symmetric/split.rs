//! Split the symmetric tridiagonal at negligible couplings before QL/QR.
//! Work in the original scale of the reduced matrix. Solve separated
//! blocks before QL/QR, preserving the original matrix on fallback.

use super::{TINY, hypot, pair};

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
    let mut work = Vec::new();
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
        if !relative && j > start {
            poll()?;
            if work.is_empty() {
                // One allocation for the largest possible block. Avoid
                // geometric growth beyond the caller's workspace charge.
                work = vec![0.; 7 * n];
            }
            let size = j + 1 - start;
            let mut block = super::rrr::Block {
                d: &mut d[start..=j],
                e: &mut e[start..j],
                start,
                order: n,
                pivmin: piv,
                first_edge: prev,
                last_edge: next,
            };
            block.solve(z, &mut work[..7 * size], poll)?;
        }
        prev = next;
        start = j + 1;
    }
    Ok(())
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

pub(super) fn pair_rotation(a: f64, b: f64, c: f64) -> (f64, f64) {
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
        // Stop at the first block boundary to inspect the split,
        // before the separated block is consumed by DLARRE.
        assert_eq!(
            split_tridiagonal(&mut [1., 1., 1., 0.], &mut e, &mut [0.; 16], &|| Err(
                "block"
            )),
            Err("block")
        );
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
