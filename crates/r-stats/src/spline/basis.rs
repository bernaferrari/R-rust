//! B-spline recurrence state, values, derivatives, and B-representation
//! evaluation (`BsplineState`, `bsplvb`, `bsplvd`, `bvalue`).

use std::os::raw::c_int;

use super::SplineArithmetic;
use super::interval::findInterval;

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
