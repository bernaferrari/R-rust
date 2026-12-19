//! Banded BLAS helpers, Cholesky factorization/solve, and inverse
//! band inner products (`dpbfa`, `dpbsl`, `sinerp`).

use std::os::raw::c_int;

use super::SplineArithmetic;

fn ddot(dx: &[f64], dy: &[f64]) -> f64 {
    let mut sum = 0.0f64;
    for (&x, &y) in dx.iter().zip(dy.iter()) {
        sum = x.spline_madd(y, sum);
    }
    sum
}

// ---------------------------------------------------------------------------
// daxpy: BLAS vector addition
// ---------------------------------------------------------------------------

/// Compute dy = dy + da * dx element-wise.
fn daxpy(da: f64, dx: &[f64], dy: &mut [f64]) {
    if da == 0.0 {
        return;
    }
    for (y, &x) in dy.iter_mut().zip(dx.iter()) {
        *y = da.spline_madd(x, *y);
    }
}

// ---------------------------------------------------------------------------
// dpbfa: Banded Cholesky factorization
// ---------------------------------------------------------------------------

/// Factor a symmetric positive definite matrix stored in band form.
///
/// On entry, abd contains the upper triangle in band storage. On return,
/// abd contains the upper triangular factor R such that A = R^T * R.
///
/// # Arguments (1-indexed Fortran, converted to 0-indexed Rust)
/// - `abd`: matrix in band storage, dimension (lda, n)
/// - `lda`: leading dimension of abd, lda >= m + 1
/// - `n`: order of the matrix
/// - `m`: number of diagonals above main diagonal
///
/// # Returns
/// 0 on success, k if the leading minor of order k is not positive definite.
pub fn dpbfa(abd: &mut [f64], lda: c_int, n: c_int, m: c_int) -> c_int {
    let lda = lda as usize;
    let m = m as usize;
    let n = n as usize;

    let mut j: usize = 1; // 1-based
    while j <= n {
        let mut s = 0.0f64;
        let mut ik = m + 1; // 1-based row in abd
        let mut jk = if j > m { j - m } else { 1 };
        let mu = if m + 2 > j { m + 2 - j } else { 1 }; // max(m+2-j, 1)

        if m >= mu {
            let mut k = mu;
            while k <= m {
                let t = abd[k - 1 + (j - 1) * lda]
                    - ddot(
                        &abd[ik - 1 + (jk - 1) * lda..ik - 1 + (jk - 1) * lda + (k - mu)],
                        &abd[mu - 1 + (j - 1) * lda..mu - 1 + (j - 1) * lda + (k - mu)],
                    );
                let t = t / abd[m + (jk - 1) * lda];
                abd[k - 1 + (j - 1) * lda] = t;
                s = t.spline_madd(t, s);
                ik -= 1;
                jk += 1;
                k += 1;
            }
        }

        s = abd[m + (j - 1) * lda] - s;
        if s <= 0.0 {
            return j as c_int; // leading minor of order j is not positive definite
        }

        abd[m + (j - 1) * lda] = s.sqrt();
        j += 1;
    }
    0
}

// ---------------------------------------------------------------------------
// dpbsl: Solve banded positive definite system
// ---------------------------------------------------------------------------

/// Solve A*x = b where A is factored by dpbfa.
///
/// # Arguments (1-indexed Fortran, converted to 0-indexed Rust)
/// - `abd`: factored matrix from dpbfa, dimension (lda, n)
/// - `lda`: leading dimension of abd
/// - `n`: order of the matrix
/// - `m`: number of diagonals above main diagonal
/// - `b`: right hand side vector, overwritten with solution
pub fn dpbsl(abd: &[f64], lda: c_int, n: c_int, m: c_int, b: &mut [f64]) {
    let lda = lda as usize;
    let m = m as usize;
    let n = n as usize;

    // Solve trans(R) * y = b
    let mut k: usize = 1;
    while k <= n {
        let lm = if k > m { m } else { k - 1 }; // min(k-1, m)
        let la = m + 1 - lm; // 1-based row in abd
        let lb = k - lm; // 1-based index in b
        let t = ddot(
            &abd[la - 1 + (k - 1) * lda..la - 1 + (k - 1) * lda + lm],
            &b[lb - 1..lb - 1 + lm],
        );
        b[k - 1] = (b[k - 1] - t) / abd[m + (k - 1) * lda];
        k += 1;
    }

    // Solve R * x = y
    let mut kb: usize = 1;
    while kb <= n {
        let k = n + 1 - kb; // 1-based
        let lm = if k > m { m } else { k - 1 }; // min(k-1, m)
        let la = m + 1 - lm;
        let lb = k - lm;
        b[k - 1] /= abd[m + (k - 1) * lda];
        let t = -b[k - 1];
        daxpy(
            t,
            &abd[la - 1 + (k - 1) * lda..la - 1 + (k - 1) * lda + lm],
            &mut b[lb - 1..lb - 1 + lm],
        );
        kb += 1;
    }
}

// ---------------------------------------------------------------------------
// sinerp: Inner products between columns of L^{-1}
// ---------------------------------------------------------------------------

/// Compute inner products between columns of L^{-1} where L = abd is a banded
/// matrix with 3 subdiagonals.
///
/// # Arguments
/// - `abd`: banded matrix, dimension (ld4, nk) — column-major
/// - `ld4`: leading dimension of abd (typically 4)
/// - `nk`: number of columns
/// - `p1ip`: output array, dimension (ld4, nk) — column-major
/// - `p2ip`: output array, dimension (ldnk, nk) — column-major
/// - `ldnk`: leading dimension of p2ip
/// - `flag`: 0 = skip pass 2, nonzero = compute pass 2
pub fn sinerp(
    abd: &[f64],
    ld4: c_int,
    nk: c_int,
    p1ip: &mut [f64],
    p2ip: &mut [f64],
    ldnk: c_int,
    flag: c_int,
) {
    let ld4 = ld4 as usize;
    let nk = nk as usize;
    let ldnk = ldnk as usize;

    let mut wjm3 = [0.0f64; 3];
    let mut wjm2 = [0.0f64; 2];
    let mut wjm1 = [0.0f64; 1];

    // Pass 1: compute p1ip
    for ii in 0..nk {
        // j is 1-based Fortran index
        let j = nk - ii;
        let j0 = j - 1; // 0-based column index
        // abd(4,j) = abd[3 + j0*ld4] (row 3 = 4th row 0-based)
        let c0 = 1.0 / abd[3 + j0 * ld4];

        let (c1, c2, c3) = if j0 + 3 < nk {
            // j <= nk-3
            (
                abd[0 + (j0 + 3) * ld4] * c0,
                abd[1 + (j0 + 2) * ld4] * c0,
                abd[2 + (j0 + 1) * ld4] * c0,
            )
        } else if j0 + 3 == nk {
            // j == nk-2
            (
                0.0,
                abd[1 + (j0 + 2) * ld4] * c0,
                abd[2 + (j0 + 1) * ld4] * c0,
            )
        } else if j0 + 2 == nk {
            // j == nk-1
            (0.0, 0.0, abd[2 + (j0 + 1) * ld4] * c0)
        } else {
            // j == nk
            (0.0, 0.0, 0.0)
        };

        // p1ip(1,j) through p1ip(4,j): rows 0-3 of column j0
        // The oracle's contraction exactly as stats.so arranges it — the
        // second term of every sum fully rounded, the first product fused
        // into the addition, later terms' final multiplies fusing onward.
        let mut ip1 = c1.spline_madd(wjm3[0], c2 * wjm3[1]);
        ip1 = c3.spline_madd(wjm3[2], ip1);
        p1ip[0 + j0 * ld4] = -ip1;
        let mut ip2 = c1.spline_madd(wjm3[1], c2 * wjm2[0]);
        ip2 = c3.spline_madd(wjm2[1], ip2);
        p1ip[1 + j0 * ld4] = -ip2;
        let mut ip3 = c1.spline_madd(wjm3[2], c2 * wjm2[1]);
        ip3 = c3.spline_madd(wjm1[0], ip3);
        p1ip[2 + j0 * ld4] = -ip3;
        let mut ip4 = c0.spline_madd(c0, (c1 * c1) * wjm3[0]);
        ip4 = ((2.0 * c1) * c2).spline_madd(wjm3[1], ip4);
        ip4 = ((2.0 * c1) * c3).spline_madd(wjm3[2], ip4);
        ip4 = (c2 * c2).spline_madd(wjm2[0], ip4);
        ip4 = ((2.0 * c2) * c3).spline_madd(wjm2[1], ip4);
        ip4 = (c3 * c3).spline_madd(wjm1[0], ip4);
        p1ip[3 + j0 * ld4] = ip4;

        wjm3[0] = wjm2[0];
        wjm3[1] = wjm2[1];
        wjm3[2] = p1ip[1 + j0 * ld4];
        wjm2[0] = wjm1[0];
        wjm2[1] = p1ip[2 + j0 * ld4];
        wjm1[0] = p1ip[3 + j0 * ld4];
    }

    // Pass 2: compute p2ip (only if flag != 0; R always calls with flag=0)
    if flag != 0 {
        for ii in 0..nk {
            let j = nk - ii; // 1-based
            let j0 = j - 1; // 0-based
            for k in 1..=4usize {
                if j0 + k > nk {
                    break;
                }
                p2ip[j0 + (j0 + k - 1) * ldnk] = p1ip[4 - k + j0 * ld4];
            }
        }

        for ii in 0..nk {
            let j = nk - ii; // 1-based
            let j0 = j - 1; // 0-based
            if j0 >= 4 {
                let mut k = j0 - 4;
                loop {
                    let c0 = 1.0 / abd[3 + k * ld4];
                    let c1 = abd[0 + (k + 3) * ld4] * c0;
                    let c2 = abd[1 + (k + 2) * ld4] * c0;
                    let c3 = abd[2 + (k + 1) * ld4] * c0;
                    p2ip[k + j0 * ldnk] = -(c1 * p2ip[k + 3 + j0 * ldnk]
                        + c2 * p2ip[k + 2 + j0 * ldnk]
                        + c3 * p2ip[k + 1 + j0 * ldnk]);
                    if k == 0 {
                        break;
                    }
                    k -= 1;
                }
            }
        }
    }
}
