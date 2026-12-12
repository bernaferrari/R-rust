// Wilcoxon rank sum distribution: dwilcox, pwilcox, qwilcox, rwilcox
// Ported from R's nmath/wilcox.c
//
// Original by R Core Team, based on AS70 (C) 1974 Royal Statistical Society

use crate::constants::*;
use crate::dpq::*;
use crate::error::*;
use crate::special::choose::{choose_with_warnings, lchoose_with_warnings};
use crate::state::RankError;
use crate::sysmath::*;
use crate::utils::*;
use std::os::raw::{c_double, c_int};

const DBL_EPSILON: f64 = 2.220446049250313e-16;

// One sample of size one gives a uniform statistic. GNU sums 1/(n+1)
// repeatedly, so direct multiplication can change a quantile at a tie.
// Within one binary exponent, a rounded addition advances by a fixed
// number of ulps. Check two steps for the initial ties-to-even transition,
// then jump to the last sum before the spacing changes.
fn uniform_sum(mut terms: u32, denom: f64) -> f64 {
    let step = 1.0 / denom;
    let mut sum = 0.0_f64;
    while terms != 0 {
        sum += step;
        terms -= 1;
        let bits = sum.to_bits();
        let last = bits | ((1_u64 << 52) - 1);
        let next = (sum + step).to_bits();
        if next > last {
            continue;
        }
        let stride = next - bits;
        if stride == 0 {
            break;
        }
        if (f64::from_bits(next) + step).to_bits() - next != stride {
            continue;
        }
        let jumps = ((last - bits) / stride).min(u64::from(terms));
        sum = f64::from_bits(bits + jumps * stride);
        terms -= jumps as u32;
    }
    sum
}

fn uniform_quantile(p: f64, support: u32) -> f64 {
    let upper = p > 0.5;
    let threshold = if upper {
        1.0 - p + 10.0 * DBL_EPSILON
    } else {
        p - 10.0 * DBL_EPSILON
    };
    let mut lo = 0;
    let mut hi = support;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let cdf = uniform_sum(mid + 1, f64::from(support) + 1.);
        if cdf > threshold || (!upper && cdf == threshold) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    f64::from(if upper { support - lo } else { lo })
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

    if m * n > i32::MAX as f64 {
        return ms.rank_failure(RankError::TooLarge);
    }
    let mm = m as i32;
    let nn = n as i32;
    let xx = x as i32;

    if log_p {
        let count = ms.rank_count(mm, nn, xx);
        log(count) - lchoose_with_warnings(m + n, n, &mut ms.warnings)
    } else {
        let count = ms.rank_count(mm, nn, xx);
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

    if m * n > i32::MAX as f64 {
        return ms.rank_failure(RankError::TooLarge);
    }
    let mm = m as i32;
    let nn = n as i32;

    if mm == 1 || nn == 1 {
        let reflected = q > m * n / 2.0;
        let terms = if reflected { m * n - q } else { q + 1. };
        return r_dt_val(
            uniform_sum(terms as u32, m * n + 1.),
            lower_tail != reflected,
            log_p,
        );
    }

    let denom = choose_with_warnings(m + n, n, &mut ms.warnings);
    let mut p = 0.0;
    let mut lower_tail = lower_tail;

    // Use summation of probs over the shorter range
    if q <= (m * n / 2.0) {
        let q_int = q as i32;
        for i in 0..=q_int {
            p += ms.rank_count(mm, nn, i) / denom;
            if !p.is_finite() {
                return f64::NAN;
            }
        }
    } else {
        let q_int = (m * n - q) as i32;
        for i in 0..q_int {
            p += ms.rank_count(mm, nn, i) / denom;
            if !p.is_finite() {
                return f64::NAN;
            }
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

    if m * n > i32::MAX as f64 {
        return ms.rank_failure(RankError::TooLarge);
    }
    let mm = m as i32;
    let nn = n as i32;

    if mm == 1 || nn == 1 {
        return uniform_quantile(x, (mm * nn) as u32);
    }

    let denom = choose_with_warnings(m + n, n, &mut ms.warnings);
    if !denom.is_finite() {
        return f64::NAN;
    }
    let mut p = 0.0;
    let mut q: i32 = 0;

    if x <= 0.5 {
        x -= 10.0 * DBL_EPSILON;
        loop {
            p += ms.rank_count(mm, nn, q) / denom;
            if !p.is_finite() {
                return f64::NAN;
            }
            if p >= x {
                break;
            }
            if q == i32::MAX || f64::from(q) >= m * n {
                return f64::NAN;
            }
            q += 1;
        }
    } else {
        x = 1.0 - x + 10.0 * DBL_EPSILON;
        loop {
            p += ms.rank_count(mm, nn, q) / denom;
            if !p.is_finite() {
                return f64::NAN;
            }
            if p > x {
                q = (m * n - q as f64) as i32;
                break;
            }
            if q == i32::MAX || f64::from(q) >= m * n {
                return f64::NAN;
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
    fn uniform_shortcut_preserves_sequential_rounding() {
        for support in [1, 2, 3, 7, 30, 48, 73, 255, 512, 1000, 4096, 65534] {
            let denom = f64::from(support) + 1.;
            let mut sum = 0.;
            for terms in 1..=support + 1 {
                sum += 1. / denom;
                if terms < 100 || terms % 53 == 0 || terms == support + 1 {
                    assert_eq!(uniform_sum(terms, denom), sum);
                }
            }
        }
    }

    #[test]
    fn large_uniform_ranks_do_not_iterate_over_the_support() {
        let mut ms = crate::state::MathState::default();
        let support = f64::from(i32::MAX);
        for (m, n) in [(1., support), (support, 1.)] {
            assert_eq!(pwilcox_inner(&mut ms, 1073741823., m, n, true, false), 0.5);
            assert_eq!(qwilcox_inner(&mut ms, 0.5, m, n, true, false), 1073741823.);
            assert_eq!(
                qwilcox_inner(&mut ms, 0.25, m, n, false, false),
                1610612735.
            );
            assert_eq!(
                pwilcox_inner(&mut ms, 1610612735., m, n, false, false),
                0.25
            );
        }
        assert_eq!(ms.rank_cache_bytes(), 0);
    }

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
            assert_eq!(ms_state.rank_cache_bytes(), 0);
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
