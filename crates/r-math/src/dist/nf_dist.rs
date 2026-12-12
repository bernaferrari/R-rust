// Noncentral F distribution: dnf, pnf, qnf, rnf
// Ported from dnf.c, pnf.c, qnf.c, rnf.c
//
// dnf.c author: Peter Ruckdeschel
// pnf.c, qnf.c: R Core Team
// rnf: based on rnchisq (Kuensch suggestion)

use crate::sysmath::*;

use crate::constants::*;
use crate::dpq::*;
use crate::error::*;

use super::chisq::rchisq_inner;
use super::gamma::{dgamma_inner, rgamma_inner};
use super::poisson::rpois_inner;

/// Random variates from noncentral chi-squared distribution
/// Ported from rnchisq.c
fn rnchisq(
    rng: &mut (impl crate::rng::RandomSource + ?Sized),
    ms: &mut crate::state::MathState,
    df: f64,
    lambda: f64,
) -> f64 {
    if isnan(df) || !r_finite(lambda) || df < 0.0 || lambda < 0.0 {
        return ml_warn_return_nan();
    }

    if lambda == 0.0 {
        if df == 0.0 {
            0.0
        } else {
            rgamma_inner(rng, ms, df / 2.0, 2.0)
        }
    } else {
        let mut r = rpois_inner(rng, ms, lambda / 2.0);
        if r > 0.0 {
            r = rchisq_inner(rng, ms, 2.0 * r);
        }
        if df > 0.0 {
            r += rgamma_inner(rng, ms, df / 2.0, 2.0);
        }
        r
    }
}

// =====================================================================
// dnf
// =====================================================================

#[must_use]
pub fn dnf_inner(x: f64, df1: f64, df2: f64, ncp: f64, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| dnf_inner_with_warnings(x, df1, df2, ncp, log_p, warnings))
}

/// Explicit-sink form of [`dnf_inner`].
pub fn dnf_inner_with_warnings(
    x: f64,
    df1: f64,
    df2: f64,
    ncp: f64,
    log_p: bool,
    _warnings: &mut WarningSink,
) -> f64 {
    // IEEE_754
    if isnan(x) || isnan(df1) || isnan(df2) || isnan(ncp) {
        return x + df2 + df1 + ncp;
    }

    if df1 <= 0.0 || df2 <= 0.0 || ncp < 0.0 {
        return ml_warn_return_nan();
    }
    if x < 0.0 {
        return r_d__0(log_p);
    }
    if !r_finite(ncp) {
        return ml_warn_return_nan();
    }

    if !r_finite(df1) && !r_finite(df2) {
        // both +Inf
        if x == 1.0 {
            return ML_POSINF;
        } else {
            return r_d__0(log_p);
        }
    }
    if !r_finite(df2) {
        // df2 = +Inf
        return df1 * super::nchisq::dnchisq_inner(x * df1, df1, ncp, log_p);
    }
    if df1 > 1e14 && ncp < 1e7 {
        let f = 1.0 + ncp / df1;
        let z = dgamma_inner(1.0 / x / f, df2 / 2.0, 2.0 / df2, log_p);
        return if log_p {
            z - 2.0 * log(x) - log(f)
        } else {
            z / (x * x) / f
        };
    }

    let y = (df1 / df2) * x;
    let z = super::nbeta::dnbeta_inner(y / (1.0 + y), df1 / 2.0, df2 / 2.0, ncp, log_p);
    if log_p {
        z + log(df1) - log(df2) - 2.0 * log1p(y)
    } else {
        z * (df1 / df2) / (1.0 + y) / (1.0 + y)
    }
}

// =====================================================================
// pnf
// =====================================================================

#[must_use]
pub fn pnf_inner(x: f64, df1: f64, df2: f64, ncp: f64, lower_tail: bool, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| {
        pnf_inner_with_warnings(x, df1, df2, ncp, lower_tail, log_p, warnings)
    })
}

/// Explicit-sink form of [`pnf_inner`].
pub fn pnf_inner_with_warnings(
    x: f64,
    df1: f64,
    df2: f64,
    ncp: f64,
    lower_tail: bool,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    // IEEE_754
    if isnan(x) || isnan(df1) || isnan(df2) || isnan(ncp) {
        return x + df2 + df1 + ncp;
    }
    if df1 <= 0.0 || df2 <= 0.0 || ncp < 0.0 {
        return ml_warn_return_nan();
    }
    if !r_finite(ncp) {
        return ml_warn_return_nan();
    }
    if !r_finite(df1) && !r_finite(df2) {
        return ml_warn_return_nan();
    }

    // R_P_bounds_01(x, 0., ML_POSINF);
    if x < 0.0 {
        return r_dt_0(lower_tail, log_p);
    }
    if x == 0.0 {
        return r_dt_0(lower_tail, log_p);
    }
    if !r_finite(x) {
        return r_dt_1(lower_tail, log_p);
    }

    if df2 > 1e8 {
        return super::nchisq::pnchisq_inner_with_warnings(
            x * df1,
            df1,
            ncp,
            lower_tail,
            log_p,
            warnings,
        );
    }

    let y = (df1 / df2) * x;
    super::nbeta::pnbeta2_with_warnings(
        y / (1.0 + y),
        1.0 / (1.0 + y),
        df1 / 2.0,
        df2 / 2.0,
        ncp,
        lower_tail,
        log_p,
        warnings,
    )
}

// =====================================================================
// qnf
// =====================================================================

#[must_use]
pub fn qnf_inner(p: f64, df1: f64, df2: f64, ncp: f64, lower_tail: bool, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| {
        qnf_inner_with_warnings(p, df1, df2, ncp, lower_tail, log_p, warnings)
    })
}

/// Explicit-sink form of [`qnf_inner`].
pub fn qnf_inner_with_warnings(
    p: f64,
    df1: f64,
    df2: f64,
    ncp: f64,
    lower_tail: bool,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    // IEEE_754
    if isnan(p) || isnan(df1) || isnan(df2) || isnan(ncp) {
        return p + df1 + df2 + ncp;
    }
    if df1 <= 0.0 || df2 <= 0.0 || ncp < 0.0 {
        return ml_warn_return_nan();
    }
    if !r_finite(ncp) {
        return ml_warn_return_nan();
    }
    if !r_finite(df1) && !r_finite(df2) {
        return ml_warn_return_nan();
    }

    // R_Q_P01_boundaries(p, 0, ML_POSINF);
    if log_p {
        if p > 0.0 {
            return ml_warn_return_nan();
        }
        if p == 0.0 {
            return if lower_tail { ML_POSINF } else { 0.0 };
        }
        if p == ML_NEGINF {
            return if lower_tail { 0.0 } else { ML_POSINF };
        }
    } else {
        if p < 0.0 || p > 1.0 {
            return ml_warn_return_nan();
        }
        if p == 0.0 {
            return if lower_tail { 0.0 } else { ML_POSINF };
        }
        if p == 1.0 {
            return if lower_tail { ML_POSINF } else { 0.0 };
        }
    }

    if df2 > 1e8 {
        return super::nchisq::qnchisq_inner_with_warnings(
            p, df1, ncp, lower_tail, log_p, warnings,
        ) / df1;
    }

    let y = super::nbeta::qnbeta_inner_with_warnings(
        p,
        df1 / 2.0,
        df2 / 2.0,
        ncp,
        lower_tail,
        log_p,
        warnings,
    );
    y / (1.0 - y) * (df2 / df1)
}

// =====================================================================
// rnf
// =====================================================================

#[must_use]
pub fn rnf_inner(
    rng: &mut (impl crate::rng::RandomSource + ?Sized),
    ms: &mut crate::state::MathState,
    df1: f64,
    df2: f64,
    ncp: f64,
) -> f64 {
    if isnan(df1) || isnan(df2) || isnan(ncp) {
        return ml_warn_return_nan();
    }
    if df1 <= 0.0 || df2 <= 0.0 || ncp < 0.0 {
        return ml_warn_return_nan();
    }

    let v1 = if !r_finite(df1) {
        1.0
    } else {
        rnchisq(rng, ms, df1, ncp) / df1
    };

    let v2 = if !r_finite(df2) {
        1.0
    } else {
        rchisq_inner(rng, ms, df2) / df2
    };

    v1 / v2
}

// =====================================================================
// FFI shims
// =====================================================================

#[must_use]
pub fn dnf(x: f64, df1: f64, df2: f64, ncp: f64, give_log: i32) -> f64 {
    dnf_inner(x, df1, df2, ncp, give_log != 0)
}

#[must_use]
pub fn pnf(x: f64, df1: f64, df2: f64, ncp: f64, lower_tail: i32, log_p: i32) -> f64 {
    pnf_inner(x, df1, df2, ncp, lower_tail != 0, log_p != 0)
}

#[must_use]
pub fn qnf(p: f64, df1: f64, df2: f64, ncp: f64, lower_tail: i32, log_p: i32) -> f64 {
    qnf_inner(p, df1, df2, ncp, lower_tail != 0, log_p != 0)
}

#[must_use]
pub fn rnf(
    rng: &mut (impl crate::rng::RandomSource + ?Sized),
    ms: &mut crate::state::MathState,
    df1: f64,
    df2: f64,
    ncp: f64,
) -> f64 {
    rnf_inner(rng, ms, df1, df2, ncp)
}

#[cfg(test)]
mod pnf_tests {
    use super::pnf_inner;

    #[test]
    fn pnf_large_x_ncp_log_survival_stays_finite() {
        let x = 1e16 * 1.1_f64.powi(0);
        let p = pnf_inner(x, 1.0, 1.0, 20.0, false, true);
        assert!(
            p.is_finite(),
            "pnf({x}, 1, 1, ncp=20, lower=F, log=T) = {p}"
        );
        assert!(p < 0.0);
        assert!((-18.0..-16.0).contains(&p), "got {p}");
    }
}
