// Noncentral t distribution: dnt, pnt, qnt, rnt
// Ported from dnt.c, pnt.c, qnt.c
//
// dnt.c: Claus Ekstrom, July 15, 2003.
//   From Johnson, Kotz and Balakrishnan (1995) [2nd ed.; formula (31.15), p.516]
// pnt.c: Algorithm AS 243, Lenth,R.V. (1989). Appl. Statist., Vol.38, 185-189.
// qnt.c: Inverts pnt via bisection
// rnt: R generates noncentral t as (rnchisq(1, ncp^2) + norm_rand(rng, )) / sqrt(rchisq(rng, ms, df) / df)

use crate::constants::*;
use crate::dpq::*;
use crate::error::*;
use crate::special::gamma::lgammafn_with_warnings;
use crate::sysmath::*;
use crate::utils::*;
use std::os::raw::{c_double, c_int};

use super::beta::pbeta_inner_with_warnings;
use super::chisq::rchisq_inner;
use super::nchisq::rnchisq_inner;
use super::normal::{dnorm4_inner, norm_rand, pnorm5_inner};
use super::t_dist::{dt_inner, pt_inner_with_warnings, qt_inner_with_warnings};

// Constants
const M_SQRT_2dPI: f64 = 0.79788456080286535587989211986876; // sqrt(2/pi)
const M_LN_SQRT_PI: f64 = 0.572364942924700087071713667651; // ln(sqrt(pi)) = ln(pi)/2
const M_LN2: f64 = 0.693147180559945309417232121458; // log(2)
const DBL_EPSILON: f64 = 2.220446049250313e-16;
const DBL_MAX: f64 = 1.7976931348623157e+308;
const DBL_MIN_EXP: i32 = -1022;

// ---- dnt ----

#[must_use]
pub fn dnt_inner(x: f64, df: f64, ncp: f64, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| dnt_inner_with_warnings(x, df, ncp, log_p, warnings))
}

/// Explicit-sink form of [`dnt_inner`].
pub fn dnt_inner_with_warnings(
    x: f64,
    df: f64,
    ncp: f64,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    // IEEE_754
    if isnan(x) || isnan(df) {
        return x + df;
    }

    /* If non-positive df then error */
    if df <= 0.0 {
        return ml_warn_return_nan();
    }

    if ncp == 0.0 {
        return dt_inner(x, df, log_p);
    }

    /* If x is infinite then return 0 */
    if !r_finite(x) {
        return r_d__0(log_p);
    }

    /* If infinite df then the density is identical to a
       normal distribution with mean = ncp.  However, the formula
       loses a lot of accuracy around df=1e9; revisit if extreme-df precision becomes important.
    */
    if !r_finite(df) || df > 1e8 {
        return dnorm4_inner(x, ncp, 1.0, log_p);
    }

    /* Do calculations on log scale to stabilize */

    /* Consider two cases: x ~= 0 or not */
    let u: f64 = if fabs(x) > sqrt(df * DBL_EPSILON) {
        // |x| > eps * sqrt(df)
        log(df) - log(fabs(x))
            + log(fabs(
                pnt_inner_with_warnings(
                    x * sqrt((df + 2.0) / df),
                    df + 2.0,
                    ncp,
                    true,
                    false,
                    warnings,
                ) - pnt_inner_with_warnings(x, df, ncp, true, false, warnings),
            ))
        /* Numerical note: the expression above still suffers from some cancellation. */
    } else {
        /* x ~= 0 : -> same value as for  x = 0 */
        lgammafn_with_warnings((df + 1.0) / 2.0, warnings)
            - lgammafn_with_warnings(df / 2.0, warnings)
            - (M_LN_SQRT_PI + 0.5 * (log(df) + ncp * ncp))
    };

    if log_p { u } else { exp(u) }
}

// ---- pnt ----

#[must_use]
pub fn pnt_inner(t: f64, df: f64, ncp: f64, lower_tail: bool, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| {
        pnt_inner_with_warnings(t, df, ncp, lower_tail, log_p, warnings)
    })
}

/// Explicit-sink form of [`pnt_inner`].
pub fn pnt_inner_with_warnings(
    t: f64,
    df: f64,
    ncp: f64,
    lower_tail: bool,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    pnt_with_limit::<1000>(t, df, ncp, lower_tail, log_p, warnings)
}

// The production instantiation retains GNU's fixed 1000-iteration limit.
// A smaller test instantiation exercises the otherwise rare exhaustion branch.
fn pnt_with_limit<const ITRMAX: i32>(
    t: f64,
    df: f64,
    ncp: f64,
    lower_tail: bool,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    let mut lower_tail = lower_tail;

    let albeta: f64;
    let mut a: f64;
    let b: f64;
    let mut errbd: f64;
    let lambda: f64;
    let mut rxb: f64;
    let mut x: f64;

    let mut geven: f64;
    let mut godd: f64;
    let mut p: f64;
    let mut q: f64;
    let mut s: f64;
    let mut tnc: f64;
    let mut xeven: f64;
    let mut xodd: f64;

    /* note - itrmax and errmax may be changed to suit one's needs. */
    let itrmax: i32 = ITRMAX;
    let errmax: f64 = 1.0e-12;

    if df <= 0.0 {
        return ml_warn_return_nan();
    }
    if ncp == 0.0 {
        return pt_inner_with_warnings(t, df, lower_tail, log_p, warnings);
    }

    if !r_finite(t) {
        return if t < 0.0 {
            r_dt_0(lower_tail, log_p)
        } else {
            r_dt_1(lower_tail, log_p)
        };
    }

    let (negdel, tt, del) = if t >= 0.0 {
        (false, t, ncp)
    } else {
        /* We deal quickly with left tail if extreme,
        since pt(q, df, ncp) <= pt(0, df, ncp) = \Phi(-ncp) */
        if ncp > 40.0 && (!log_p || !lower_tail) {
            return r_dt_0(lower_tail, log_p);
        }
        (true, -t, -ncp)
    };

    if df > 4e5 || del * del > 2.0 * M_LN2 * (-(DBL_MIN_EXP as f64)) {
        /*-- 2nd part: if del > 37.62, then p=0 below
        Numerical note: this test should depend on `df', `tt' and `del'. */
        /* Approx. from Abramowitz & Stegun 26.7.10 (p.949) */
        let s = 1.0 / (4.0 * df);

        return pnorm5_inner(
            tt * (1.0 - s),
            del,
            sqrt(1.0 + tt * tt * 2.0 * s),
            lower_tail != negdel,
            log_p,
        );
    }

    /* initialize twin series */
    /* Guenther, J. (1978). Statist. Computn. Simuln. vol.6, 199. */

    x = t * t;
    rxb = df / (x + df); /* := (1 - x) {x below} -- but more accurately */
    x = x / (x + df); /* in [0,1) */
    if x > 0.0 {
        /* <==>  t != 0 */
        lambda = del * del;
        p = 0.5 * exp(-0.5 * lambda);
        if p == 0.0 {
            /* underflow! */
            /*========== really use an other algorithm for this case !!! */
            crate::error::ml_warning_to(crate::constants::ME_UNDERFLOW, "pnt", warnings);
            crate::error::ml_warning_to(crate::constants::ME_RANGE, "pnt", warnings);
            return r_dt_0(lower_tail, log_p);
        }
        q = M_SQRT_2dPI * p * del;
        s = 0.5 - p;
        /* s = 0.5 - p = 0.5*(1 - exp(-.5 L)) =  -0.5*expm1(-.5 L)) */
        if s < 1e-7 {
            s = -0.5 * expm1(-0.5 * lambda);
        }
        a = 0.5;
        b = 0.5 * df;
        /* rxb = (1 - x) ^ b   [ ~= 1 - b*x for tiny x --> see 'xeven' below]
         *       where '(1 - x)' =: rxb {accurately!} above */
        rxb = pow(rxb, b);
        albeta = M_LN_SQRT_PI + lgammafn_with_warnings(b, warnings)
            - lgammafn_with_warnings(0.5 + b, warnings);
        xodd = pbeta_inner_with_warnings(x, a, b, true, false, warnings); /* lower=TRUE, log_p=FALSE */
        godd = 2.0 * rxb * exp(a * log(x) - albeta);
        let tnc_val = b * x;
        xeven = if tnc_val < DBL_EPSILON {
            tnc_val
        } else {
            1.0 - rxb
        };
        geven = tnc_val * rxb;
        // The pinned arm64 GNU build rounds the even product first, then
        // accumulates the odd product with fmadd. A one-ulp difference
        // here is amplified by the final complement and qnt bisection.
        tnc = p.mul_add(xodd, q * xeven);

        /* repeat until convergence or iteration limit */
        let mut it: i32 = 1;
        while it <= itrmax {
            /* stock `for(it = 1; it <= itrmax; it++)`: the body sees the
            current iteration number; the increment happens last. */
            a += 1.0;
            xodd -= godd;
            xeven -= geven;
            godd *= x * (a + b - 1.0) / a;
            geven *= x * (a + b - 0.5) / (a + 0.5);
            p *= lambda / (2.0 * (it as f64));
            q *= lambda / (2.0 * (it as f64) + 1.0);
            tnc += p.mul_add(xodd, q * xeven);
            s -= p;
            /* R 2.4.0 added test for rounding error here. */
            if s < -1.0e-10 {
                /* happens e.g. for (t,df,ncp)=(40,10,38.5), after 799 it.*/
                crate::error::ml_warning_to(crate::constants::ME_PRECISION, "pnt", warnings);
                break;
            }
            if s <= 0.0 && it > 1 {
                break;
            }
            errbd = 2.0 * s * (xodd - godd);
            if fabs(errbd) < errmax {
                break; /*convergence*/
            }
            it += 1;
        }
        if it > itrmax {
            crate::error::ml_warning_to(crate::constants::ME_NOCONV, "pnt", warnings);
        }
    } else {
        /* x = t = 0 */
        tnc = 0.0;
    }
    // finis:
    tnc += pnorm5_inner(-del, 0.0, 1.0, true, false); /* lower=TRUE, log_p=FALSE */

    lower_tail = lower_tail != negdel; /* xor */
    if tnc > 1.0 - 1e-10 && lower_tail {
        crate::error::ml_warning_to(crate::constants::ME_PRECISION, "pnt{final}", warnings);
    }

    r_dt_val(fmin2(tnc, 1.0), lower_tail, log_p) /* Precaution */
}

// ---- qnt ----

#[must_use]
pub fn qnt_inner(p: f64, df: f64, ncp: f64, lower_tail: bool, log_p: bool) -> f64 {
    with_stderr_warnings(|warnings| {
        qnt_inner_with_warnings(p, df, ncp, lower_tail, log_p, warnings)
    })
}

/// Explicit-sink form of [`qnt_inner`].
pub fn qnt_inner_with_warnings(
    p: f64,
    df: f64,
    ncp: f64,
    lower_tail: bool,
    log_p: bool,
    warnings: &mut WarningSink,
) -> f64 {
    let accu: f64 = 1e-13;
    let eps: f64 = 1e-11; /* must be > accu */

    let mut ux: f64;
    let mut lx: f64;
    let mut pp: f64;

    // IEEE_754
    if isnan(p) || isnan(df) || isnan(ncp) {
        return p + df + ncp;
    }

    if df <= 0.0 {
        return ml_warn_return_nan();
    }

    if ncp == 0.0 && df >= 1.0 {
        return qt_inner_with_warnings(p, df, lower_tail, log_p, warnings);
    }

    // R_Q_P01_boundaries(p, ML_NEGINF, ML_POSINF);
    if log_p {
        if p > 0.0 {
            return ml_warn_return_nan();
        }
        if p == 0.0 {
            return if lower_tail { ML_POSINF } else { ML_NEGINF };
        }
        if p == ML_NEGINF {
            return if lower_tail { ML_NEGINF } else { ML_POSINF };
        }
    } else {
        if p < 0.0 || p > 1.0 {
            return ml_warn_return_nan();
        }
        if p == 0.0 {
            return if lower_tail { ML_NEGINF } else { ML_POSINF };
        }
        if p == 1.0 {
            return if lower_tail { ML_POSINF } else { ML_NEGINF };
        }
    }

    if !r_finite(df) {
        // df = Inf ==> limit N(ncp, 1). pnorm here returned ~0.999 instead of ~5.
        return super::normal::qnorm5_inner(p, ncp, 1.0, lower_tail, log_p);
    }

    let p = r_dt_qiv(p, lower_tail, log_p);

    /* Invert pnt(.) :
     * 1. finding an upper and lower bound */
    if p > 1.0 - DBL_EPSILON {
        return ML_POSINF;
    }
    pp = fmin2(1.0 - DBL_EPSILON, p * (1.0 + eps));
    ux = fmax2(1.0, ncp);
    while ux < DBL_MAX && pnt_inner_with_warnings(ux, df, ncp, true, false, warnings) < pp {
        ux *= 2.0;
    }
    pp = p * (1.0 - eps);
    lx = fmin2(-1.0, -ncp);
    while lx > -DBL_MAX && pnt_inner_with_warnings(lx, df, ncp, true, false, warnings) > pp {
        lx *= 2.0;
    }

    /* 2. interval (lx,ux)  halving : */
    loop {
        let nx = 0.5 * (lx + ux); // could be zero
        if pnt_inner_with_warnings(nx, df, ncp, true, false, warnings) > p {
            ux = nx;
        } else {
            lx = nx;
        }
        if !((ux - lx) > accu * fmax2(fabs(lx), fabs(ux))) {
            break;
        }
    }

    0.5 * (lx + ux)
}

// ---- rnt ----
// R generates noncentral t as:
//   (rnchisq(1, ncp^2) + norm_rand(rng, )) / sqrt(rchisq(rng, ms, df) / df)

#[must_use]
pub fn rnt_inner(
    rng: &mut (impl crate::rng::RandomSource + ?Sized),
    ms: &mut crate::state::MathState,
    df: f64,
    ncp: f64,
) -> f64 {
    if isnan(df) || isnan(ncp) || df <= 0.0 {
        return ml_warn_return_nan();
    }
    // R's implementation:
    // rnt = (rnchisq(1, ncp^2) + norm_rand(rng, )) / sqrt(rchisq(rng, ms, df) / df)
    let num = rnchisq_inner(rng, ms, 1.0, ncp * ncp) + norm_rand(rng);
    num / sqrt(rchisq_inner(rng, ms, df) / df)
}

// ---- FFI shims ----

#[must_use]
pub fn dnt(x: c_double, df: c_double, ncp: c_double, give_log: c_int) -> c_double {
    dnt_inner(x, df, ncp, give_log != 0)
}

pub fn Rf_pnt(
    t: c_double,
    df: c_double,
    ncp: c_double,
    lower_tail: c_int,
    log_p: c_int,
) -> c_double {
    pnt_inner(t, df, ncp, lower_tail != 0, log_p != 0)
}

pub fn pnt(t: c_double, df: c_double, ncp: c_double, lower_tail: c_int, log_p: c_int) -> c_double {
    pnt_inner(t, df, ncp, lower_tail != 0, log_p != 0)
}

pub fn Rf_qnt(
    p: c_double,
    df: c_double,
    ncp: c_double,
    lower_tail: c_int,
    log_p: c_int,
) -> c_double {
    qnt_inner(p, df, ncp, lower_tail != 0, log_p != 0)
}

pub fn qnt(p: c_double, df: c_double, ncp: c_double, lower_tail: c_int, log_p: c_int) -> c_double {
    qnt_inner(p, df, ncp, lower_tail != 0, log_p != 0)
}

#[must_use]
pub fn rnt(
    rng: &mut (impl crate::rng::RandomSource + ?Sized),
    ms: &mut crate::state::MathState,
    df: c_double,
    ncp: c_double,
) -> c_double {
    rnt_inner(rng, ms, df, ncp)
}

#[cfg(test)]
mod noncentral_log_endpoint_tests {
    #[test]
    fn noncentral_log_endpoints_match_probability_scale() {
        let kernels: [fn(f64, bool, bool) -> f64; 4] = [
            |p, lower, log| super::qnt_inner(p, 1.0, 1.0, lower, log),
            |p, lower, log| crate::dist::nbeta::qnbeta_inner(p, 1.0, 2.0, 1.0, lower, log),
            |p, lower, log| crate::dist::nchisq::qnchisq_inner(p, 1.0, 1.0, lower, log),
            |p, lower, log| crate::dist::nf_dist::qnf_inner(p, 1.0, 2.0, 1.0, lower, log),
        ];
        for kernel in kernels {
            for lower in [true, false] {
                assert_eq!(
                    kernel(f64::NEG_INFINITY, lower, true),
                    kernel(0.0, lower, false)
                );
                assert_eq!(kernel(0.0, lower, true), kernel(1.0, lower, false));
            }
        }
    }
}

#[cfg(test)]
mod warning_tests {
    use super::*;
    use crate::error::WarningSink;

    #[test]
    fn noncentral_t_left_tail_matches_pinned_gnu() {
        // R 4.7.0 r90451 on arm64: qt(p, df=2, ncp=1). Compare the
        // probabilities at the roots too, since the CDF is stepwise here.
        for (p, quantile, cdf) in [
            (1e-12, -294092.89639956411, 9.999778782798785e-13),
            (1e-11, -87364.199468033155, 1.000000082740371e-11),
            (1e-10, -27465.821247929402, 9.9999897251734637e-11),
            (1e-9, -8680.4088925373871, 1.000000082740371e-9),
            (1e-8, -2744.8268818398574, 1.0000000050247593e-8),
            (1e-6, -274.47932330756976, 9.9999999991773336e-7),
        ] {
            let x = qnt_inner(p, 2.0, 1.0, true, false);
            assert_eq!(x, quantile, "p={p}");
            assert_eq!(pnt_inner(x, 2.0, 1.0, true, false), cdf);
        }
    }

    #[test]
    fn normal_limit_matches_pinned_gnu_neighbors() {
        let mut warnings = WarningSink::new();
        for (t, df, ncp, expected) in [
            (1.0, 10.0, 2.0, 0.15851505953749501),
            (-2.0, 5.0, 1.0, 0.0058964622900392616),
            (40.0, 10.0, 38.5, 0.52215206434178218),
        ] {
            let actual = pnt_inner_with_warnings(t, df, ncp, true, false, &mut warnings);
            assert!(
                (actual - expected).abs() < 1e-12,
                "{t}, {df}, {ncp}: {actual}"
            );
        }
        assert!(warnings.drain().is_empty());
    }

    // Pinned GNU with a two-iteration limit; the normal GNU kernel was
    // instrumented to confirm this input reaches the second-iteration exit.
    #[test]
    fn two_iteration_boundary_matches_pinned_gnu() {
        let mut warnings = WarningSink::new();
        let result = pnt_with_limit::<2>(
            2022.5067499243628,
            3015.4821127636951,
            0.0025750311311942531,
            true,
            false,
            &mut warnings,
        );
        assert!((result - 0.99999999999999989).abs() < 1e-14);
        assert_eq!(
            warnings.drain(),
            ["full precision may not have been achieved in 'pnt{final}'\n"]
        );
    }

    // Pinned GNU pnt.c with only itrmax changed to one supplies this oracle.
    #[test]
    fn bounded_exhaustion_matches_pinned_gnu_warning() {
        let mut warnings = WarningSink::new();
        let value = pnt_with_limit::<1>(1.0, 10.0, 2.0, true, false, &mut warnings);
        assert!((value - 0.14907506573616536).abs() < 1e-14, "{value}");
        assert_eq!(warnings.drain(), ["convergence failed in 'pnt'\n"]);
        assert!(
            (pnt_with_limit::<1>(0.0, 10.0, 2.0, true, false, &mut warnings)
                - 0.022750131948179212)
                .abs()
                < 1e-14
        );
        assert!(warnings.drain().is_empty());
    }
}
