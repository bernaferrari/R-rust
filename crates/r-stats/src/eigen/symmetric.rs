//! Real symmetric eigenproblems. Householder tridiagonalization and
//! implicit shifts follow DSYTD2, DSTERF and DSTEQR from the LAPACK
//! shipped in R's src/modules/lapack (bac583951b728e97b9786804d3b4081f0fe18df5).
//! Vector jobs split the tridiagonal as in DSTEMR. Separated eigenvalues
//! use a shifted LDLᵀ representation, with one additional shift for
//! clusters. Unresolved blocks fall back to implicit QL/QR.
//! See docs/license-provenance.md for the netlib LAPACK license.
//! Eigenvectors in a multiple eigenspace can differ by an orthogonal basis.
mod dqds;
mod rrr;
mod split;
use crate::{
    blas_madd,
    qr::{ddot, dnrm2},
};
use split::{isolated_pair, split_tridiagonal};
const EPS: f64 = f64::EPSILON * 0.5;
const TINY: f64 = f64::MIN_POSITIVE;

pub(super) fn hypot(x: f64, y: f64) -> f64 {
    let w = x.abs().max(y.abs());
    let z = x.abs().min(y.abs());
    if z == 0.0 || w.is_infinite() {
        w
    } else {
        let r = z / w;
        w * blas_madd(r, r, 1.0).sqrt()
    }
}

// DLARFG. Store the implicit leading 1 in the column; the displaced
// first entry becomes the tridiagonal's subdiagonal.
pub(crate) fn reflector(v: &mut [f64]) -> (f64, f64) {
    let Some((head, tail)) = v.split_first_mut() else {
        return (0.0, 0.0);
    };
    let mut alpha = *head;
    let norm = dnrm2(tail);
    if norm == 0.0 {
        return (alpha, 0.0);
    }
    let mut beta = -hypot(alpha, norm).copysign(alpha);
    let safe = TINY / EPS;
    let mut count = 0;
    while beta.abs() < safe && count < 20 {
        count += 1;
        for t in &mut *tail {
            *t *= 1.0 / safe;
        }
        beta *= 1.0 / safe;
        alpha *= 1.0 / safe;
    }
    if count != 0 {
        beta = -hypot(alpha, dnrm2(tail)).copysign(alpha);
    }
    let tau = (beta - alpha) / beta;
    let scale = 1.0 / (alpha - beta);
    for t in tail {
        *t *= scale;
    }
    for _ in 0..count {
        beta *= safe;
    }
    *head = 1.0;
    (beta, tau)
}

// DSYTD2, UPLO='L'. The trailing part of tau doubles as work.
fn reduce<E>(
    a: &mut [f64],
    d: &mut [f64],
    e: &mut [f64],
    tau: &mut [f64],
    poll: &impl Fn() -> Result<(), E>,
) -> Result<(), E> {
    use crate::matrix_madd;
    let n = d.len();
    for k in 0..n - 1 {
        poll()?;
        let first = k + 1;
        let (leading, rest) = a.split_at_mut(first * n);
        let x = &mut leading[k * n + first..];
        let (beta, t) = reflector(x);
        e[k] = beta;
        if t != 0.0 {
            let y = &mut tau[k..];
            y.fill(0.0);
            // DSYMV in adjacent column pairs. The shared tail reads x and
            // updates y once, with each dot still summed in ascending order.
            for j in (0..x.len()).step_by(2) {
                let left = &rest[j * n + first + j..(j + 1) * n];
                let a = t * x[j];
                y[j] = matrix_madd(a, left[0], y[j]);
                if left.len() == 1 {
                    y[j] = matrix_madd(t, 0.0, y[j]);
                    break;
                }
                let right = &rest[(j + 1) * n + first + j + 1..(j + 2) * n];
                let b = t * x[j + 1];
                y[j + 1] = matrix_madd(b, right[0], matrix_madd(a, left[1], y[j + 1]));
                let mut dot_a = matrix_madd(left[1], x[j + 1], 0.0);
                let mut dot_b = 0.0;
                for (((&l, &r), &xi), yi) in left[2..]
                    .iter()
                    .zip(&right[1..])
                    .zip(&x[j + 2..])
                    .zip(&mut y[j + 2..])
                {
                    *yi = matrix_madd(b, r, matrix_madd(a, l, *yi));
                    dot_a = matrix_madd(l, xi, dot_a);
                    dot_b = matrix_madd(r, xi, dot_b);
                }
                y[j] = matrix_madd(t, dot_a, y[j]);
                y[j + 1] = matrix_madd(t, dot_b, y[j + 1]);
            }
            let c = -0.5 * t * ddot(x, y);
            for (yi, &xi) in y.iter_mut().zip(x.iter()) {
                *yi = matrix_madd(c, xi, *yi);
            }
            for j in 0..x.len() {
                let col = &mut rest[j * n + first..(j + 1) * n];
                for ((a, &xi), &yi) in col[j..].iter_mut().zip(&x[j..]).zip(&y[j..]) {
                    *a = matrix_madd(-yi, x[j], matrix_madd(-xi, y[j], *a));
                }
            }
        }
        d[k] = leading[k * n + k];
        tau[k] = t;
    }
    d[n - 1] = a[n * n - 1];
    Ok(())
}

// DLAE2/DLAEV2. The eigenvalue of larger magnitude is computed first.
fn pair(a: f64, b: f64, c: f64) -> (f64, f64, f64, f64) {
    let sum = a + c;
    let diff = a - c;
    let twice = b + b;
    let rt = hypot(diff, twice);
    let (large, small) = if a.abs() > c.abs() { (a, c) } else { (c, a) };
    let r1 = 0.5 * if sum < 0.0 { sum - rt } else { sum + rt };
    let r2 = if sum == 0.0 {
        -r1
    } else {
        blas_madd(large / r1, small, -(b / r1) * b)
    };
    let cs = if diff >= 0.0 { diff + rt } else { diff - rt };
    let (cos, sin) = if cs.abs() > twice.abs() {
        let ct = -twice / cs;
        let s = 1.0 / blas_madd(ct, ct, 1.0).sqrt();
        (ct * s, s)
    } else if twice == 0.0 {
        (1.0, 0.0)
    } else {
        let tn = -cs / twice;
        let u = 1.0 / blas_madd(tn, tn, 1.0).sqrt();
        (u, tn * u)
    };
    if (sum < 0.0) == (diff < 0.0) {
        (r1, r2, -sin, cos)
    } else {
        (r1, r2, cos, sin)
    }
}

fn givens(f: f64, g: f64) -> (f64, f64, f64) {
    if g == 0.0 {
        return (1.0, 0.0, f);
    }
    if f == 0.0 {
        return (0.0, g.signum(), g.abs());
    }
    let min = TINY.sqrt();
    let max = (0.5 / TINY).sqrt();
    let scale = if f.abs() > min && f.abs() < max && g.abs() > min && g.abs() < max {
        1.0
    } else {
        f.abs().max(g.abs()).clamp(TINY, 1.0 / TINY)
    };
    let a = f / scale;
    let b = g / scale;
    let r = blas_madd(a, a, b * b).sqrt().copysign(a);
    (a / r, b / r, r * scale)
}
fn rotate(z: &mut [f64], n: usize, col: usize, c: f64, s: f64) {
    let (left, right) = z.split_at_mut((col + 1) * n);
    for (x, y) in left[col * n..].iter_mut().zip(right.iter_mut()) {
        let old = *x;
        *x = blas_madd(s, *y, c * old);
        *y = blas_madd(c, *y, -s * old);
    }
}

// For a block with smaller final diagonal magnitude, reverse the
// indexing to chase the bulge from the opposite end (QR rather than QL).
fn block<E>(
    d: &mut [f64],
    e: &mut [f64],
    mut z: Option<&mut [f64]>,
    range: std::ops::RangeInclusive<usize>,
    remaining: &mut usize,
    poll: &impl Fn() -> Result<(), E>,
) -> Result<bool, E> {
    let n = d.len();
    let first = *range.start();
    let last = *range.end();
    let top = last - first;
    let reverse = d[last].abs() < d[first].abs();
    let at = |i: usize| if reverse { last - i } else { first + i };
    let edge = |i: usize| if reverse { last - i - 1 } else { first + i };
    let mut l = 0;
    while l < top {
        poll()?;
        let m = (l..top)
            .find(|&i| {
                let a = d[at(i)];
                let b = d[at(i + 1)];
                let t = e[edge(i)];
                if z.is_none() {
                    t.abs() <= EPS * EPS * (a * b).abs()
                } else {
                    t * t <= blas_madd(EPS * EPS * a.abs(), b.abs(), TINY)
                }
            })
            .unwrap_or(top);
        if m < top {
            e[edge(m)] = 0.0;
        }
        if l == m {
            l += 1;
            continue;
        }
        let b = if z.is_none() {
            e[edge(l)].sqrt()
        } else {
            e[edge(l)]
        };
        if m == l + 1 {
            let i = if z.is_none() { at(l) } else { edge(l) };
            let j = if z.is_none() { at(m) } else { i + 1 };
            let (r1, r2, c, s) = if z.is_some() && top == 1 {
                isolated_pair(d[i], b, d[j])
            } else {
                pair(d[i], b, d[j])
            };
            if let Some(z) = z.as_deref_mut() {
                rotate(z, n, i, c, s);
            }
            d[i] = r1;
            d[j] = r2;
            e[edge(l)] = 0.0;
            l += 2;
            continue;
        }
        if *remaining == 0 {
            return Ok(false);
        }
        *remaining -= 1;
        let p = d[at(l)];
        let delta = (d[at(l + 1)] - p) / (2.0 * b);
        let correction = b / (delta + hypot(delta, 1.0).copysign(delta));
        if let Some(z) = z.as_deref_mut() {
            let mut g = d[at(m)] - p + correction;
            let mut s = 1.0;
            let mut c = 1.0;
            let mut shift = 0.0;
            for i in (l..m).rev() {
                let f = s * e[edge(i)];
                let t = c * e[edge(i)];
                let r;
                (c, s, r) = givens(g, f);
                if i + 1 < m {
                    e[edge(i + 1)] = r;
                }
                g = d[at(i + 1)] - shift;
                let r = blas_madd(d[at(i)] - g, s, 2.0 * c * t);
                shift = s * r;
                d[at(i + 1)] = g + shift;
                g = blas_madd(c, r, -t);
                rotate(z, n, edge(i), c, if reverse { s } else { -s });
            }
            d[at(l)] -= shift;
            e[edge(l)] = g;
        } else {
            let sigma = p - correction;
            let mut gamma = d[at(m)] - sigma;
            let mut t = gamma * gamma;
            let mut c = 1.0;
            let mut s = 0.0;
            for i in (l..m).rev() {
                let bb = e[edge(i)];
                let r = t + bb;
                if i + 1 < m {
                    e[edge(i + 1)] = s * r;
                }
                let oldc = c;
                c = t / r;
                s = bb / r;
                let old = gamma;
                let alpha = d[at(i)];
                gamma = blas_madd(c, alpha - sigma, -s * old);
                d[at(i + 1)] = old + (alpha - gamma);
                t = if c != 0.0 {
                    gamma * gamma / c
                } else {
                    oldc * bb
                };
            }
            e[edge(l)] = s * t;
            d[at(l)] = sigma + gamma;
        }
    }
    Ok(true)
}

/// Solve the lower triangle of a column-major real matrix in place.
/// Values are ascending. When supplied, the output matrix receives a
/// matching orthonormal basis, one vector per column. Return None for
/// invalid dimensions or a failed iteration, and propagate cancellation.
pub fn solve<E>(
    a: &mut [f64],
    n: usize,
    mut vectors: Option<&mut [f64]>,
    poll: impl Fn() -> Result<(), E>,
) -> Result<Option<Vec<f64>>, E> {
    if n == 0
        || n.checked_mul(n) != Some(a.len())
        || vectors.as_ref().is_some_and(|z| z.len() != a.len())
    {
        return Ok(None);
    }
    poll()?;
    let mut d = vec![0.0; n];
    let mut e = vec![0.0; n - 1];
    let mut tau = vec![0.0; n - 1];
    let mut max = 0.0f64;
    for col in 0..n {
        poll()?;
        for t in &a[col * n + col..(col + 1) * n] {
            if !t.is_finite() {
                return Ok(None);
            }
            max = max.max(t.abs());
        }
    }
    let small = TINY / f64::EPSILON;
    let low = small.sqrt();
    let high = (1.0 / small).sqrt().min(1.0 / TINY.sqrt().sqrt());
    let scale = if max == 0.0 {
        1.0
    } else {
        max.clamp(low, high) / max
    };
    if scale != 1.0 {
        for t in a.iter_mut() {
            *t *= scale;
        }
    }
    // DSYTD2 uses the same BLAS rounding policy for either job.
    reduce(a, &mut d, &mut e, &mut tau, &poll)?;
    if let Some(z) = vectors.as_deref_mut() {
        // DSTEMR treats a 2-by-2 block directly, even when its
        // off-diagonal is zero. This fixes the repeated-root basis.
        if n == 2 {
            let (r1, r2, c, s) = pair(d[0], e[0], d[1]);
            if r1 < r2 {
                d.copy_from_slice(&[r1, r2]);
                z.copy_from_slice(&[c, s, -s, c]);
            } else {
                d.copy_from_slice(&[r2, r1]);
                z.copy_from_slice(&[-s, c, c, s]);
            }
            if scale != 1.0 {
                for x in &mut d {
                    *x *= 1.0 / scale;
                }
            }
            return Ok(Some(d));
        }
        z.fill(0.0);
        for i in 0..n {
            z[i + i * n] = 1.0;
        }
        split_tridiagonal(&mut d, &mut e, z, &poll)?;
    }
    let mut remaining = 30 * n;
    let mut first = 0;
    while first + 1 < n {
        let last = (first..n - 1)
            .find(|&i| e[i].abs() <= d[i].abs().sqrt() * d[i + 1].abs().sqrt() * EPS)
            .unwrap_or(n - 1);
        if first < last {
            let norm = d[first..=last]
                .iter()
                .chain(&e[first..last])
                .fold(0.0f64, |m, x| m.max(x.abs()));
            let min = TINY.sqrt() / (EPS * EPS);
            let max = (1.0 / TINY).sqrt() / 3.0;
            let adjust = norm.clamp(min, max) / norm;
            if adjust != 1.0 {
                for x in d[first..=last].iter_mut().chain(&mut e[first..last]) {
                    *x *= adjust;
                }
            }
            if vectors.is_none() {
                for x in &mut e[first..last] {
                    *x *= *x;
                }
            }
            if !block(
                &mut d,
                &mut e,
                vectors.as_deref_mut(),
                first..=last,
                &mut remaining,
                &poll,
            )? {
                return Ok(None);
            }
            if adjust != 1.0 {
                for x in &mut d[first..=last] {
                    *x /= adjust;
                }
            }
        }
        first = last + 1;
    }
    if let Some(z) = vectors {
        // DORMTR, lower triangle, left side. Apply the reflectors in reverse.
        for k in (0..n - 1).rev() {
            poll()?;
            if tau[k] == 0.0 {
                continue;
            }
            let x = &a[k * n + k + 1..(k + 1) * n];
            for col in z.chunks_exact_mut(n) {
                let y = &mut col[k + 1..];
                // DLARF1F forms the tail dot product with DGEMV before
                // adding the implicit leading 1. DAXPY updates the first
                // component in one rounding and DGER uses a scaled work
                // vector for the remaining rows.
                let dot = ddot(&x[1..], &y[1..]) + y[0];
                y[0] = blas_madd(-tau[k], dot, y[0]);
                let t = -tau[k] * dot;
                for (value, &factor) in y[1..].iter_mut().zip(&x[1..]) {
                    *value = blas_madd(t, factor, *value);
                }
            }
        }
        for i in 0..n {
            poll()?;
            let mut k = i;
            for j in i + 1..n {
                if d[j] < d[k] {
                    k = j;
                }
            }
            if i != k {
                d.swap(i, k);
                for r in 0..n {
                    z.swap(i * n + r, k * n + r);
                }
            }
        }
    } else {
        d.sort_unstable_by(f64::total_cmp);
    }
    if scale != 1.0 {
        for t in &mut d {
            *t *= 1.0 / scale;
        }
    }
    Ok(Some(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_two_row_subproblems_remain_orthogonal_and_reconstruct() {
        // The third, disconnected row forces the absolute-accuracy path.
        for (a, b, c) in [
            (1., -1., 1.),
            (2., 3., -7.),
            (-1., -2., -4.),
            (8., -1., -2.),
        ] {
            let data = [a, b, 0., b, c, 0., 0., 0., 0.];
            let mut z = [0.; 9];
            let roots = solve(&mut { data }, 3, Some(&mut z), ok).unwrap().unwrap();
            for row in 0..3 {
                for col in 0..3 {
                    let v = (0..3)
                        .map(|i| z[row + 3 * i] * roots[i] * z[col + 3 * i])
                        .sum::<f64>();
                    let dot = (0..3).map(|i| z[row + 3 * i] * z[col + 3 * i]).sum::<f64>();
                    let expected = if row == col { 1. } else { 0. };
                    assert!((dot - expected).abs() < 8. * f64::EPSILON);
                    assert!(
                        (v - data[row + 3 * col]).abs()
                            < 64. * f64::EPSILON * a.abs().max(b.abs()).max(c.abs())
                    );
                }
            }
        }
    }

    fn ok() -> Result<(), ()> {
        Ok(())
    }

    #[test]
    fn isolated_block_matches_reference_line_spectrum() {
        // cmdscale(dist(1:4), eig=TRUE) on pinned GNU R (Darwin arm64).
        let x = [-1.5, -0.5, 0.5, 1.5];
        let mut a: [f64; 16] = std::array::from_fn(|i| x[i % 4] * x[i / 4]);
        let mut z = [0.; 16];
        let d = solve(&mut a, 4, Some(&mut z), ok).unwrap().unwrap();
        if crate::FUSED_BLAS {
            assert_eq!(
                d,
                [
                    6.514542574286673e-17,
                    6.570575831096709e-17,
                    1.7763568394002505e-15,
                    5.
                ]
            );
        }
        assert!(z[12] > 0.);
    }

    #[test]
    fn lower_triangle_and_paired_order_match_la_rs() {
        let mut z = [0.; 4];
        // GNU R .Internal(La_rs(matrix(c(2,1,1000,2),2), FALSE)).
        let d = solve(&mut [2., 1., 1000., 2.], 2, Some(&mut z), ok)
            .unwrap()
            .unwrap();
        let u = 1. / 2f64.sqrt();
        assert_eq!(d, [1., 3.]);
        assert_eq!(z, [-u, u, u, u]);
        let d = solve(&mut [1., 0., 0., 1.], 2, Some(&mut z), ok)
            .unwrap()
            .unwrap();
        assert_eq!(d, [1., 1.]);
        assert_eq!(z, [-1., 0., 0., 1.]);
        assert_eq!(solve(&mut [-7.], 1, None, ok).unwrap().unwrap(), [-7.]);
    }

    #[test]
    fn scaled_rank_one_matrices_reconstruct_with_orthogonal_columns() {
        let x = [-1.5, -0.5, 0.5, 1.5];
        for scale in [1e-290, 1., 1e290] {
            let a: [f64; 16] = std::array::from_fn(|i| scale * x[i % 4] * x[i / 4]);
            let mut z = [0.; 16];
            let d = solve(&mut { a }, 4, Some(&mut z), ok).unwrap().unwrap();
            let values = solve(&mut { a }, 4, None, ok).unwrap().unwrap();
            let bound = 256. * f64::EPSILON;
            // cmdscale(dist(1:4), k = 1) uses this principal direction.
            if scale == 1. {
                assert!(z[12] > 0.);
            }
            for roots in [&d, &values] {
                assert!(roots.windows(2).all(|pair| pair[0] <= pair[1]));
                assert!(roots[..3].iter().all(|v| (v / scale).abs() < bound));
                assert!((roots[3] / scale - 5.).abs() < bound);
            }
            for i in 0..4 {
                for j in 0..4 {
                    let dot = (0..4).map(|k| z[4 * i + k] * z[4 * j + k]).sum::<f64>();
                    assert!((dot - f64::from(i == j)).abs() < bound);
                    let v = (0..4)
                        .map(|k| z[4 * k + i] * (d[k] / scale) * z[4 * k + j])
                        .sum::<f64>();
                    assert!((v - x[i] * x[j]).abs() < bound);
                }
            }
        }
    }

    #[test]
    fn invalid_inputs_interruption_and_iteration_exhaustion_do_not_publish_roots() {
        for n in [0, 1, usize::MAX] {
            assert!(solve(&mut [], n, None, ok).unwrap().is_none());
        }
        assert!(solve(&mut [0.], 1, Some(&mut []), ok).unwrap().is_none());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(
                solve(&mut [1., value, 0., 2.], 2, None, ok)
                    .unwrap()
                    .is_none()
            );
        }
        let polls = std::cell::Cell::new(0);
        let result = solve(&mut [1., 1., 0., 1., 2., 1., 0., 1., 3.], 3, None, || {
            polls.set(polls.get() + 1);
            if polls.get() == 7 {
                Err("cancelled")
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err("cancelled"));
        assert!(!block(&mut [1., 2., 3.], &mut [1., 1.], None, 0..=2, &mut 0, &ok).unwrap());
    }
}
