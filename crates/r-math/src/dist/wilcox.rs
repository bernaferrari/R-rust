// Wilcoxon rank sum distribution: dwilcox, pwilcox, qwilcox, rwilcox
// Ported from R's nmath/wilcox.c
//
// Original by R Core Team, based on AS70 (C) 1974 Royal Statistical Society

use crate::constants::*;
use crate::dpq::*;
use crate::error::*;
use crate::special::choose::{choose_with_warnings, lchoose_with_warnings};
use crate::sysmath::*;
use crate::utils::*;
use std::os::raw::{c_double, c_int};

const DBL_EPSILON: f64 = 2.220446049250313e-16;

// Per-session cached workspace for cwilcox.
// w[i][j] is a Vec<f64> of size (c+1) where c = m*n/2 (when i,j are swapped to i<=j).
// A value of -1.0 means "not yet computed".
// We store a HashMap keyed by (i, j) pairs.
/// cwilcox: count the number of choices with statistic = k
/// This counts the number of subsets of size n from {1, ..., m+n}
/// whose Wilcoxon rank sum statistic equals k.
fn cwilcox(ms: &mut crate::state::MathState, k: i32, m: i32, n: i32) -> f64 {
    let u = m * n;
    if k < 0 || k > u {
        return 0.0;
    }
    let mut k = k;
    let c = u / 2;
    if k > c {
        k = u - k; // hence k <= floor(u / 2)
    }

    let (i, j) = if m < n { (m, n) } else { (n, m) };
    // hence i <= j

    if j == 0 {
        // and hence i == 0
        return if k == 0 { 1.0 } else { 0.0 };
    }

    // Simplify: if k < j, same count as cwilcox(ms, k, i, k)
    if j > 0 && k < j {
        return cwilcox(ms, k, i, k);
    }

    // Check cache first
    let cached = {
        let cache = &mut ms.wilcox_cache;
        match cache.get(&(i, j)) {
            Some(entry) if entry.len() > k as usize && entry[k as usize] >= 0.0 => {
                Some(entry[k as usize])
            }
            _ => None,
        }
    };
    if let Some(val) = cached {
        return val;
    }

    // Compute value (recursive calls happen outside the borrow)
    let val = if j == 0 {
        if k == 0 { 1.0 } else { 0.0 }
    } else {
        cwilcox(ms, k - j, i - 1, j) + cwilcox(ms, k, i, j - 1)
    };

    // Store in cache
    {
        let cache = &mut ms.wilcox_cache;
        let entry = cache
            .entry((i, j))
            .or_insert_with(|| vec![-1.0_f64; (c + 1) as usize]);
        if (k as usize) < entry.len() {
            entry[k as usize] = val;
        }
    };

    val
}

// =====================================================================
// dwilcox
// =====================================================================

#[must_use]
pub fn dwilcox_inner(ms: &mut crate::state::MathState, x: f64, m: f64, n: f64, log_p: bool) -> f64 {
    // IEEE_754
    if isnan(x) || isnan(m) || isnan(n) {
        return x + m + n;
    }
    let m = r_forceint(m);
    let n = r_forceint(n);
    if m <= 0.0 || n <= 0.0 {
        return ml_warn_return_nan();
    }

    if r_nonint(x) {
        return r_d__0(log_p);
    }
    let x = r_forceint(x);
    if x < 0.0 || x > m * n {
        return r_d__0(log_p);
    }

    let mm = m as i32;
    let nn = n as i32;
    let xx = x as i32;

    if log_p {
        let count = cwilcox(ms, xx, mm, nn);
        log(count) - lchoose_with_warnings(m + n, n, &mut ms.warnings)
    } else {
        let count = cwilcox(ms, xx, mm, nn);
        count / choose_with_warnings(m + n, n, &mut ms.warnings)
    }
}

// =====================================================================
// pwilcox
// =====================================================================

#[must_use]
pub fn pwilcox_inner(
    ms: &mut crate::state::MathState,
    q: f64,
    m: f64,
    n: f64,
    lower_tail: bool,
    log_p: bool,
) -> f64 {
    // IEEE_754
    if isnan(q) || isnan(m) || isnan(n) {
        return q + m + n;
    }
    if !r_finite(m) || !r_finite(n) {
        return ml_warn_return_nan();
    }
    let m = r_forceint(m);
    let n = r_forceint(n);
    if m <= 0.0 || n <= 0.0 {
        return ml_warn_return_nan();
    }

    let q = floor(q + 1e-7);

    if q < 0.0 {
        return r_dt_0(lower_tail, log_p);
    }
    if q >= m * n {
        return r_dt_1(lower_tail, log_p);
    }

    let mm = m as i32;
    let nn = n as i32;

    let denom = choose_with_warnings(m + n, n, &mut ms.warnings);
    let mut p = 0.0;
    let mut lower_tail = lower_tail;

    // Use summation of probs over the shorter range
    if q <= (m * n / 2.0) {
        let q_int = q as i32;
        for i in 0..=q_int {
            p += cwilcox(ms, i, mm, nn) / denom;
        }
    } else {
        let q_int = (m * n - q) as i32;
        for i in 0..q_int {
            p += cwilcox(ms, i, mm, nn) / denom;
        }
        lower_tail = !lower_tail; // p = 1 - p;
    }

    r_dt_val(p, lower_tail, log_p)
}

// =====================================================================
// qwilcox
// =====================================================================

#[must_use]
pub fn qwilcox_inner(
    ms: &mut crate::state::MathState,
    x: f64,
    m: f64,
    n: f64,
    lower_tail: bool,
    log_p: bool,
) -> f64 {
    // IEEE_754
    if isnan(x) || isnan(m) || isnan(n) {
        return x + m + n;
    }
    if !r_finite(x) || !r_finite(m) || !r_finite(n) {
        return ml_warn_return_nan();
    }

    // R_Q_P01_check validates only the probability range. The finite
    // support boundaries below must follow sample-size validation.
    if (log_p && x > 0.0) || (!log_p && (x < 0.0 || x > 1.0)) {
        return ml_warn_return_nan();
    }

    let m = r_forceint(m);
    let n = r_forceint(n);
    if m <= 0.0 || n <= 0.0 {
        return ml_warn_return_nan();
    }

    // R_Q_P01_boundaries(p, 0, m*n)
    // Check boundary values
    let p_is_0 = if log_p {
        x == if lower_tail { ML_NEGINF } else { 0.0 }
    } else {
        x == if lower_tail { 0.0 } else { 1.0 }
    };
    let p_is_1 = if log_p {
        x == if lower_tail { 0.0 } else { ML_NEGINF }
    } else {
        x == if lower_tail { 1.0 } else { 0.0 }
    };

    if p_is_0 {
        return 0.0;
    }
    if p_is_1 {
        return m * n;
    }

    let mut x = x;
    if log_p || !lower_tail {
        x = r_dt_qiv(x, lower_tail, log_p); // lower_tail, non-log "p"
    }

    let mm = m as i32;
    let nn = n as i32;

    let denom = choose_with_warnings(m + n, n, &mut ms.warnings);
    let mut p = 0.0;
    let mut q: i32 = 0;

    if x <= 0.5 {
        x -= 10.0 * DBL_EPSILON;
        loop {
            p += cwilcox(ms, q, mm, nn) / denom;
            if p >= x {
                break;
            }
            q += 1;
        }
    } else {
        x = 1.0 - x + 10.0 * DBL_EPSILON;
        loop {
            p += cwilcox(ms, q, mm, nn) / denom;
            if p > x {
                q = (m * n - q as f64) as i32;
                break;
            }
            q += 1;
        }
    }

    q as f64
}

// =====================================================================
// rwilcox
// =====================================================================

/// r_unif_index: generate a random non-negative integer < dn
/// using rejection sampling from integers below the next larger power of two.
/// Ported from R's standalone/sunif.c
fn r_unif_index(rng: &mut dyn FnMut() -> f64, dn: i32) -> i32 {
    if dn <= 0 {
        return 0;
    }
    let bits = ceil(log2(dn as f64)) as i32;
    loop {
        let mut v: i64 = 0;
        let mut n = 0;
        while n <= bits {
            let v1 = (rng() * 65536.0) as i64;
            v = 65536 * v + v1;
            n += 16;
        }
        // mask out the bits that are not needed
        v &= (1i64 << bits) - 1;
        if (dn as i64) > v {
            return v as i32;
        }
    }
}

#[must_use]
pub fn rwilcox_inner(rng: &mut dyn FnMut() -> f64, m: f64, n: f64) -> f64 {
    // IEEE_754
    if isnan(m) || isnan(n) {
        return m + n;
    }
    let m = r_forceint(m);
    let n = r_forceint(n);
    if m < 0.0 || n < 0.0 {
        return ml_warn_return_nan();
    }

    if m == 0.0 || n == 0.0 {
        return 0.0;
    }

    if m + n > i32::MAX as f64 {
        return ml_warn_return_nan();
    }
    let mut ranks: Vec<i32> = (0..(m + n) as i32).collect();
    draw_rank_sum(&mut ranks, n as usize, |remaining| {
        r_unif_index(rng, remaining as i32) as usize
    })
}

/// Draw without replacement from ranks initialized to 0..m+n. The caller
/// supplies the active R session's index sampler.
pub fn draw_rank_sum(ranks: &mut [i32], n: usize, mut index: impl FnMut(usize) -> usize) -> f64 {
    let mut total = 0.0;
    for i in 0..n {
        let remaining = ranks.len() - i;
        let j = index(remaining);
        total += ranks[j] as f64;
        ranks[j] = ranks[remaining - 1];
    }
    total - n as f64 * (n as f64 - 1.0) / 2.0
}

// =====================================================================
// FFI shims
// =====================================================================

#[must_use]
pub fn dwilcox(
    ms: &mut crate::state::MathState,
    x: c_double,
    m: c_double,
    n: c_double,
    give_log: c_int,
) -> c_double {
    dwilcox_inner(ms, x, m, n, give_log != 0)
}

pub fn pwilcox(
    ms: &mut crate::state::MathState,
    q: c_double,
    m: c_double,
    n: c_double,
    lower_tail: c_int,
    log_p: c_int,
) -> c_double {
    pwilcox_inner(ms, q, m, n, lower_tail != 0, log_p != 0)
}

pub fn qwilcox(
    ms: &mut crate::state::MathState,
    p: c_double,
    m: c_double,
    n: c_double,
    lower_tail: c_int,
    log_p: c_int,
) -> c_double {
    qwilcox_inner(ms, p, m, n, lower_tail != 0, log_p != 0)
}

#[must_use]
pub fn rwilcox(rng: &mut dyn FnMut() -> f64, m: c_double, n: c_double) -> c_double {
    rwilcox_inner(rng, m, n)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn dwilcox_is_bit_identical_when_m_and_n_swap() {
        let mut ms_state = crate::state::MathState::default();
        {
            for &(m, n) in &[(2.0, 3.0), (7.0, 9.0), (6.0, 10.0), (5.0, 10.0)] {
                let max = (m * n) as i32 + 1;
                for x in -1..=max {
                    let xf = x as f64;
                    let a = dwilcox_inner(&mut ms_state, xf, m, n, false);
                    let b = dwilcox_inner(&mut ms_state, xf, n, m, false);
                    assert_eq!(
                        a.to_bits(),
                        b.to_bits(),
                        "dwilcox(&mut ms_state, {xf}, {m}, {n})={a} != dwilcox(&mut ms_state, {xf}, {n}, {m})={b}"
                    );
                }
            }
        }
    }
    #[test]
    fn qwilcox_log_one_uses_finite_support_after_size_validation() {
        let mut ms_state = crate::state::MathState::default();
        {
            for lower in [false, true] {
                let expected = if lower { 12.0 } else { 0.0 };
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 0.0, 3.0, 4.0, lower, true),
                    expected
                );
                assert_eq!(
                    qwilcox_inner(&mut ms_state, -0.0, 3.0, 4.0, lower, true),
                    expected
                );
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 0.0, 0.51, 4.0, lower, true),
                    if lower { 4.0 } else { 0.0 }
                );
                for m in [0.0, -1.0, 0.49] {
                    assert!(qwilcox_inner(&mut ms_state, 0.0, m, 4.0, lower, true).is_nan());
                }
                assert!(
                    qwilcox_inner(&mut ms_state, f64::NEG_INFINITY, 3.0, 4.0, lower, true).is_nan()
                );
            }
            // Boundary and invalid-size paths must not allocate count caches.
            assert!(ms_state.wilcox_cache.is_empty());
        }
    }
    #[test]
    fn qwilcox_finite_probability_neighbors_stay_unchanged() {
        let mut ms_state = crate::state::MathState::default();
        {
            for lower in [false, true] {
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 0.5_f64.ln(), 3.0, 4.0, lower, true),
                    6.0
                );
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 0.99_f64.ln(), 3.0, 4.0, lower, true),
                    if lower { 12.0 } else { 0.0 }
                );
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 0.0, 3.0, 4.0, lower, false),
                    if lower { 0.0 } else { 12.0 }
                );
                assert_eq!(
                    qwilcox_inner(&mut ms_state, 1.0, 3.0, 4.0, lower, false),
                    if lower { 12.0 } else { 0.0 }
                );
            }
        }
    }
}
