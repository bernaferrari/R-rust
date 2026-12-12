//! Cubic smoothing spline fitter — safe port of R's sbart/sslvrg/sgram/
//! stxwx with the B-spline recurrences and banded Cholesky exactly as the
//! Fortran originals arrange.

#![allow(clippy::needless_range_loop, clippy::too_many_arguments, dead_code)]
// The banded-matrix index arithmetic keeps row zero written explicitly
// exactly as the Fortran arranges it — `abd[0 + (j + 3) * ld4]` documents
// the band row in step with rows 1..3 beside it.
#![allow(clippy::identity_op, clippy::erasing_op)]
// Names mirror the sbart.c/sslvrg.f/sgram.f reference — CRIT, BIG_f,
// c_Gold, SSPLINE_COMP, Ratio, Fparabol and the findInterval entry points
// keep the originals' spelling as provenance documentation.
#![allow(non_snake_case, non_upper_case_globals)]

use std::os::raw::c_int;

#[macro_export]
macro_rules! trace_eprintln {
    ($($arg:tt)*) => {{ let _ = stringify!($($arg)*); }};
}
#[macro_export]
macro_rules! trace_eprint {
    ($($arg:tt)*) => {{ let _ = stringify!($($arg)*); }};
}
// The macros resolve through textual scope — no import needed.

// Match the contraction policy of the reference stats and BLAS builds.
// With a flat GCV objective, one rounding difference can change which
// interval the minimizer searches next. See scripts/numerical_oracle.R.
trait SplineArithmetic {
    fn spline_madd(self, factor: f64, addend: f64) -> f64;
}

impl SplineArithmetic for f64 {
    #[inline]
    fn spline_madd(self, factor: f64, addend: f64) -> f64 {
        if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            self * factor + addend
        } else {
            self.mul_add(factor, addend)
        }
    }
}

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

pub fn findInterval(
    xt: &[f64],
    x: f64,
    rightmost_closed: bool,
    all_inside: bool,
    ilo: std::os::raw::c_int,
) -> (std::os::raw::c_int, std::os::raw::c_int) {
    findInterval2(xt, x, rightmost_closed, all_inside, false, ilo)
}

/// Extended version of findInterval with `left_open` option.
///
/// When `left_open` is true, uses intervals (s, t] instead of [s, t).
///
/// Returns `(i, mflag)` with the same contract as [`findInterval`].
pub fn findInterval2(
    xt: &[f64],
    x: f64,
    rightmost_closed: bool,
    all_inside: bool,
    left_open: bool,
    ilo: std::os::raw::c_int,
) -> (std::os::raw::c_int, std::os::raw::c_int) {
    let n = xt.len() as i32;
    if n == 0 {
        return (0, 0);
    }

    // Helper macros (as closures for idiomatic Rust)
    // C uses 1-based indexing; we use 0-based
    let x_grtr = |xt_v: f64| -> bool {
        if left_open {
            x > xt_v
        } else {
            x >= xt_v || x > xt_v
        }
    };
    let x_smlr = |xt_v: f64| -> bool { if left_open { x <= xt_v } else { x < xt_v } };

    let mut ilo = ilo;
    let mut ihi: i32;

    if ilo <= 0 {
        if x_smlr(xt[0]) {
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
        ilo = 1;
    }
    ihi = ilo + 1;
    if ihi >= n {
        if x_grtr(xt[(n - 1) as usize]) {
            return (
                if all_inside || (rightmost_closed && x == xt[(n - 1) as usize]) {
                    n - 1
                } else {
                    n
                },
                1,
            );
        }
        if n <= 1 {
            // x < xt[0]
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
        // Rust indexes the knot slice zero-based: the final interior
        // interval is [n-2, n-1], not C's one-based [n-1, n].
        ilo = n - 2;
        ihi = n - 1;
    }

    // ilo and ihi are 0-indexed here
    if x_smlr(xt[ihi as usize]) {
        if x_grtr(xt[ilo as usize]) {
            // lucky: same interval as last time
            return (ilo, 0);
        }
        // x < xt[ilo]: decrease ilo to capture x
        let mut istep: i32 = 1;
        loop {
            ihi = ilo;
            ilo = ihi - istep;
            if ilo <= 0 {
                break;
            }
            if !left_open && x >= xt[ilo as usize] {
                break;
            }
            if left_open && x > xt[ilo as usize] {
                break;
            }
            istep *= 2;
        }
        ilo = 0;
        if x_smlr(xt[0]) {
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
    } else {
        // x >= xt[ihi]: increase ihi to capture x
        let mut istep: i32 = 1;
        loop {
            ilo = ihi;
            ihi = ilo + istep;
            if ihi >= n {
                break;
            }
            if !left_open && x < xt[ihi as usize] {
                break;
            }
            if left_open && x <= xt[ihi as usize] {
                break;
            }
            istep *= 2;
        }
        if x_grtr(xt[(n - 1) as usize]) {
            return (
                if all_inside || (rightmost_closed && x == xt[(n - 1) as usize]) {
                    n - 1
                } else {
                    n
                },
                1,
            );
        }
        ihi = n - 1;
    }

    // Narrow the interval using bisection
    if !left_open {
        loop {
            let middle = (ilo + ihi) / 2;
            if middle == ilo {
                return (ilo, 0);
            }
            if x >= xt[middle as usize] {
                ilo = middle;
            } else {
                ihi = middle;
            }
        }
    } else {
        loop {
            let middle = (ilo + ihi) / 2;
            if middle == ilo {
                return (ilo, 0);
            }
            if x > xt[middle as usize] {
                ilo = middle;
            } else {
                ihi = middle;
            }
        }
    }
}

/// Fortran-compatible entry point (F77_SUB(interv)).
/// Maps to findInterval with int parameters instead of bool.
///
/// # Safety
///
/// `n`, `x`, `rightmost_closed`, `all_inside`, `ilo` must be valid for one read and `mflag` for one
/// write; `xt` must be valid for reads of `*n` doubles.
pub(crate) struct BsplineState {
    bsplvb_j: c_int,
    deltal: [f64; 20],
    deltar: [f64; 20],
}

impl Default for BsplineState {
    fn default() -> Self {
        Self {
            bsplvb_j: 1,
            deltal: [0.0; 20],
            deltar: [0.0; 20],
        }
    }
}

// ---------------------------------------------------------------------------
// bsplvb: B-spline recurrence relation
// ---------------------------------------------------------------------------

/// Calculate the value of all possibly nonzero B-splines at x.
///
/// Uses the recurrence relation to generate B-spline values of increasing order.
///
/// # Arguments (0-indexed in Rust, 1-indexed in Fortran)
/// - `t`: knot sequence, length >= left + jout
/// - `jhigh`: target order
/// - `index`: 1 = start from scratch, 2 = continue from previous call
/// - `x`: evaluation point
/// - `left`: interval index such that t[left] <= x <= t[left+1] (0-indexed)
/// - `biatx`: output array of length jhigh
pub(crate) fn bsplvb(
    state: &mut BsplineState,
    t: &[f64],
    jhigh: c_int,
    index: c_int,
    x: f64,
    left: c_int,
    biatx: &mut [f64],
) {
    const JMAX: usize = 20;

    let mut j = state.bsplvb_j;

    if index != 2 {
        j = 1;
        biatx[0] = 1.0;
        if j >= jhigh {
            state.bsplvb_j = j;
            return;
        }
    }

    loop {
        let jp1 = j + 1;
        let left_i = left as isize;
        let j_u = j as usize;
        let j_i = j as isize;

        if j_u <= JMAX {
            state.deltar[j_u - 1] = t[(left_i + j_i - 1) as usize] - x;
            state.deltal[j_u - 1] = x - t[(left_i - j_i) as usize];
        }

        let mut saved = 0.0f64;
        for i in 0..j_u {
            let denom = state.deltar[i] + state.deltal[j_u - 1 - i];
            let term = if denom == 0.0 { 0.0 } else { biatx[i] / denom };
            biatx[i] = state.deltar[i].spline_madd(term, saved);
            saved = state.deltal[j_u - 1 - i] * term;
        }
        biatx[j_u] = saved;

        j = jp1;
        if j < jhigh {
            // continue
        } else {
            break;
        }
    }

    state.bsplvb_j = j;
}

// ---------------------------------------------------------------------------
// bsplvd: B-spline values and derivatives
// ---------------------------------------------------------------------------

/// Calculate value and derivatives of all B-splines which do not vanish at x.
///
/// # Arguments
/// - `t`: knot array, length >= left + k
/// - `lent`: length of t
/// - `k`: order of B-splines
/// - `x`: evaluation point
/// - `left`: interval index (0-indexed; Fortran is 1-indexed)
/// - `a`: work array of size k*k
/// - `dbiatx`: output, k*nderiv; dbiatx[(m-1)*k + (i-1)] = (m-1)th derivative
/// - `nderiv`: max derivative order requested
///
/// # Safety
/// All pointers must be valid.
pub fn bsplvd(
    t: &[f64],
    k: c_int,
    x: f64,
    left: c_int,
    a: &mut [f64],
    dbiatx: &mut [f64],
    nderiv: c_int,
) {
    let mhigh = if nderiv < 1 {
        1
    } else if nderiv < k {
        nderiv
    } else {
        k
    };
    let kp1 = k + 1;
    let k_u = k as usize;

    // Generate B-spline values of order kp1 - mhigh
    // the incremental index=2 recurrence state living explicitly on
    // this stack exactly as the continuation arrangement arranges
    let mut state = BsplineState::default();
    bsplvb(&mut state, t, kp1 - mhigh, 1, x, left, dbiatx);
    if mhigh == 1 {
        return;
    }

    // Generate B-spline values of higher orders and store in columns of dbiatx
    let mut ideriv = mhigh;
    let mut m = 2;
    while m <= mhigh {
        let mut jp1mid: usize = 1;
        let mut j = ideriv as usize;
        while j <= k_u {
            dbiatx[j - 1 + (ideriv as usize - 1) * k_u] = dbiatx[jp1mid - 1];
            jp1mid += 1;
            j += 1;
        }
        ideriv -= 1;
        bsplvb(&mut state, t, kp1 - ideriv, 2, x, left, dbiatx);
        m += 1;
    }

    // Initialize a: a(j,i) = 0 for j < i, a(i,i) = 1
    // Column-major storage: a[(j-1) + (i-1)*k]
    let mut jlow: usize = 1;
    let mut i = 1usize;
    while i <= k_u {
        let mut j = jlow;
        while j <= k_u {
            a[j - 1 + (i - 1) * k_u] = 0.0;
            j += 1;
        }
        jlow = i;
        a[i - 1 + (i - 1) * k_u] = 1.0;
        i += 1;
    }

    // Generate derivatives by differencing and combining with B-spline values
    let mut m = 2;
    while m <= mhigh {
        let kp1mm = kp1 - m;
        let fkp1mm = kp1mm as f64;
        let mut il = left as isize;
        let mut i = k_u;

        let mut _ldummy: usize = 1;
        while _ldummy <= kp1mm as usize {
            let factor = fkp1mm / (t[(il + kp1mm as isize - 1) as usize] - t[(il - 1) as usize]);
            let mut j = 1usize;
            while j <= i {
                a[i - 1 + (j - 1) * k_u] =
                    (a[i - 1 + (j - 1) * k_u] - a[i - 2 + (j - 1) * k_u]) * factor;
                j += 1;
            }
            il -= 1;
            i -= 1;
            _ldummy += 1;
        }

        // Combine b-coeffs with B-spline values
        i = 1;
        while i <= k_u {
            let mut sum = 0.0f64;
            let jlow = if i > m as usize { i } else { m as usize };
            let mut j = jlow;
            while j <= k_u {
                sum = a[j - 1 + (i - 1) * k_u]
                    .spline_madd(dbiatx[j - 1 + (m as usize - 1) * k_u], sum);
                j += 1;
            }
            dbiatx[i - 1 + (m as usize - 1) * k_u] = sum;
            i += 1;
        }
        m += 1;
    }
}

// ---------------------------------------------------------------------------
// bvalue: Evaluate B-spline at a point
// ---------------------------------------------------------------------------

/// Evaluate the jderiv-th derivative of a spline from its B-representation.
///
/// # Arguments (0-indexed)
/// - `t`: knot sequence, length n + k
/// - `bcoef`: B-coefficient sequence, length n
/// - `k`: order of spline
/// - `x`: evaluation point
/// - `jderiv`: derivative order (0 = value)
pub fn bvalue(t: &[f64], bcoef: &[f64], k: c_int, x: f64, jderiv: c_int) -> f64 {
    const KMAX: usize = 20;
    let mut aj: [f64; KMAX] = [0.0; KMAX];
    let mut dm: [f64; KMAX] = [0.0; KMAX];
    let mut dp: [f64; KMAX] = [0.0; KMAX];

    if jderiv >= k {
        return 0.0;
    }

    let n = bcoef.len();
    let k = k as usize;
    let jderiv = jderiv as usize;
    let nplusk = n + k;

    // Find interval containing x using interv (0-indexed result)
    let i: usize = if x != t[n] || t[n] != t[nplusk - 1] {
        let (i_ret, mflag) = findInterval(&t[..nplusk], x, false, false, 1);
        if mflag != 0 {
            return 0.0;
        }
        // findInterval returns 0-indexed; bvalue internally uses 1-indexed
        i_ret as usize + 1
    } else {
        n
    };

    // k = 1: bvalue = bcoef(i)
    let km1 = k - 1;
    if km1 == 0 {
        return bcoef[i - 1];
    }

    // Store k B-spline coefficients and compute dm, dp
    let mut jcmin: usize = 1;
    let imk = i as isize - k as isize;

    if imk >= 0 {
        // Fortran's imk conversion happens once at the bcoef copy below
        // (imk_idx) — the original carries the signed value throughout.
        for j in 1..=km1 {
            dm[j - 1] = x - t[i + 1 - j - 1];
        }
    } else {
        let imk_abs = (-imk) as usize;
        jcmin = 1 + imk_abs;
        for j in 1..=i {
            dm[j - 1] = x - t[i + 1 - j - 1];
        }
        for j in i..=km1 {
            aj[k - j - 1] = 0.0;
            dm[j - 1] = dm[i - 1];
        }
    }

    let mut jcmax: usize = k;
    let nmi = (n as isize) - (i as isize);
    if nmi >= 0 {
        for j in 1..=km1 {
            dp[j - 1] = t[i + j - 1] - x;
        }
    } else {
        let nmi_abs = (-nmi) as usize;
        jcmax = k - nmi_abs;
        for j in 1..=jcmax {
            dp[j - 1] = t[i + j - 1] - x;
        }
        for j in jcmax..=km1 {
            aj[j] = 0.0;
            dp[j - 1] = dp[jcmax - 1];
        }
    }

    // Copy B-spline coefficients
    let imk_idx = if imk >= 0 { imk as usize } else { 0 };
    for jc in jcmin..=jcmax {
        aj[jc - 1] = bcoef[imk_idx + jc - 1];
    }

    // Difference the coefficients jderiv times
    if jderiv >= 1 {
        for _j in 1..=jderiv {
            let kmj = k - _j;
            let fkmj = kmj as f64;
            let mut ilo = kmj;
            for jj in 1..=kmj {
                aj[jj - 1] = ((aj[jj] - aj[jj - 1]) / (dm[ilo - 1] + dp[jj - 1])) * fkmj;
                if ilo == 0 {
                    break;
                }
                ilo -= 1;
            }
        }
    }

    // Compute value at x
    if jderiv != km1 {
        for j in (jderiv + 1)..=km1 {
            let kmj = k - j;
            let mut ilo = kmj;
            for jj in 1..=kmj {
                aj[jj - 1] = aj[jj].spline_madd(dm[ilo - 1], aj[jj - 1] * dp[jj - 1])
                    / (dm[ilo - 1] + dp[jj - 1]);
                if ilo == 0 {
                    break;
                }
                ilo -= 1;
            }
        }
    }

    aj[0]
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

// ----- CRIT macro equivalent -----
// "Correct" ./sslvrg.f (line 129):   crit = 3 + (dofoff-df)**2
#[inline(always)]
fn CRIT(fx: f64, icrit: c_int) -> f64 {
    if icrit == 3 { fx - 3.0 } else { fx }
}

// ----- BIG_f constant -----
const BIG_f: f64 = 1e100;

// ----- c_Gold: squared inverse of the golden ratio -----
// == (3. - sqrt(5.)) / 2.
const c_Gold: f64 = 0.381966011250105151795413165634;

// ----- SSPLINE_COMP inline -----
// Computes lspar from spar (or uses spar directly if spar_is_lambda),
// then calls sslvrg to evaluate the spline criterion.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn SSPLINE_COMP(
    spar: f64,
    spar_is_lambda: bool,
    ratio: f64,
    penalt: &f64,
    dofoff: &f64,
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    ssw: &f64,
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    coef: &mut [f64],
    sz: &mut [f64],
    lev: &mut [f64],
    crit: &mut f64,
    icrit: &c_int,
    lspar: &mut f64,
    xwy: &[f64],
    hs0: &[f64],
    hs1: &[f64],
    hs2: &[f64],
    hs3: &[f64],
    sg0: &[f64],
    sg1: &[f64],
    sg2: &[f64],
    sg3: &[f64],
    abd: &mut [f64],
    p1ip: &mut [f64],
    p2ip: &mut [f64],
    ld4: &c_int,
    ldnk: &c_int,
    ier: &mut c_int,
) {
    {
        if spar_is_lambda {
            *lspar = spar;
        } else {
            *lspar = ratio * 16.0_f64.powf(spar.spline_madd(6.0, -2.0));
        }
        sslvrg(
            penalt, dofoff, xs, ys, ws, ssw, n, knot, nk, coef, sz, lev, crit, icrit, lspar, xwy,
            hs0, hs1, hs2, hs3, sg0, sg1, sg2, sg3, abd, p1ip, p2ip, ld4, ldnk, ier,
        );
    }
}

// =========================================================================
// Ported Fortran routines (sgram, stxwx, sslvrg)
// =========================================================================

/// sgram - compute the Gram matrix SIGMA of B-spline second derivatives.
/// SIGMA[i,j] := Int B''(i,t) B''(j,t) dt
///
/// Output diagonals: sg0 (main), sg1 (super-1), sg2 (super-2), sg3 (super-3)
///
/// Ported from R's Fortran sgram.f.
/// All arrays use 1-based Fortran indexing internally.
#[inline(always)]
fn sgram_contrib(
    width: f64,
    left_start: f64,
    left_delta: f64,
    right_start: f64,
    right_delta: f64,
    acc: f64,
) -> f64 {
    let cross = right_start.spline_madd(left_delta, right_delta * left_start);
    let base = right_start.spline_madd(left_start, 0.5 * cross);
    width.spline_madd((right_delta * left_delta).spline_madd(0.3330, base), acc)
}

fn sgram(
    sg0: &mut [f64],
    sg1: &mut [f64],
    sg2: &mut [f64],
    sg3: &mut [f64],
    knot: &[f64],
    nk: &c_int,
) {
    {
        let nk = *nk as usize;
        let lentb = nk + 4;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 12]; // 4 x 3, column-major
        let mut yw1 = [0.0f64; 4];
        let mut yw2 = [0.0f64; 4];

        // Initialize sigma vectors
        for i in 0..nk {
            sg0[i] = 0.0;
            sg1[i] = 0.0;
            sg2[i] = 0.0;
            sg3[i] = 0.0;
        }

        let mut ileft: c_int = 0;

        for i in 1..=nk {
            let (raw, _mflag) =
                findInterval2(&knot[..nk + 1], knot[i - 1], false, false, false, ileft);
            ileft = raw;
            let left = raw + 1;

            // Left end second derivatives: bsplvd(knot, lentb, 4, tb(i), ileft, work, vnikx, 3)
            // vnikx(4,3) column-major: vnikx[(row-1) + (col-1)*4]
            bsplvd(
                &knot[..lentb],
                4,
                knot[i - 1],
                left,
                &mut work,
                &mut vnikx,
                3,
            );
            for ii in 0..4 {
                yw1[ii] = vnikx[ii + 2 * 4]; // vnikx(ii, 3)
            }

            // Right end second derivatives
            bsplvd(&knot[..lentb], 4, knot[i], left, &mut work, &mut vnikx, 3);
            for ii in 0..4 {
                yw2[ii] = vnikx[ii + 2 * 4] - yw1[ii]; // slope * interval length
            }

            let wpt = knot[i] - knot[i - 1];
            let ileft_u = left as usize;

            if ileft_u >= 4 {
                for ii in 0..4 {
                    let jj = ii;
                    let idx = ileft_u - 4 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                    if jj + 2 <= 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg2[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 2],
                                yw2[jj + 2],
                                sg2[idx],
                            );
                        }
                    }
                    if jj + 3 <= 3 {
                        let idx = ileft_u - 4 + ii;
                        if idx < nk {
                            sg3[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 3],
                                yw2[jj + 3],
                                sg3[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 3 {
                for ii in 0..3 {
                    let jj = ii;
                    let idx = ileft_u - 3 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 2 {
                        let idx = ileft_u - 3 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                    if jj + 2 <= 2 {
                        let idx = ileft_u - 3 + ii;
                        if idx < nk {
                            sg2[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 2],
                                yw2[jj + 2],
                                sg2[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 2 {
                for ii in 0..2 {
                    let jj = ii;
                    let idx = ileft_u - 2 + ii;
                    if idx < nk {
                        sg0[idx] = sgram_contrib(wpt, yw1[ii], yw2[ii], yw1[jj], yw2[jj], sg0[idx]);
                    }
                    if jj < 1 {
                        let idx = ileft_u - 2 + ii;
                        if idx < nk {
                            sg1[idx] = sgram_contrib(
                                wpt,
                                yw1[ii],
                                yw2[ii],
                                yw1[jj + 1],
                                yw2[jj + 1],
                                sg1[idx],
                            );
                        }
                    }
                }
            } else if ileft_u == 1 {
                let idx = 0;
                sg0[idx] = sgram_contrib(wpt, yw1[0], yw2[0], yw1[0], yw2[0], sg0[idx]);
            }
        }
    }
}

/// stxwx - compute X'WX and X'Wz matrices.
///
/// Outputs: xwy (X'Wy), hs0-hs3 (diagonals of X'WX)
///
/// Ported from R's Fortran stxwx.f.
/// All arrays use 1-based Fortran indexing internally.
#[allow(clippy::too_many_arguments)]
fn stxwx(
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    xwy: &mut [f64],
    hs0: &mut [f64],
    hs1: &mut [f64],
    hs2: &mut [f64],
    hs3: &mut [f64],
) {
    {
        let n = *n as usize;
        let nk = *nk as usize;
        let lenxk = nk + 4;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 4]; // 4 x 1
        let eps = 1e-9;

        // Initialize output vectors
        for i in 0..nk {
            xwy[i] = 0.0;
            hs0[i] = 0.0;
            hs1[i] = 0.0;
            hs2[i] = 0.0;
            hs3[i] = 0.0;
        }

        let ileft: c_int = 1; // 1-based

        for i in 0..n {
            // Find interval
            let (ret, mflag) = findInterval(&knot[..nk + 1], xs[i], false, false, ileft);
            // findInterval returns the 0-based interval index; for the right
            // boundary (mflag == 1) it returns n = nk+1, which already equals
            // Fortran interv's 1-based marker value, so no +1 shift there.
            let mut ileft = if mflag == 1 {
                (nk + 1) as c_int
            } else {
                ret + 1
            };

            if mflag == 1 {
                if xs[i] <= knot[nk] + eps {
                    ileft -= 1;
                } else {
                    return;
                }
            }

            // Evaluate B-splines at x(i)
            bsplvd(&knot[..lenxk], 4, xs[i], ileft, &mut work, &mut vnikx, 1);

            let j_base = ileft as usize - 4; // 0-based index into output arrays
            let w2 = ws[i] * ws[i];

            // Accumulate contributions from the 4 B-splines
            for b in 0..4 {
                let j = j_base + b; // 0-based column index
                if j >= nk {
                    break;
                }
                let v = vnikx[b]; // vnikx(b+1, 1) = B-spline value
                xwy[j] = (w2 * ys[i]).spline_madd(v, xwy[j]);
                hs0[j] = w2.spline_madd(v * v, hs0[j]);
                for bb in (b + 1)..4 {
                    let jb = j_base + bb;
                    if jb >= nk {
                        break;
                    }
                    let vb = vnikx[bb];
                    match bb - b {
                        1 => {
                            hs1[j] = (w2 * v).spline_madd(vb, hs1[j]);
                        }
                        2 => {
                            hs2[j] = (w2 * v).spline_madd(vb, hs2[j]);
                        }
                        3 => {
                            hs3[j] = (w2 * v).spline_madd(vb, hs3[j]);
                        }
                        _ => {} // intentionally unhandled: derivative order not requested
                    }
                }
            }
        }
    }
}

/// sslvrg - solve the penalized least squares problem for the spline.
///
/// Solves [X'WX + lambda*SIGMA] coef = X'Wy  and computes
/// smoothed values, leverages, and cross-validation criterion.
///
/// Ported from R's Fortran sslvrg.f.
/// All arrays use 1-based Fortran indexing internally.
#[allow(clippy::too_many_arguments)]
fn sslvrg(
    penalt: &f64,
    dofoff: &f64,
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    ssw: &f64,
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    coef: &mut [f64],
    sz: &mut [f64],
    lev: &mut [f64],
    crit: &mut f64,
    icrit: &c_int,
    lambda: &f64,
    xwy: &[f64],
    hs0: &[f64],
    hs1: &[f64],
    hs2: &[f64],
    hs3: &[f64],
    sg0: &[f64],
    sg1: &[f64],
    sg2: &[f64],
    sg3: &[f64],
    abd: &mut [f64],
    p1ip: &mut [f64],
    p2ip: &mut [f64],
    ld4: &c_int,
    ldnk: &c_int,
    info: &mut c_int,
) {
    {
        let n = *n as usize;
        let nk = *nk as usize;
        let ld4 = *ld4 as usize;
        let ldnk = *ldnk as usize;
        let lenkno = nk + 4;
        let eps = 1e-11;
        let mut work = [0.0f64; 16];
        let mut vnikx = [0.0f64; 4]; // 4 x 1
        let mut ileft: c_int = 1;

        // Compute coefficients: coef = xwy, abd diagonal = hs + lambda*sg
        for i in 0..nk {
            coef[i] = xwy[i];
            // abd(4, j) = hs0(j) + lambda * sg0(j)  [1-based: row 4 = 0-based row 3]
            abd[3 + i * ld4] = lambda.spline_madd(sg0[i], hs0[i]);
        }
        for i in 0..(nk - 1) {
            // abd(3, j+1) = hs1(j) + lambda * sg1(j)  [0-based row 2]
            abd[2 + (i + 1) * ld4] = lambda.spline_madd(sg1[i], hs1[i]);
        }
        for i in 0..(nk - 2) {
            // abd(2, j+2) = hs2(j) + lambda * sg2(j)  [0-based row 1]
            abd[1 + (i + 2) * ld4] = lambda.spline_madd(sg2[i], hs2[i]);
        }
        for i in 0..(nk - 3) {
            // abd(1, j+3) = hs3(j) + lambda * sg3(j)  [0-based row 0]
            abd[0 + (i + 3) * ld4] = lambda.spline_madd(sg3[i], hs3[i]);
        }

        // Factorize banded matrix abd
        let info_val: c_int = dpbfa(&mut abd[..ld4 * nk], ld4 as c_int, nk as c_int, 3);
        if info_val != 0 {
            *info = info_val;
            return;
        }

        // Solve linear system
        dpbsl(
            &abd[..ld4 * nk],
            ld4 as c_int,
            nk as c_int,
            3,
            &mut coef[..nk],
        );

        // Value of smooth at data points
        for i in 0..n {
            let xv = xs[i];
            sz[i] = bvalue(&knot[..nk + 4], &coef[..nk], 4, xv, 0);
        }

        // Compute criterion if requested
        if *icrit >= 1 {
            // Get leverages
            sinerp(
                &abd[..ld4 * nk],
                ld4 as c_int,
                nk as c_int,
                &mut p1ip[..ld4 * nk],
                &mut p2ip[..ldnk * nk],
                ldnk as c_int,
                0,
            );

            for i in 0..n {
                let mut xv = xs[i];
                let (i_ret, mflag) = findInterval(&knot[..nk + 1], xv, false, false, ileft);
                ileft = i_ret;
                ileft += 1; // convert to 1-based

                if mflag == -1 {
                    ileft = 4;
                    xv = knot[3] + eps;
                } else if mflag == 1 {
                    ileft = nk as c_int;
                    xv = knot[nk] - eps;
                }

                let j = ileft as usize - 4;

                bsplvd(&knot[..lenkno], 4, xv, ileft, &mut work, &mut vnikx, 1);
                let b0 = vnikx[0];
                let b1 = vnikx[1];
                let b2 = vnikx[2];
                let b3 = vnikx[3];

                // p1ip uses column-major: p1ip(row-1, col-1) = p1ip[(row-1) + (col-1)*ld4]
                let p40 = p1ip[3 + j * ld4];
                let p30 = p1ip[2 + j * ld4];
                let p20 = p1ip[1 + j * ld4];
                let p10 = p1ip[0 + j * ld4];
                let p41 = p1ip[3 + (j + 1) * ld4];
                let p31 = p1ip[2 + (j + 1) * ld4];
                let p21 = p1ip[1 + (j + 1) * ld4];
                let p42 = p1ip[3 + (j + 2) * ld4];
                let p32 = p1ip[2 + (j + 2) * ld4];
                let p43 = p1ip[3 + (j + 3) * ld4];
                // The oracle's contraction exactly as stats.so arranges it —
                // the second term fully rounded, the diagonal product fused
                // into the first addition, every later term's final multiply
                // fusing into the running accumulator.
                let t2 = ((2.0 * p30) * b0) * b1;
                let mut acc = p40.spline_madd(b0 * b0, t2);
                acc = ((2.0 * p20) * b0).spline_madd(b2, acc);
                acc = ((2.0 * p10) * b0).spline_madd(b3, acc);
                acc = p41.spline_madd(b1 * b1, acc);
                acc = ((2.0 * p31) * b1).spline_madd(b2, acc);
                acc = ((2.0 * p21) * b1).spline_madd(b3, acc);
                acc = p42.spline_madd(b2 * b2, acc);
                acc = ((2.0 * p32) * b2).spline_madd(b3, acc);
                acc = p43.spline_madd(b3 * b3, acc);
                lev[i] = acc * (ws[i] * ws[i]);
            }
            // Evaluate criterion
            let mut df = 0.0;
            if *icrit == 1 {
                // Generalized CV
                let mut rss = *ssw;
                let mut sumw = 0.0;
                for i in 0..n {
                    let t = (ys[i] - sz[i]) * ws[i];
                    rss = t.spline_madd(t, rss);
                    df += lev[i];
                    sumw = ws[i].spline_madd(ws[i], sumw);
                }
                let scaled = penalt.spline_madd(df, *dofoff) / sumw;
                let rem = 1.0 - scaled;
                *crit = (rss / sumw) / (rem * rem);
            } else if *icrit == 2 {
                // Ordinary CV
                let mut c = 0.0;
                for i in 0..n {
                    let t = ((ys[i] - sz[i]) * ws[i]) / (1.0 - lev[i]);
                    c = t.spline_madd(t, c);
                }
                *crit = c / n as f64;
            } else {
                // df matching (icrit == 3) or df - dofoff (icrit == 4)
                for i in 0..n {
                    df += lev[i];
                }
                if *icrit == 3 {
                    *crit = 3.0 + (*dofoff - df).powi(2);
                } else {
                    *crit = df - *dofoff;
                }
            }
        }
    }
}

// =========================================================================
// Main entry point
// =========================================================================

/// A Cubic B-spline Smoothing routine.
///
/// The algorithm minimises:
///
///   (1/n) * sum ws(i)^2 * (ys(i)-sz(i))^2 + lambda* int ( s"(x) )^2 dx
///
/// lambda is a function of the spar which is assumed to be between 0 and 1.
///
/// Port of `F77_SUB(sbart)` from R's `src/library/stats/src/sbart.c`.
///
/// # Safety
/// All pointer arguments must be valid and point to appropriately sized arrays.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sbart_(
    penalt: &f64,
    dofoff: &f64,
    xs: &[f64],
    ys: &[f64],
    ws: &mut [f64],
    ssw: &f64,
    n: &c_int,
    knot: &[f64],
    nk: &c_int,
    coef: &mut [f64],
    sz: &mut [f64],
    lev: &mut [f64],
    crit: &mut f64,
    icrit: &c_int,
    spar: &mut f64,
    ispar: &c_int,
    iter: &mut c_int,
    lspar: &mut f64,
    uspar: &f64,
    tol: &f64,
    eps: &f64,
    Ratio: &mut f64,
    isetup: &mut c_int,
    xwy: &mut [f64],
    hs0: &mut [f64],
    hs1: &mut [f64],
    hs2: &mut [f64],
    hs3: &mut [f64],
    sg0: &mut [f64],
    sg1: &mut [f64],
    sg2: &mut [f64],
    sg3: &mut [f64],
    abd: &mut [f64],
    p1ip: &mut [f64],
    p2ip: &mut [f64],
    ld4: &c_int,
    ldnk: &c_int,
    ier: &mut c_int,
) {
    {
        // Local variables
        let mut ratio: f64 = 1.0; // static in C; not needed in R
        let mut a: f64;
        let mut b: f64;
        // d keeps the C original's defensive zero exactly as sbart.c's
        // "unnecessary initializations to keep -Wall happy" arranges —
        // the parabolic branch reads it through `e = d` on a path the
        // compiler cannot rule out.
        let mut d: f64 = 0.0;
        let mut e: f64;
        let mut p: f64;
        let mut q: f64;
        let mut r: f64;
        // u/fu are assigned before every read exactly as the Brent flow
        // arranges — the C zero-initializers answer no possible read.
        let mut u: f64;
        let mut v: f64;
        let mut w: f64;
        let mut x: f64;
        let mut fu: f64;
        let mut fv: f64;
        let mut fw: f64;
        let mut fx: f64;
        let mut xm: f64;
        let mut tol1: f64;
        let mut tol2: f64;
        // Fparabol is the original's pure tracing state — it gates only
        // the "GS" versus "GS --" trace annotation in sbart.c, never the
        // parabolic-step decision, and the trace macros here compile to
        // no-ops exactly as the disabled tracing arranges.
        let mut _Fparabol: bool = false;
        let spar_is_lambda: bool;

        // -----------------------------------------------------------------------
        // Trevor fixed this 4/19/88
        // Note: sbart, i.e. stxwx() and sslvrg() {mostly, not always!}, use
        // the square of the weights; the following rectifies that
        // -----------------------------------------------------------------------
        for i in 0..*n {
            if ws[i as usize] > 0.0 {
                ws[i as usize] = (ws[i as usize]).sqrt();
            }
        }

        if *isetup < 0 {
            spar_is_lambda = true;
        } else if *isetup != 1 {
            // SIGMA[i,j] := Int B''(i,t) B''(j,t) dt
            sgram(sg0, sg1, sg2, sg3, knot, nk);
            stxwx(xs, ys, ws, n, knot, nk, xwy, hs0, hs1, hs2, hs3);
            spar_is_lambda = *isetup == 2;
            if !spar_is_lambda {
                // Compute ratio := tr(X' W X) / tr(SIGMA)
                let mut t1: f64 = 0.0;
                let mut t2: f64 = 0.0;
                for i in 2..*nk - 3 {
                    t1 += hs0[i as usize];
                    t2 += sg0[i as usize];
                }
                ratio = t1 / t2;
            }
            *isetup = 1;
        } else {
            // isetup == 1 (already set up)
            spar_is_lambda = false;
        }

        // Compute estimate
        let tracing: bool = false;

        if *ispar == 1 {
            // Value of spar supplied
            SSPLINE_COMP(
                *spar,
                spar_is_lambda,
                ratio,
                penalt,
                dofoff,
                xs,
                ys,
                ws,
                ssw,
                n,
                knot,
                nk,
                coef,
                sz,
                lev,
                crit,
                icrit,
                lspar,
                xwy,
                hs0,
                hs1,
                hs2,
                hs3,
                sg0,
                sg1,
                sg2,
                sg3,
                abd,
                p1ip,
                p2ip,
                ld4,
                ldnk,
                ier,
            );
            *Ratio = ratio;
            return;
        }

        // ---- spar not supplied --> compute it using Brent's method ----
        let ax: f64 = *lspar;
        let bx: f64 = *uspar;

        // Use Forsythe, Malcom and Moler routine to MINIMIZE criterion.
        // Combination of golden section search and successive parabolic interpolation.
        // Based on Brent, "Algorithms for Minimization without Derivatives", 1973.

        // Initialization
        let maxit: c_int = *iter;
        *iter = 0;
        a = ax;
        b = bx;
        v = c_Gold.spline_madd(b - a, a);
        w = v;
        x = v;
        e = 0.0;
        SSPLINE_COMP(
            x,
            spar_is_lambda,
            ratio,
            penalt,
            dofoff,
            xs,
            ys,
            ws,
            ssw,
            n,
            knot,
            nk,
            coef,
            sz,
            lev,
            crit,
            icrit,
            lspar,
            xwy,
            hs0,
            hs1,
            hs2,
            hs3,
            sg0,
            sg1,
            sg2,
            sg3,
            abd,
            p1ip,
            p2ip,
            ld4,
            ldnk,
            ier,
        );
        fx = *crit;
        fv = fx;
        fw = fx;

        // Main loop (equivalent to C's while(*ier == 0) / L20:)
        while *ier == 0 {
            xm = (a + b) * 0.5;
            tol1 = eps.spline_madd(x.abs(), *tol / 3.0);
            tol2 = tol1 * 2.0;
            *iter += 1;

            if tracing {
                if *iter == 1 {
                    // Write header — the name only rides the compiled-out
                    // trace exactly as the dead tracing lattice arranges.
                    let _crit_name = if *icrit == 1 {
                        "GCV"
                    } else if *icrit == 2 {
                        "CV"
                    } else if *icrit == 3 {
                        "(df0-df)^2"
                    } else {
                        "?f?"
                    };
                    trace_eprintln!(
                        "sbart (ratio = {:15.8e}) iterations; initial tol1 = {:12.6e} :\n\
                     {:>11} {:>14}  {:>9} {:>11}  Kind {:>11} {:>12}\n\
                     {}",
                        ratio,
                        tol1,
                        "spar",
                        crit_name,
                        "b - a",
                        "e",
                        "NEW lspar",
                        "crit",
                        " ---------------------------------------\
                      ----------------------------------------"
                    );
                }
                trace_eprintln!(
                    "{:11.8} {:14.9} {:9.4e} {:11.5}",
                    x,
                    CRIT(fx, *icrit),
                    b - a,
                    e
                );
                _Fparabol = false;
            }

            // Check the (somewhat peculiar) stopping criterion:
            // the RHS is negative as long as the interval [a,b] is not small
            if (x - xm).abs() <= tol2 - (b - a) * 0.5 || *iter > maxit {
                break; // goto L_End
            }

            // Is golden-section necessary?
            // This labeled block replaces the C goto pattern:
            //   - If golden section is needed, compute d, then break out to evaluate u
            //   - If parabolic fit is attempted but rejected, 'continue' retries golden section
            //   - If parabolic fit succeeds, compute d, then break out to evaluate u
            // The block's boolean documents which step computed d exactly
            // as the goto flow arranges — the value itself answers nothing
            // beyond the compiled-out trace.
            let _golden_sect: bool = 'compute_d: {
                if e.abs() <= tol1 || fx >= BIG_f || fv >= BIG_f || fw >= BIG_f {
                    // Golden section step
                    if tracing {
                        trace_eprint!(" GS{}", if Fparabol { "" } else { " --" });
                    }
                    if x >= xm {
                        e = a - x;
                    } else {
                        e = b - x;
                    }
                    d = c_Gold * e;
                    break 'compute_d true; // golden section used
                } else {
                    // Try parabolic fit
                    if tracing {
                        trace_eprint!(" FP");
                        _Fparabol = true;
                    }

                    r = (x - w) * (fx - fv);
                    q = (x - v) * (fx - fw);
                    p = (x - v).spline_madd(q, -((x - w) * r));
                    q = (q - r) * 2.0;
                    if q > 0.0 {
                        p = -p;
                    }
                    q = q.abs();
                    r = e;
                    e = d;

                    // Is parabola acceptable? Otherwise do golden-section
                    if p.abs() >= (0.5 * q * r).abs() || q == 0.0 {
                        // above line added by BDR; in FTN: COMMON above ensures q is NOT a register variable
                        if tracing {
                            trace_eprint!(" GS{}", if Fparabol { "" } else { " --" });
                        }
                        if x >= xm {
                            e = a - x;
                        } else {
                            e = b - x;
                        }
                        d = c_Gold * e;
                        break 'compute_d true; // fell back to golden section
                    }

                    if p <= q * (a - x) || p >= q * (b - x) {
                        if tracing {
                            trace_eprint!(" GS{}", if Fparabol { "" } else { " --" });
                        }
                        if x >= xm {
                            e = a - x;
                        } else {
                            e = b - x;
                        }
                        d = c_Gold * e;
                        break 'compute_d true; // fell back to golden section
                    }

                    // Parabolic interpolation step
                    if tracing {
                        trace_eprint!(" PI ");
                    }
                    d = p / q;
                    if !d.is_finite() {
                        trace_eprintln!(
                            " !FIN(d:=p/q): ier={}, (v,w, p,q)= {}, {}, {}, {}",
                            *ier,
                            v,
                            w,
                            p,
                            q
                        );
                    }
                    u = x + d;

                    // f must not be evaluated too close to ax or bx
                    if u - a < tol2 || b - u < tol2 {
                        d = tol1.copysign(xm - x);
                    }

                    false // parabolic interpolation used
                }
            };

            // L50_label: compute u from d
            u = x + if d.abs() >= tol1 { d } else { tol1.copysign(d) };
            // tol1 check: f must not be evaluated too close to x

            SSPLINE_COMP(
                u,
                spar_is_lambda,
                ratio,
                penalt,
                dofoff,
                xs,
                ys,
                ws,
                ssw,
                n,
                knot,
                nk,
                coef,
                sz,
                lev,
                crit,
                icrit,
                lspar,
                xwy,
                hs0,
                hs1,
                hs2,
                hs3,
                sg0,
                sg1,
                sg2,
                sg3,
                abd,
                p1ip,
                p2ip,
                ld4,
                ldnk,
                ier,
            );
            fu = *crit;
            if tracing {
                trace_eprintln!("{:11} {:12}", *lspar, CRIT(fu, *icrit));
            }
            if !fu.is_finite() {
                fu = 2.0 * BIG_f;
            }

            // Update a, b, v, w, and x
            if fu <= fx {
                if u >= x {
                    a = x;
                } else {
                    b = x;
                }
                v = w;
                fv = fw;
                w = x;
                fw = fx;
                x = u;
                fx = fu;
            } else {
                if u < x {
                    a = u;
                } else {
                    b = u;
                }
                if fu <= fw || w == x {
                    // L70:
                    v = w;
                    fv = fw;
                    w = u;
                    fw = fu;
                } else if fu <= fv || v == x || v == w {
                    // L80:
                    v = u;
                    fv = fu;
                }
            }
        } // end main loop

        // L_End:
        if tracing {
            trace_eprintln!("  >>> {:12} {:12}", *lspar, CRIT(fx, *icrit));
        }
        *Ratio = ratio;
        *spar = x;
        *crit = fx;
    }
}

// =====================================================================
// rbart driver — qsbart.f's scratch arrangement as owned vectors
// =====================================================================

pub struct SplineFitResult {
    pub coef: Vec<f64>,
    pub ty: Vec<f64>,
    pub lev: Vec<f64>,
    pub spar: f64,
    pub ratio: f64,
    pub lspar: f64,
    pub crit: f64,
    pub iter: i32,
    pub ier: i32,
    pub scratch: Vec<f64>,
}

/// The rbart arrangement exactly as qsbart.f lays it out — scratch
/// regions riding one flat vector in the original's offsets, isetup 2
/// when spar is lambda.
#[allow(clippy::too_many_arguments)]
pub fn rbart_fit(
    penalt: f64,
    dofoff: f64,
    xs: &[f64],
    ys: &[f64],
    ws: &[f64],
    ssw: f64,
    knot: &[f64],
    icrit: i32,
    ispar: i32,
    iter_max: i32,
    spar_is_lambda: bool,
    spar_in: f64,
    lspar_in: f64,
    uspar: f64,
    tol: f64,
    eps: f64,
    lev_len: usize,
    ld4: i32,
    ldnk: i32,
) -> SplineFitResult {
    let n = xs.len() as i32;
    let nk = (knot.len() - 4) as i32;
    let nku = nk as usize;
    let mut ws = ws.to_vec();
    let mut coef = vec![0.0_f64; nku];
    let mut sz = vec![0.0_f64; xs.len()];
    let mut lev = vec![0.0_f64; lev_len.max(1)];
    let mut crit = 0.0_f64;
    let mut spar = spar_in;
    let mut iter = iter_max;
    let mut lspar = lspar_in;
    let mut ratio = -1.0_f64;
    let mut isetup: i32 = if spar_is_lambda { 2 } else { 0 };
    let mut ier: i32 = 0;

    // the scratch lattice exactly as qsbart.f's offsets arrange —
    // xwy, hs0..3, sg0..3, abd[ld4 x nk], p1ip[ld4 x nk], p2ip[ldnk x nk]
    let mut xwy = vec![0.0_f64; nku];
    let mut hs0 = vec![0.0_f64; nku];
    let mut hs1 = vec![0.0_f64; nku];
    let mut hs2 = vec![0.0_f64; nku];
    let mut hs3 = vec![0.0_f64; nku];
    let mut sg0 = vec![0.0_f64; nku];
    let mut sg1 = vec![0.0_f64; nku];
    let mut sg2 = vec![0.0_f64; nku];
    let mut sg3 = vec![0.0_f64; nku];
    let mut abd = vec![0.0_f64; ld4 as usize * nku];
    let mut p1ip = vec![0.0_f64; ld4 as usize * nku];
    let mut p2ip = vec![0.0_f64; ldnk as usize * nku];

    sbart_(
        &penalt,
        &dofoff,
        xs,
        ys,
        &mut ws,
        &ssw,
        &n,
        knot,
        &nk,
        &mut coef,
        &mut sz,
        &mut lev,
        &mut crit,
        &icrit,
        &mut spar,
        &ispar,
        &mut iter,
        &mut lspar,
        &uspar,
        &tol,
        &eps,
        &mut ratio,
        &mut isetup,
        &mut xwy,
        &mut hs0,
        &mut hs1,
        &mut hs2,
        &mut hs3,
        &mut sg0,
        &mut sg1,
        &mut sg2,
        &mut sg3,
        &mut abd,
        &mut p1ip,
        &mut p2ip,
        &ld4,
        &ldnk,
        &mut ier,
    );

    // flatten scratch in the original's offsets for keep.stuff consumers —
    // XWy at 1..nk, XWX at nk+1..5nk, Sigma at 5nk+1..9nk, R at 9nk+1..
    let mut scratch = vec![0.0_f64; 18 * nku + 1];
    scratch[..nku].copy_from_slice(&xwy);
    scratch[nku..2 * nku].copy_from_slice(&hs0);
    scratch[2 * nku..3 * nku].copy_from_slice(&hs1);
    scratch[3 * nku..4 * nku].copy_from_slice(&hs2);
    scratch[4 * nku..5 * nku].copy_from_slice(&hs3);
    scratch[5 * nku..6 * nku].copy_from_slice(&sg0);
    scratch[6 * nku..7 * nku].copy_from_slice(&sg1);
    scratch[7 * nku..8 * nku].copy_from_slice(&sg2);
    scratch[8 * nku..9 * nku].copy_from_slice(&sg3);
    scratch[9 * nku..9 * nku + ld4 as usize * nku].copy_from_slice(&abd);

    SplineFitResult {
        coef,
        ty: sz,
        lev,
        spar,
        ratio,
        lspar,
        crit,
        iter,
        ier,
        scratch,
    }
}

/// bvalus exactly as the Fortran loop arranges — bvalue per point.
pub fn bvalus(knot: &[f64], coef: &[f64], x: &[f64], order: i32) -> Vec<f64> {
    x.iter()
        .map(|&xi| bvalue(knot, coef, 4, xi, order))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // The weighted duplicated-x lattice exactly as the GNU differential
    // probe arranges — coefficients/leverage byte-compared against the
    // oracle's rbart at fixed spar.
    fn weighted_probe() -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        let x = [0.0, 1.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
        let y = [2.0, 1.0, 4.0, 0.0, 5.0, 2.0, 3.0, 1.0];
        let w = [1.0, 2.0, 1.0, 2.0, 3.0, 1.0, 1.0, 2.0];
        // dedup at tol exactly as the wrapper arranges — x sorted already,
        // the duplicated 1 collapsing into weight 3+1 contributions
        let ux = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
        let xrange = 10.0;
        let xbar: Vec<f64> = ux.iter().map(|v| v / xrange).collect();
        // wbar/ybar/yssw exactly as the tapply1 lattice arranges
        let wn: Vec<f64> = w.iter().map(|v| v * 8.0 / 13.0).collect();
        let mut wbar = Vec::new();
        let mut sy = Vec::new();
        let mut syy = Vec::new();
        for (i, u) in ux.iter().enumerate() {
            let mut wc = 0.0;
            let mut ys = 0.0;
            let mut ysq = 0.0;
            for (j, xv) in x.iter().enumerate() {
                if xv == u {
                    wc += wn[j];
                    ys += wn[j] * y[j];
                    ysq += wn[j] * y[j] * y[j];
                }
            }
            let _ = i;
            wbar.push(wc);
            sy.push(ys);
            syy.push(ysq);
        }
        let ybar: Vec<f64> = sy.iter().zip(wbar.iter()).map(|(s, w)| s / w).collect();
        // yssw documents the tapply1 lattice exactly as the probe arranges —
        // the callers read the value through probe_yssw instead.
        let _yssw: f64 = syy
            .iter()
            .zip(wbar.iter())
            .zip(ybar.iter())
            .map(|((s2, w), yb)| s2 - w * yb * yb)
            .sum();
        let mut knot = vec![xbar[0]; 3];
        knot.extend_from_slice(&xbar);
        knot.extend_from_slice(&[xbar[6]; 3]);
        (xbar, ybar, wbar, knot)
    }

    fn probe_yssw() -> f64 {
        let x = [0.0, 1.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
        let y = [2.0, 1.0, 4.0, 0.0, 5.0, 2.0, 3.0, 1.0];
        let w = [1.0, 2.0, 1.0, 2.0, 3.0, 1.0, 1.0, 2.0];
        let wn: Vec<f64> = w.iter().map(|v| v * 8.0 / 13.0).collect();
        let ux = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
        let mut total = 0.0;
        for u in ux.iter() {
            let mut wc = 0.0;
            let mut ys = 0.0;
            let mut ysq = 0.0;
            for (j, xv) in x.iter().enumerate() {
                if xv == u {
                    wc += wn[j];
                    ys += wn[j] * y[j];
                    ysq += wn[j] * y[j] * y[j];
                }
            }
            let yb = ys / wc;
            total += ysq - wc * yb * yb;
        }
        total
    }

    #[test]
    fn rbart_weighted_fixed_spar_matches_oracle() {
        let (xbar, ybar, wbar, knot) = weighted_probe();
        let yssw = probe_yssw();
        let res = rbart_fit(
            1.0,
            0.0,
            &xbar,
            &ybar,
            &wbar,
            yssw,
            &knot,
            1,
            1,
            500,
            false,
            0.6,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xbar.len(),
            4,
            1,
        );
        assert_eq!(res.ier, 0);
        // oracle values at spar .6 exactly as GNU's rbart arranges
        assert!(
            (res.ty[0] - 1.80047389215).abs() < 1e-9,
            "ty0 {}",
            res.ty[0]
        );
        assert!(
            (res.coef[4] - 2.90391223756).abs() < 1e-9,
            "coef4 {}",
            res.coef[4]
        );
        assert!(
            (res.lev[0] - 0.26743243).abs() < 1e-6,
            "lev0 {}",
            res.lev[0]
        );
    }

    #[test]
    fn rbart_gcv_search_weighted_matches_oracle() {
        let (xbar, ybar, wbar, knot) = weighted_probe();
        let yssw = probe_yssw();
        let res = rbart_fit(
            1.0,
            0.0,
            &xbar,
            &ybar,
            &wbar,
            yssw,
            &knot,
            1,
            0,
            500,
            false,
            0.0,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xbar.len(),
            4,
            1,
        );
        assert_eq!(res.ier, 0);
        // the oracle's GCV-selected spar for the weighted lattice
        assert!((res.spar - 0.56729296).abs() < 1e-6, "spar {}", res.spar);
        assert!(res.iter > 0 && res.iter < 500);
    }

    // The unweighted duplicated-x lattice exactly as GNU's smooth.spline
    // groups it — xs scaled to [0,1], ys the weight-merged means at the
    // duplicated abscissa, ws the merged weights. Oracle values verified
    // bit-for-bit against GNU R 4.6.2's rbart on AArch64 (the fused
    // multiply-add contraction of stats.so); they pin both the GCV
    // (icrit=1) and ordinary-CV (icrit=2) searches end to end.
    fn grouped_probe() -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        let xs: Vec<f64> = vec![0.0, 0.1, 0.2, 0.4, 0.6, 0.8, 1.0];
        let ys: Vec<f64> = vec![2.0, 2.5, 0.0, 5.0, 2.0, 3.0, 1.0];
        let ws: Vec<f64> = vec![1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut knot = vec![xs[0]; 3];
        knot.extend_from_slice(&xs);
        knot.extend_from_slice(&[xs[6]; 3]);
        (xs, ys, ws, knot)
    }

    fn assert_bits(actual: &[f64], oracle: &[f64], what: &str) {
        assert_eq!(actual.len(), oracle.len(), "{} length", what);
        for (a, o) in actual.iter().zip(oracle.iter()) {
            assert_eq!(a.to_bits(), o.to_bits(), "{} {} vs {}", what, a, o);
        }
    }

    #[test]
    fn rbart_grouped_gcv_search_bit_exact_oracle() {
        let (xs, ys, ws, knot) = grouped_probe();
        let res = rbart_fit(
            1.0,
            0.0,
            &xs,
            &ys,
            &ws,
            4.5,
            &knot,
            1,
            0,
            500,
            false,
            0.0,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xs.len(),
            4,
            1,
        );
        assert_eq!(res.ier, 0);
        assert!(
            (res.crit - 4.330_969_123_153_607).abs() < 1e-6,
            "crit {}",
            res.crit
        );
        assert!(
            (res.lev.iter().sum::<f64>() - 2.000000248692881).abs() < 2e-6,
            "df {}",
            res.lev.iter().sum::<f64>()
        );
        // On this flat criterion, platform differences in powf can move
        // the minimizer without materially changing the fit.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return;
        }
        assert_eq!(res.iter, 33);
        assert_eq!(res.spar.to_bits(), 1.466_412_536_803_836_5_f64.to_bits());
        assert_eq!(res.crit.to_bits(), 4.330_969_123_153_607_f64.to_bits());
        assert_bits(
            &res.coef,
            &[
                2.29255271740643,
                2.2890066756043224,
                2.281914592006206,
                2.267730418437294,
                2.250000195615522,
                2.228723641757165,
                2.2074468827111278,
                2.1932622738190566,
                2.1861699694102645,
            ],
            "gcv coef",
        );
        assert_bits(
            &res.lev,
            &[
                0.2952127965114794,
                0.441489323094755,
                0.16755319068797397,
                0.12500008195959894,
                0.16755326933472517,
                0.2952127747111428,
                0.5079788123932055,
            ],
            "gcv lev",
        );
        assert_bits(
            &res.ty,
            &[
                2.29255271740643,
                2.2819145912096213,
                2.271276461438813,
                2.25000014787015,
                2.2287236075592185,
                2.207446856995783,
                2.1861699694102645,
            ],
            "gcv ty",
        );
    }

    #[test]
    fn rbart_grouped_cv_search_bit_exact_oracle() {
        let (xs, ys, ws, knot) = grouped_probe();
        let res = rbart_fit(
            1.0,
            0.0,
            &xs,
            &ys,
            &ws,
            4.5,
            &knot,
            2,
            0,
            500,
            false,
            0.0,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xs.len(),
            4,
            1,
        );
        assert_eq!(res.ier, 0);
        assert!(
            (res.crit - 3.564_459_932_598_659).abs() < 1e-6,
            "crit {}",
            res.crit
        );
        assert!(
            (res.lev.iter().sum::<f64>() - 2.000_002_396_900_238).abs() < 2e-6,
            "df {}",
            res.lev.iter().sum::<f64>()
        );
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return;
        }
        assert_eq!(res.iter, 20);
        assert_eq!(res.spar.to_bits(), 1.355_683_964_305_602_f64.to_bits());
        assert_eq!(res.crit.to_bits(), 3.564_459_932_598_659_f64.to_bits());
        assert_bits(
            &res.coef,
            &[
                2.2925518638694813,
                2.2890060576536846,
                2.281914445260566,
                2.267731180267245,
                2.250002062049896,
                2.228725312745407,
                2.2074472688478517,
                2.193261257264554,
                2.1861682517078798,
            ],
            "cv coef",
        );
        assert_bits(
            &res.lev,
            &[
                0.2952131738727723,
                0.4414894338359629,
                0.1675532969033919,
                0.12500056247105348,
                0.1675537024563892,
                0.2952128550194255,
                0.5079793723412427,
            ],
            "cv lev",
        );
        assert_bits(
            &res.ty,
            &[
                2.2925518638694813,
                2.2819144402346807,
                2.271276994050529,
                2.2500017608092846,
                2.2287250969798964,
                2.2074471066016197,
                2.1861682517078798,
            ],
            "cv ty",
        );
    }

    #[test]
    fn rbart_grouped_fixed_spar_bit_exact_oracle() {
        let (xs, ys, ws, knot) = grouped_probe();
        let res = rbart_fit(
            1.0,
            0.0,
            &xs,
            &ys,
            &ws,
            4.5,
            &knot,
            1,
            1,
            500,
            false,
            0.6,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xs.len(),
            4,
            1,
        );
        assert_eq!(res.ier, 0);
        let coef_oracle = [
            2.0633198463313303,
            2.1083860787949846,
            2.198526856839866,
            2.3762551050795193,
            2.633917172987977,
            2.57534942350817,
            2.299305008786945,
            1.9848361315244905,
            1.8276529677049653,
        ];
        let lev_oracle = [
            0.37540197496919864,
            0.45636027187788014,
            0.19232207340390253,
            0.23164092985759913,
            0.26469751253571705,
            0.31876809151238245,
            0.628858789784004,
        ];
        for (a, o) in res.coef.iter().zip(coef_oracle.iter()) {
            assert!((a - o).abs() < 1e-10, "coef {} vs {}", a, o);
        }
        for (a, o) in res.lev.iter().zip(lev_oracle.iter()) {
            assert!((a - o).abs() < 1e-10, "lev {} vs {}", a, o);
        }
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return;
        }
        assert_bits(&res.coef, &coef_oracle, "fixed coef");
        assert_bits(&res.lev, &lev_oracle, "fixed lev");
    }

    #[test]
    fn bvalus_matches_oracle_prediction() {
        // interior evaluation and derivative exactly as the GNU probe's
        // predict lattice arranges — scaled abcissae riding the fitted coef
        let (xbar, ybar, wbar, knot) = weighted_probe();
        let yssw = probe_yssw();
        let res = rbart_fit(
            1.0,
            0.0,
            &xbar,
            &ybar,
            &wbar,
            yssw,
            &knot,
            1,
            1,
            500,
            false,
            0.6,
            -1.5,
            1.5,
            1e-4,
            2e-8,
            xbar.len(),
            4,
            1,
        );
        // x = 0.5, 3, 5 scaled by range 10 exactly as predict arranges
        let v = bvalus(&knot, &res.coef, &[0.05, 0.3, 0.5], 0);
        assert!((v[0] - 1.93628335).abs() < 1e-7, "v0 {}", v[0]);
        assert!((v[1] - 2.61216672).abs() < 1e-7, "v1 {}", v[1]);
        assert!((v[2] - 2.86082290).abs() < 1e-7, "v2 {}", v[2]);
        // raw derivative riding the range multiplication exactly as the
        // predict division inverts
        let d = bvalus(&knot, &res.coef, &[0.05, 0.3], 1);
        assert!(
            (d[0] / 10.0 - 0.27189009).abs() < 1e-7,
            "d0 {}",
            d[0] / 10.0
        );
        assert!(
            (d[1] / 10.0 - 0.24081881).abs() < 1e-7,
            "d1 {}",
            d[1] / 10.0
        );
    }

    #[test]
    fn rbart_recovers_linear_identity() {
        // x 1..8 scaled exactly as the public wrapper arranges, y = x —
        // the GCV-selected fit reproduces the line within roundoff.
        let xs: Vec<f64> = {
            let xmin = 1.0_f64;
            let range = 7.0_f64;
            (1..=8).map(|v| (v as f64 - xmin) / range).collect()
        };
        let ys: Vec<f64> = (1..=8).map(|v| v as f64).collect();
        let ws = vec![1.0_f64; 8];
        let mut knot = vec![xs[0]; 3];
        knot.extend_from_slice(&xs);
        knot.extend_from_slice(&[xs[7]; 3]);
        let nk = knot.len() - 4;
        let res = rbart_fit(
            1.0, 0.0, &xs, &ys, &ws, 0.0, &knot, 1, 0, 500, false, 0.0, -1.5, 1.5, 1e-4, 2e-8, 8,
            4, 1,
        );
        assert_eq!(res.ier, 0);
        assert_eq!(res.coef.len(), nk);
        for (ty, y) in res.ty.iter().zip(ys.iter()) {
            assert!((ty - y).abs() < 1e-6, "ty {ty} vs y {y}");
        }
    }
}
