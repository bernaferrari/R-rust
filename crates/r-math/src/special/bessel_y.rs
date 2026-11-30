// Ported from R's nmath/bessel_y.c
//
// Original by W. J. Cody, Applied Mathematics Division,
// Argonne National Laboratory, Argonne, IL 60439.
//
// From http://www.netlib.org/specfun/rybesl
//   Fortran translated by f2c, Martin Maechler, ETH Zurich
//
// Computes Bessel functions of the second kind, Y_nu(x),
// for non-negative argument x and non-negative order nu.

use crate::constants::*;
use crate::diagnostics::{General, Text};
use crate::error::*;
use crate::special::bessel_j::{bessel_j_ex_with_warnings, bessel_j_with_warnings};
#[cfg(test)]
use crate::special::bessel_j::bessel_j_ex;
use crate::special::cospi::{cospi, sinpi};
use core::fmt::Write;
use libm::*;

// =====================================================================
// Constants from bessel.h
// =====================================================================

/// `M_bessel_y_max_alpha` from Rmath.h. Y stays at the old shared JY cap.
pub const MAX_ALPHA_Y: f64 = 1e7;

fn warn_order_cap(alpha: f64, warnings: &mut WarningSink) {
    let mut message = Text::<128>::new();
    write!(
        &mut message,
        "besselY(x, nu): nu={} too large for bessel_y() algorithm",
        General(alpha)
    )
    .expect("bounded Bessel Y cap diagnostic");
    ml_warn_message_to(message.text(), warnings);
}

fn warn_incomplete(x: f64, fraction: f64, count: i32, ncalc: i32, warnings: &mut WarningSink) {
    let mut message = Text::<256>::new();
    if ncalc < -1 {
        writeln!(
            &mut message,
            "bessel_y({}): ncalc (={ncalc}) != nb (={count}); alpha={}. Arg. out of range?",
            General(x),
            General(fraction)
        )
    } else {
        writeln!(
            &mut message,
            "bessel_y({},nu={}): precision lost in result",
            General(x),
            General(fraction + f64::from(count) - 1.0)
        )
    }
    .expect("bounded Bessel Y diagnostic");
    ml_warn_message_to(message.text(), warnings);
}

const XLRG_BESS_Y: f64 = 1e8;
const THRESH_BESS_Y: f64 = 16.0;
const M_EPS_SINC: f64 = 2.149119e-8;

const DBL_EPSILON: f64 = 2.220446049250313e-16;
const DBL_MAX: f64 = 1.7976931348623157e+308;
const DBL_MIN: f64 = 2.2250738585072014e-308;

const M_PI: f64 = 3.14159265358979323846264338327950288;
const M_SQRT_2DPI: f64 = 0.79788456080286535587989211986876; // sqrt(2/pi)
const M_1_PI: f64 = 0.31830988618379067153776752674503; // 1/pi
const M_PI_2: f64 = 1.57079632679489661923132169163975; // pi/2

/// min0(x, y) from C code: min of two ints, treating negative as 0.
#[inline]
fn min0(x: i32, y: i32) -> i32 {
    let a = if x < 0 { 0 } else { x };
    let b = if y < 0 { 0 } else { y };
    if a <= b { a } else { b }
}

// =====================================================================
// Internal Y_bessel
// =====================================================================

/// Calculates Bessel functions Y_{n+alpha}(x) for non-negative argument x,
/// and non-negative order n+alpha, n = 0, 1, ..., nb-1.
///
/// # Parameters
/// - `x`: Non-negative argument
/// - `alpha`: Fractional part of order, 0 <= ALPHA < 1
/// - `nb`: Number of functions to calculate, nb >= 1
/// - `by`: Output vector (0-indexed), length nb
///
/// # Returns
/// `ncalc`: Number of orders successfully calculated
fn y_bessel(x: f64, alpha: f64, nb: i32, by: &mut [f64]) -> i32 {
    // ----------------------------------------------------------------------
    //  Mathematical constants
    //    FIVPI = 5*PI
    //    PIM5 = 5*PI - 15
    // ----------------------------------------------------------------------
    let fivpi: f64 = 15.707963267948966192;
    let pim5: f64 = 0.70796326794896619231;

    // ---------------------------------------------------------------
    //  Coefficients for Chebyshev polynomial expansion of
    //  1/gamma(1-x), abs(x) <= .5
    // ---------------------------------------------------------------
    let ch: [f64; 21] = [
        -6.7735241822398840964e-24,
        -6.1455180116049879894e-23,
        2.9017595056104745456e-21,
        1.3639417919073099464e-19,
        2.3826220476859635824e-18,
        -9.0642907957550702534e-18,
        -1.4943667065169001769e-15,
        -3.3919078305362211264e-14,
        -1.7023776642512729175e-13,
        9.1609750938768647911e-12,
        2.4230957900482704055e-10,
        1.7451364971382984243e-9,
        -3.3126119768180852711e-8,
        -8.6592079961391259661e-7,
        -4.9717367041957398581e-6,
        7.6309597585908126618e-5,
        0.0012719271366545622927,
        0.0017063050710955562222,
        -0.07685284084478667369,
        -0.28387654227602353814,
        0.92187029365045265648,
    ];

    // Local variables
    let mut i: i32;
    let mut k: i32;
    let mut na: i32;

    let mut alfa: f64;
    let mut div: f64;
    let ddiv: f64;
    let mut even: f64;
    let gamma: f64;
    let mut term: f64;
    let mut cosmu: f64;
    let mut sinmu: f64;
    let mut b: f64;
    let mut c: f64;
    let mut d: f64;
    let mut e: f64;
    let mut f: f64;
    let mut g: f64;
    let mut h: f64;
    let mut p: f64;
    let mut q: f64;
    let mut r: f64;
    let mut s: f64;
    let mut d1: f64;
    let mut d2: f64;
    let mut q0: f64;
    let pa: f64;
    let pa1: f64;
    let qa: f64;
    let qa1: f64;
    let mut en: f64;
    let mut en1: f64;
    let mut nu: f64;
    let mut ya: f64;
    let mut ya1: f64;
    let twobyx: f64;
    let den: f64;
    let mut odd: f64;
    let mut aye: f64;
    let mut dmu: f64;
    let mut x2: f64;
    let xna: f64;

    en1 = 0.0; /* -Wall */
    ya = 0.0;
    ya1 = 0.0;

    let ex: f64 = x;
    nu = alpha;
    if nb > 0 && (0.0..1.0).contains(&nu) {
        if ex < DBL_MIN || ex > XLRG_BESS_Y {
            /* Warning is not really appropriate, give
             * proper limit:
             * ML_WARNING(ME_RANGE, "Y_bessel"); */
            let ncalc = nb;
            if ex > XLRG_BESS_Y {
                by[0] = 0.0; /* was ML_POSINF */
            } else if ex < DBL_MIN {
                by[0] = ML_NEGINF;
            }
            for ii in 0..(nb as usize) {
                by[ii] = by[0];
            }
            return ncalc;
        }
        xna = trunc(nu + 0.5);
        na = xna as i32;
        if na == 1 {
            /* <==>  .5 <= *alpha < 1  <==>  -5. <= nu < 0 */
            nu -= xna;
        }
        if nu == -0.5 {
            p = M_SQRT_2DPI / sqrt(ex);
            ya = p * sin(ex);
            ya1 = -p * cos(ex);
        } else if ex < 3.0 {
            /* -------------------------------------------------------------
            Use Temme's scheme for small X
            ------------------------------------------------------------- */
            b = ex * 0.5;
            d = -log(b);
            f = nu * d;
            e = pow(b, -nu);
            if fabs(nu) < M_EPS_SINC {
                c = M_1_PI;
            } else {
                c = nu / sinpi(nu);
            }

            /* ------------------------------------------------------------
            Computation of sinh(f)/f
            ------------------------------------------------------------ */
            if fabs(f) < 1.0 {
                x2 = f * f;
                en = 19.0;
                s = 1.0;
                i = 1;
                while i <= 9 {
                    s = s * x2 / en / (en - 1.0) + 1.0;
                    en -= 2.0;
                    i += 1;
                }
            } else {
                s = (e - 1.0 / e) * 0.5 / f;
            }
            /* --------------------------------------------------------
            Computation of 1/gamma(1-a) using Chebyshev polynomials */
            x2 = nu * nu * 8.0;
            aye = ch[0];
            even = 0.0;
            alfa = ch[1];
            odd = 0.0;
            i = 3;
            while i <= 19 {
                even = -(aye + aye + even);
                aye = -even * x2 - aye + ch[(i - 1) as usize];
                odd = -(alfa + alfa + odd);
                alfa = -odd * x2 - alfa + ch[i as usize];
                i += 2;
            }
            even = (even * 0.5 + aye) * x2 - aye + ch[20];
            odd = (odd + alfa) * 2.0;
            gamma = odd * nu + even;
            /* End of computation of 1/gamma(1-a)
            ----------------------------------------------------------- */
            g = e * gamma;
            e = (e + 1.0 / e) * 0.5;
            f = 2.0 * c * (odd * e + even * s * d);
            e = nu * nu;
            p = g * c;
            q = M_1_PI / g;
            c = nu * M_PI_2;
            if fabs(c) < M_EPS_SINC {
                r = 1.0;
            } else {
                r = sinpi(nu / 2.0) / c;
            }

            r = M_PI * c * r * r;
            c = 1.0;
            d = -b * b;
            h = 0.0;
            ya = f + r * q;
            ya1 = p;
            en = 1.0;

            loop {
                if fabs(g / (1.0 + fabs(ya))) + fabs(h / (1.0 + fabs(ya1))) <= DBL_EPSILON {
                    break;
                }
                f = (f * en + p + q) / (en * en - e);
                c *= d / en;
                p /= en - nu;
                q /= en + nu;
                g = c * (f + r * q);
                h = c * p - en * g;
                ya += g;
                ya1 += h;
                en += 1.0;
            }
            ya = -ya;
            ya1 = -ya1 / b;
        } else if ex < THRESH_BESS_Y {
            /* --------------------------------------------------------------
            Use Temme's scheme for moderate X :  3 <= x < 16
            -------------------------------------------------------------- */
            c = (0.5 - nu) * (0.5 + nu);
            b = ex + ex;
            e = ex * M_1_PI * cospi(nu) / DBL_EPSILON;
            e *= e;
            p = 1.0;
            q = -ex;
            r = 1.0 + ex * ex;
            s = r;
            en = 2.0;
            loop {
                if !(r * en * en < e) {
                    break;
                }
                en1 = en + 1.0;
                d = (en - 1.0 + c / en) / s;
                p = (en + en - p * d) / en1;
                q = (-b + q * d) / en1;
                s = p * p + q * q;
                r *= s;
                en = en1;
            }
            f = p / s;
            p = f;
            g = -q / s;
            q = g;
            // L220:
            loop {
                en -= 1.0;
                if !(en > 0.0) {
                    break;
                }
                r = en1 * (2.0 - p) - 2.0;
                s = b + en1 * q;
                d = (en - 1.0 + c / en) / (r * r + s * s);
                p = d * r;
                q = d * s;
                e = f + 1.0;
                f = p * e - g * q;
                g = q * e + p * g;
                en1 = en;
            }
            f = 1.0 + f;
            d = f * f + g * g;
            pa = f / d;
            qa = -g / d;
            d = nu + 0.5 - p;
            q += ex;
            pa1 = (pa * q - qa * d) / ex;
            qa1 = (qa * q + pa * d) / ex;
            b = ex - M_PI_2 * (nu + 0.5);
            c = cos(b);
            s = sin(b);
            d = M_SQRT_2DPI / sqrt(ex);
            ya = d * (pa * s + qa * c);
            ya1 = d * (qa1 * s - pa1 * c);
        } else {
            /* x > thresh_BESS_Y
            ----------------------------------------------------------
            Use Campbell's asymptotic scheme.
            ---------------------------------------------------------- */
            na = 0;
            d1 = trunc(ex / fivpi);
            i = d1 as i32;
            dmu = ex - 15.0 * d1 - d1 * pim5 - (alpha + 0.5) * M_PI_2;
            if i - ((i / 2) << 1) == 0 {
                cosmu = cos(dmu);
                sinmu = sin(dmu);
            } else {
                cosmu = -cos(dmu);
                sinmu = -sin(dmu);
            }
            ddiv = 8.0 * ex;
            dmu = alpha;
            den = sqrt(ex);
            k = 1;
            while k <= 2 {
                p = cosmu;
                cosmu = sinmu;
                sinmu = -p;
                d1 = (2.0 * dmu - 1.0) * (2.0 * dmu + 1.0);
                d2 = 0.0;
                div = ddiv;
                p = 0.0;
                q = 0.0;
                q0 = d1 / div;
                term = q0;
                i = 2;
                while i <= 20 {
                    d2 += 8.0;
                    d1 -= d2;
                    div += ddiv;
                    term = -term * d1 / div;
                    p += term;
                    d2 += 8.0;
                    d1 -= d2;
                    div += ddiv;
                    term *= d1 / div;
                    q += term;
                    if fabs(term) <= DBL_EPSILON {
                        break;
                    }
                    i += 1;
                }
                p += 1.0;
                q += q0;
                if k == 1 {
                    ya = M_SQRT_2DPI * (p * cosmu - q * sinmu) / den;
                } else {
                    ya1 = M_SQRT_2DPI * (p * cosmu - q * sinmu) / den;
                }
                dmu += 1.0;
                k += 1;
            }
        }
        if na == 1 {
            h = 2.0 * (nu + 1.0) / ex;
            if h > 1.0 && fabs(ya1) > DBL_MAX / h {
                h = 0.0;
                ya = 0.0;
            }
            h = h * ya1 - ya;
            ya = ya1;
            ya1 = h;
        }

        /* ---------------------------------------------------------------
        Now have first one or two Y's
        --------------------------------------------------------------- */
        by[0] = ya;
        let mut ncalc = 1;
        if nb > 1 {
            by[1] = ya1;
            if ya1 != 0.0 {
                aye = 1.0 + alpha;
                twobyx = 2.0 / ex;
                ncalc = 2;
                i = 2;
                while i < nb {
                    if twobyx < 1.0 {
                        if fabs(by[(i - 1) as usize]) * twobyx >= DBL_MAX / aye {
                            // goto L450
                            break;
                        }
                    } else {
                        if fabs(by[(i - 1) as usize]) >= DBL_MAX / aye / twobyx {
                            // goto L450
                            break;
                        }
                    }
                    by[i as usize] = twobyx * aye * by[(i - 1) as usize] - by[(i - 2) as usize];
                    aye += 1.0;
                    ncalc += 1;
                    i += 1;
                }
            }
        }
        // L450:
        // a slice-fill here would panic when ncalc >= nb where the indexed
        // range simply iterates zero times, so the indexed loop is the
        // faithful form
        #[allow(clippy::needless_range_loop)]
        for ii in (ncalc as usize)..(nb as usize) {
            by[ii] = ML_NEGINF; /* was 0 */
        }

        return ncalc;
    }

    // Error return -- X, NB, or ALPHA = nu is out of range
    by[0] = 0.0;
    min0(nb, 0) - 1
}

// =====================================================================
// Public API
// =====================================================================

/// Bessel function of the second kind, Y_nu(x).
///
/// Ported from R's bessel_y() in bessel_y.c.
///
/// # Arguments
/// * `x` - Non-negative argument
/// * `alpha` - Order (may be negative)
///
/// # Returns
/// Y_alpha(x)
pub fn bessel_y(x: f64, alpha: f64) -> f64 {
    with_stderr_warnings(|warnings| bessel_y_with_warnings(x, alpha, warnings))
}

/// Explicit-sink form of [`bessel_y`].
pub fn bessel_y_with_warnings(x: f64, alpha: f64, warnings: &mut WarningSink) -> f64 {
    /* NaNs propagated correctly */
    if isnan(x) || isnan(alpha) {
        return x + alpha;
    }
    if x < 0.0 {
        ml_warning_to(ME_RANGE, "bessel_y", warnings);
        return ML_NAN;
    }
    let na = floor(alpha);
    if alpha < 0.0 {
        /* Using Abramowitz & Stegun  9.1.2
         * this may not be quite optimal (CPU and accuracy wise) */
        let part1: f64 = if alpha - na == 0.5 {
            0.0
        } else {
            bessel_y_with_warnings(x, -alpha, warnings) * cospi(alpha)
        };
        let part2: f64 = if alpha == na {
            0.0
        } else {
            bessel_j_with_warnings(x, -alpha, warnings) * sinpi(alpha)
        };
        return part1 - part2;
    } else if alpha > MAX_ALPHA_Y {
        warn_order_cap(alpha, warnings);
        return ML_NAN;
    }
    let nb = 1 + (na as i32); /* nb-1 <= alpha < nb */
    let alpha_mod = alpha - ((nb - 1) as f64);
    let mut by = vec![0.0; nb as usize];
    let ncalc = y_bessel(x, alpha_mod, nb, &mut by);
    if ncalc == -1 {
        return ML_POSINF;
    }
    if ncalc != nb {
        warn_incomplete(x, alpha_mod, nb, ncalc, warnings);
    }
    by[(nb - 1) as usize]
}

/// C FFI wrapper for bessel_y
pub fn bessel_y_c(x: f64, alpha: f64) -> f64 {
    bessel_y(x, alpha)
}

// =====================================================================
// bessel_y_ex: version accepting a pre-allocated work array
// =====================================================================

/// Modified version of bessel_y(), accepting a work array instead of allocating one.
///
/// # Arguments
/// * `x` - Non-negative argument
/// * `alpha` - Order (may be negative)
/// * `by` - Work array (must be large enough), exclusively borrowed through warning callbacks.
///
/// # Returns
/// Y_alpha(x)
pub fn bessel_y_ex(x: f64, alpha: f64, by: &mut [f64]) -> f64 {
    with_stderr_warnings(|warnings| bessel_y_ex_with_warnings(x, alpha, by, warnings))
}

/// Explicit-sink form of [`bessel_y_ex`].
pub fn bessel_y_ex_with_warnings(x: f64, alpha: f64, by: &mut [f64], warnings: &mut WarningSink) -> f64 {
    /* NaNs propagated correctly */
    if isnan(x) || isnan(alpha) {
        return x + alpha;
    }
    if x < 0.0 {
        ml_warning_to(ME_RANGE, "bessel_y", warnings);
        return ML_NAN;
    }
    let na = floor(alpha);
    if alpha < 0.0 {
        /* Using Abramowitz & Stegun  9.1.2
         * this may not be quite optimal (CPU and accuracy wise) */
        let part1: f64 = if alpha - na == 0.5 {
            0.0
        } else {
            bessel_y_ex_with_warnings(x, -alpha, by, warnings) * cospi(alpha)
        };
        let part2: f64 = if alpha == na {
            0.0
        } else {
            bessel_j_ex_with_warnings(x, -alpha, by, warnings) * sinpi(alpha)
        };
        return part1 - part2;
    } else if alpha > MAX_ALPHA_Y {
        warn_order_cap(alpha, warnings);
        return ML_NAN;
    }
    let nb = 1 + (na as i32); /* nb-1 <= alpha < nb */
    let alpha_mod = alpha - ((nb - 1) as f64);
    let ncalc = y_bessel(x, alpha_mod, nb, by);
    if ncalc == -1 {
        return ML_POSINF;
    }
    if ncalc != nb {
        warn_incomplete(x, alpha_mod, nb, ncalc, warnings);
    }
    by[(nb - 1) as usize]
}

/// Positive-order work-array calculation with diagnostic metadata and no
/// allocation or warning callback. Invalid shapes/arguments are rejected.
#[derive(Clone, Copy, Debug)]
pub struct BesselYCalculation {
    pub value: f64,
    pub ncalc: i32,
    pub count: i32,
    pub fraction: f64,
}
pub fn bessel_y_positive_status(
    x: f64,
    order: f64,
    work: &mut [f64],
) -> Option<BesselYCalculation> {
    if x.is_nan() || x < 0.0 || !order.is_finite() || order < 0.0 || order > MAX_ALPHA_Y {
        return None;
    }
    let count = (floor(order) as i32).checked_add(1)?;
    if work.len() < count as usize {
        return None;
    }
    let fraction = order - f64::from(count - 1);
    let ncalc = y_bessel(x, fraction, count, work);
    let value = if ncalc == -1 {
        ML_POSINF
    } else {
        work[count as usize - 1]
    };
    Some(BesselYCalculation {
        value,
        ncalc,
        count,
        fraction,
    })
}

#[cfg(test)]
mod shared_warning_tests {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
        static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    fn record(message: &str) {
        WARNINGS.with(|warnings| warnings.borrow_mut().push(message.to_owned()));
        let mut other = [0.0];
        assert_eq!(bessel_j_ex(0.0, 0.0, &mut other), 1.0);
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            crate::error::set_warning_hook(None);
        }
    }
    #[test]
    fn shared_y_gnu_warnings_and_independent_reentry() {
        WARNINGS.with(|warnings| warnings.borrow_mut().clear());
        crate::error::set_warning_hook(Some(record));
        let _reset = Reset;
        assert_eq!(bessel_y(1.0, 500.25), f64::NEG_INFINITY);
        assert_eq!(bessel_y_ex(1.0, 500.25, &mut [0.0; 501]), f64::NEG_INFINITY);
        assert!(bessel_y(1.0, 10_000_001.0).is_nan());
        assert!(bessel_y_ex(1.0, 10_000_001.0, &mut [0.0]).is_nan());
        assert!(bessel_y(1.0, f64::INFINITY).is_nan());
        WARNINGS.with(|warnings| {
            assert_eq!(
                &*warnings.borrow(),
                &[
                    "bessel_y(1,nu=500.25): precision lost in result\n",
                    "bessel_y(1,nu=500.25): precision lost in result\n",
                    "besselY(x, nu): nu=1e+07 too large for bessel_y() algorithm",
                    "besselY(x, nu): nu=1e+07 too large for bessel_y() algorithm",
                    "besselY(x, nu): nu=inf too large for bessel_y() algorithm",
                ]
            )
        });
    }
}

#[cfg(test)]
mod workspace_parity_tests {
    use super::*;
    #[test]
    fn bessely_workspace_matches_scalar_reflection_and_overflow() {
        for x in [0.0, 1.0, 10.0] {
            for order in [
                -500.5_f64, -2.0, -1.5, -0.5, 0.0, 1.0, 2.0, 30.0, 100.0, 500.0,
            ] {
                let mut work = vec![0.0; order.abs() as usize + 1];
                let expected = bessel_y(x, order);
                let actual = bessel_y_ex(x, order, &mut work);
                assert!(
                    expected.to_bits() == actual.to_bits()
                        || (expected.is_nan() && actual.is_nan()),
                    "x={x},nu={order},scalar={expected},workspace={actual}"
                );
            }
        }
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    #[test]
    fn positive_status_preserves_values_and_rejects_invalid_shapes() {
        for x in [-0.0, 0.0, 1e-300, 1.0, 12.3456789, 1e8, f64::INFINITY] {
            for order in [-0.0_f64, 0.5, 1.0, 500.25] {
                let mut old = vec![0.0; order as usize + 1];
                let expected = bessel_y_ex(x, order, &mut old);
                let mut work = vec![0.0; order as usize + 1];
                let actual = bessel_y_positive_status(x, order, &mut work).unwrap();
                assert_eq!(actual.value.to_bits(), expected.to_bits());
            }
        }
        for (x, order) in [
            (f64::NAN, 0.0),
            (-1.0, 0.0),
            (1.0, -1.0),
            (1.0, f64::NAN),
            (1.0, f64::INFINITY),
        ] {
            assert!(bessel_y_positive_status(x, order, &mut [0.0]).is_none());
        }
        assert!(bessel_y_positive_status(1.0, 1.0, &mut [0.0]).is_none());
        let status = bessel_y_positive_status(1.0, 500.0, &mut [0.0; 501]).unwrap();
        assert!(status.ncalc >= 0 && status.ncalc < status.count);
    }
}
