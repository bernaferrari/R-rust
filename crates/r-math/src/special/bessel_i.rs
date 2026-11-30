// Ported from R's nmath/bessel_i.c
//
// From http://www.netlib.org/specfun/ribesl Fortran translated by f2c,
//   Martin Maechler, ETH Zurich
//
// Computes modified Bessel functions of the first kind,
// I_nu(x), for non-negative argument x and non-negative order nu,
// with or without exponential scaling.

use crate::constants::*;
use crate::diagnostics::{General, Text};
use crate::error::*;
use crate::special::bessel::BesselWorkspace;
use crate::special::bessel_k::{bessel_k_ex_with_warnings, bessel_k_with_warnings};
use crate::special::cospi::sinpi;
use crate::special::gamma::gammafn;
use crate::special::mlutils::R_pow_di;
use crate::utils::*;
use core::fmt::Write;
use libm::*;

// =====================================================================
// Constants from bessel.h
// =====================================================================

const NSIG_BESS: f64 = 16.0;
const ENSIG_BESS: f64 = 1e16;
const RTNSIG_BESS: f64 = 1e-4;
const ENMTEN_BESS: f64 = 8.9e-308;
const ENTEN_BESS: f64 = 1e308;
const EXPARG_BESS: f64 = 709.0;
const XLRG_BESS_IJ: f64 = 1e5;
/// `M_bessel_ik_max_alpha` from Rmath.h. Orders above this must not allocate.
pub const MAX_ALPHA_I: f64 = 1e9;

fn warn_incomplete(x: f64, fraction: f64, count: i32, ncalc: i32, warnings: &mut WarningSink) {
    let mut message = Text::<256>::new();
    if ncalc < 0 {
        writeln!(
            &mut message,
            "bessel_i({}): ncalc (={ncalc}) != nb (={count}); alpha={}. Arg. out of range?",
            General(x),
            General(fraction)
        )
    } else {
        writeln!(
            &mut message,
            "bessel_i({},nu={}): precision lost in result",
            General(x),
            General(fraction + f64::from(count) - 1.0)
        )
    }
    .expect("bounded Bessel I diagnostic");
    ml_warn_message_to(message.text(), warnings);
}

/// Minimum of two ints
#[inline(always)]
fn min0(x: i32, y: i32) -> i32 {
    if x <= y { x } else { y }
}

// =====================================================================
// Internal I_bessel
// =====================================================================

/// Calculates modified Bessel functions I_{n+alpha} (x) for non-negative
/// argument x, and non-negative order n+alpha.
///
/// # Parameters
/// - `x`: Non-negative argument
/// - `alpha`: Fractional part of order, 0 <= ALPHA < 1
/// - `nb`: Number of functions to calculate, nb >= 1
/// - `ize`: 1 = unscaled, 2 = exponentially scaled (I*EXP(-X))
/// - `bi`: Output vector (0-indexed in Rust), length nb
///
/// # Returns
/// - `ncalc`: Number of orders successfully calculated
#[allow(clippy::mut_range_bound)] // Fortran range-bound reuse: nstart is intentionally reassigned as scratch state for the overflow-rescale restart, exactly as the netlib original mutates it — the range itself was evaluated once at loop entry.
fn i_bessel<W: BesselWorkspace + ?Sized>(x: f64, alpha: f64, nb: i32, ize: i32, bi: &mut W) -> i32 {
    let const_ = 1.585;

    let nu: f64 = alpha;
    let twonu: f64 = ldexp(nu, 1); // = 2 * nu

    // Check for X, NB, or IZE out of range
    if nb > 0 && x >= 0.0 && (0.0..1.0).contains(&nu) && (1..=2).contains(&ize) {
        let mut ncalc = nb;

        if ize == 1 && x > EXPARG_BESS {
            // x > 709
            for k in 0..(nb as usize) {
                bi[k] = ML_POSINF;
            }
            return ncalc;
        }
        if ize == 2 && x > XLRG_BESS_IJ {
            for k in 0..(nb as usize) {
                bi[k] = 0.0;
            }
            return ncalc;
        }

        let intx = x as i32;

        if x >= RTNSIG_BESS {
            // "non-small" x (>= 1e-4)
            // Initialize the forward sweep, the P-sequence of Olver
            let nbmx = nb - intx;
            let mut n: i32 = intx + 1;
            let mut en: f64 = ((n + n) as f64) + twonu;
            let mut plast: f64 = 1.0;
            let mut p: f64 = en / x;

            // Calculate general significance test
            let mut test: f64 = ENSIG_BESS + ENSIG_BESS;
            if (intx << 1) > (NSIG_BESS as i32) * 5 {
                test = sqrt(test * p);
            } else {
                test /= R_pow_di(const_, intx);
            }

            let mut nstart: i32;
            let mut psave: f64;
            let mut psavel: f64;
            let mut overflow_occurred = false;

            if nbmx >= 3 {
                // Calculate P-sequence until N = NB-1
                // Check for possible overflow
                let tover = ENTEN_BESS / ENSIG_BESS;
                nstart = intx + 2;
                let nend = nb - 1;
                for k in nstart..=nend {
                    n = k;
                    en += 2.0;
                    let pold = plast;
                    plast = p;
                    p = en * plast / x + pold;
                    if p > tover {
                        // To avoid overflow, divide P-sequence by TOVER.
                        // Calculate P-sequence until ABS(P) > 1.
                        let tover2 = ENTEN_BESS;
                        p /= tover2;
                        plast /= tover2;
                        psave = p;
                        psavel = plast;
                        nstart = n + 1;
                        loop {
                            n += 1;
                            en += 2.0;
                            let pold2 = plast;
                            plast = p;
                            p = en * plast / x + pold2;
                            if !(p <= 1.0) {
                                break;
                            }
                        }

                        let bb = en / x;
                        // Calculate backward test, and find NCALC,
                        // the highest N such that the test is passed.
                        test = pold * plast / ENSIG_BESS;
                        test *= 0.5 - 0.5 / (bb * bb);
                        p = plast * tover2;
                        n -= 1;
                        en -= 2.0;
                        let nend2 = min0(nb, n);
                        let mut reached_l90 = false;
                        for l in nstart..=nend2 {
                            ncalc = l;
                            let pold3 = psavel;
                            psavel = psave;
                            psave = en * psavel / x + pold3;
                            if psave * psavel > test {
                                reached_l90 = true;
                                break;
                            }
                        }
                        if !reached_l90 {
                            ncalc = nend2 + 1;
                        }
                        ncalc -= 1;
                        overflow_occurred = true;
                        break;
                    }
                }

                if !overflow_occurred {
                    n = nend;
                    en = ((n + n) as f64) + twonu;
                    // Calculate special significance test for NBMX > 2.
                    test = fmax2(test, sqrt(plast * ENSIG_BESS) * sqrt(p + p));
                }
            }

            if !overflow_occurred {
                // Calculate P-sequence until significance test passed.
                loop {
                    n += 1;
                    en += 2.0;
                    let pold4 = plast;
                    plast = p;
                    p = en * plast / x + pold4;
                    if !(p < test) {
                        break;
                    }
                }
            }

            // L120:
            // Initialize the backward recursion and the normalization sum.
            n += 1;
            en += 2.0;
            let mut bb: f64 = 0.0;
            let mut aa: f64 = 1.0 / p;
            let mut em: f64 = (n - 1) as f64;
            let mut empal: f64 = em + nu;
            let mut emp2al: f64 = em - 1.0 + twonu;
            let mut sum: f64 = aa * empal * emp2al / em;
            let mut nend: i32 = n - nb;

            /* C control flow: `nb <= 1` => goto L230; `n == 1` after
            storing BI[NB-1] => goto L220; otherwise (and also when
            N < NB, which takes no goto) fall through to the
            difference-equation tail ahead of L220. */
            let mut goto_l220 = false;
            let mut goto_l230 = false;

            if nend < 0 {
                // N < NB, so store BI[N] and set higher orders to 0.
                bi[(n - 1) as usize] = aa;
                nend = -nend;
                for l in 1..=nend {
                    bi[(n + l - 1) as usize] = 0.0;
                }
            } else {
                if nend > 0 {
                    // Recur backward via difference equation,
                    // calculating (but not storing) BI[N], until N = NB.
                    for _l in 1..=nend {
                        n -= 1;
                        en -= 2.0;
                        let mut cc = bb;
                        bb = aa;
                        // Re-normalize to avoid overflow
                        if nend > 100 && aa > 1e200 {
                            // multiply by 2^-900 = 1.18e-271
                            cc = ldexp(cc, -900);
                            bb = ldexp(bb, -900);
                            sum = ldexp(sum, -900);
                        }
                        aa = en * bb / x + cc;
                        em -= 1.0;
                        emp2al -= 1.0;
                        if n == 1 {
                            break;
                        }
                        if n == 2 {
                            emp2al = 1.0;
                        }
                        empal -= 1.0;
                        sum = (sum + aa * empal) * emp2al / em;
                    }
                }
                // Store BI[NB]
                bi[(n - 1) as usize] = aa;
                if nb <= 1 {
                    sum = sum + sum + aa;
                    goto_l230 = true;
                } else {
                    // Calculate and Store BI[NB-1]
                    n -= 1;
                    en -= 2.0;
                    bi[(n - 1) as usize] = en * aa / x + bb;
                    if n == 1 {
                        goto_l220 = true;
                    } else {
                        em -= 1.0;
                        if n == 2 {
                            emp2al = 1.0;
                        } else {
                            emp2al -= 1.0;
                        }
                        empal -= 1.0;
                        sum = (sum + bi[(n - 1) as usize] * empal) * emp2al / em;
                    }
                }
            }

            if !goto_l220 && !goto_l230 {
                // Calculate via difference equation
                // and store BI[N], until N = 2.
                nend = n - 2;
                if nend > 0 {
                    for _l in 1..=nend {
                        n -= 1;
                        en -= 2.0;
                        bi[(n - 1) as usize] = en * bi[n as usize] / x + bi[(n + 1) as usize];
                        em -= 1.0;
                        if n == 2 {
                            emp2al = 1.0;
                        } else {
                            emp2al -= 1.0;
                        }
                        empal -= 1.0;
                        sum = (sum + bi[(n - 1) as usize] * empal) * emp2al / em;
                    }
                }
                // Calculate BI[1]
                bi[0] = 2.0 * empal * bi[1] / x + bi[2];
            }
            if !goto_l230 {
                // L220:
                sum = sum + sum + bi[0];
            }

            // L230:
            // Normalize. Divide all BI[N] by sum.
            if nu != 0.0 {
                sum *= gammafn(1.0 + nu) * pow(x * 0.5, -nu);
            }
            if ize == 1 {
                sum *= exp(-x);
            }
            let mut aa2 = ENMTEN_BESS;
            if sum > 1.0 {
                aa2 *= sum;
            }
            for i in 0..(nb as usize) {
                if bi[i] < aa2 {
                    bi[i] = 0.0;
                } else {
                    bi[i] /= sum;
                }
            }
            return ncalc;
        } else {
            // small x < 1e-4
            // Two-term ascending series for small X.
            let mut aa: f64 = 1.0;
            let mut empal: f64 = 1.0 + nu;
            let halfx: f64 = ldexp(x, -1); // = x / 2
            if nu != 0.0 {
                aa = pow(halfx, nu) / gammafn(empal);
            }
            if ize == 2 {
                aa *= exp(-x);
            }
            let bb = halfx * halfx;
            bi[0] = aa + aa * bb / empal;
            if x != 0.0 && bi[0] == 0.0 {
                ncalc = 0;
            }
            if nb > 1 {
                if x == 0.0 {
                    for i in 1..(nb as usize) {
                        bi[i] = 0.0;
                    }
                } else {
                    // Calculate higher-order functions.
                    let cc = halfx;
                    let mut tover = (ENMTEN_BESS + ENMTEN_BESS) / x;
                    if bb != 0.0 {
                        tover = ENMTEN_BESS / bb;
                    }
                    for i in 1..(nb as usize) {
                        aa /= empal;
                        empal += 1.0;
                        aa *= cc;
                        if aa <= tover * empal {
                            aa = 0.0;
                        }
                        bi[i] = aa + aa * bb / empal;
                        // GNU's loop index n is one-based; `i` addresses the
                        // same element in this zero-based slice.
                        if bi[i] == 0.0 && ncalc > (i as i32 + 1) {
                            ncalc = i as i32;
                        }
                    }
                }
            }
        }
        return ncalc;
    }

    // GNU leaves the initialized caller workspace untouched on invalid input.
    min0(nb, 0) - 1
}

// =====================================================================
// Public API
// =====================================================================

/// Modified Bessel function of the first kind, I_nu(x).
///
/// Ported from R's bessel_i() in bessel_i.c.
///
/// # Arguments
/// * `x` - Non-negative argument
/// * `alpha` - Order (may be negative)
/// * `expo` - 1.0 for unscaled, 2.0 for exponentially scaled (I*EXP(-X))
///
/// # Returns
/// I_alpha(x) or exp(-x)*I_alpha(x) depending on expo
pub fn bessel_i(x: f64, alpha: f64, expo: f64) -> f64 {
    with_stderr_warnings(|warnings| bessel_i_with_warnings(x, alpha, expo, warnings))
}

/// Explicit-sink form of [`bessel_i`].
pub fn bessel_i_with_warnings(x: f64, alpha: f64, expo: f64, warnings: &mut WarningSink) -> f64 {
    // NaNs propagated correctly
    if isnan(x) || isnan(alpha) {
        return x + alpha;
    }
    if x < 0.0 {
        ml_warning_to(ME_RANGE, "bessel_i", warnings);
        return ML_NAN;
    }

    let ize = expo as i32;
    let na = floor(alpha);
    if alpha < 0.0 {
        // Using Abramowitz & Stegun 9.6.2 & 9.6.6
        return bessel_i_with_warnings(x, -alpha, expo, warnings)
            + if alpha == na {
                0.0 // sin(pi * alpha) = 0
            } else {
                bessel_k_with_warnings(x, -alpha, expo, warnings) * if ize == 1 { 2.0 } else { 2.0 * exp(-2.0 * x) }
                    / std::f64::consts::PI
                    * sinpi(-alpha)
            };
    } else if alpha > MAX_ALPHA_I {
        // Same bound as the math_3B work-array clamp. A larger nu used to
        // allocate before the algorithm could reject it.
        ml_warn_message_to(&format!(
            "besselI(x, nu): nu={alpha} > max_alpha_i (= {MAX_ALPHA_I}): too large for bessel_i() algorithm"
        ), warnings);
        return ML_NAN;
    }

    let nb = 1 + (na as i32); // nb-1 <= alpha < nb
    let alpha_mod = alpha - ((nb - 1) as f64);

    let mut bi = vec![0.0; nb as usize];
    let ncalc = i_bessel(x, alpha_mod, nb, ize, &mut bi[..]);
    if ncalc != nb {
        warn_incomplete(x, alpha_mod, nb, ncalc, warnings);
    }
    bi[(nb - 1) as usize]
}

/// C FFI wrapper for bessel_i
pub fn bessel_i_c(x: f64, alpha: f64, expo: f64) -> f64 {
    bessel_i(x, alpha, expo)
}

// =====================================================================
// bessel_i_ex: version accepting a pre-allocated work array
// =====================================================================

/// Modified version of bessel_i(), accepting a work array instead of allocating one.
/// The work array remains exclusively borrowed throughout warning callbacks.
pub fn bessel_i_ex(x: f64, alpha: f64, expo: f64, bi: &mut [f64]) -> f64 {
    with_stderr_warnings(|warnings| bessel_i_ex_with_warnings(x, alpha, expo, bi, warnings))
}

/// Explicit-sink form of [`bessel_i_ex`].
pub fn bessel_i_ex_with_warnings(x: f64, alpha: f64, expo: f64, bi: &mut [f64], warnings: &mut WarningSink) -> f64 {
    // NaNs propagated correctly
    if isnan(x) || isnan(alpha) {
        return x + alpha;
    }
    if x < 0.0 {
        ml_warning_to(ME_RANGE, "bessel_i", warnings);
        return ML_NAN;
    }

    let ize = expo as i32;
    let na = floor(alpha);
    if alpha < 0.0 {
        // Using Abramowitz & Stegun 9.6.2 & 9.6.6
        return bessel_i_ex_with_warnings(x, -alpha, expo, bi, warnings)
            + if alpha == na {
                0.0
            } else {
                bessel_k_ex_with_warnings(x, -alpha, expo, bi, warnings) * if ize == 1 { 2.0 } else { 2.0 * exp(-2.0 * x) }
                    / std::f64::consts::PI
                    * sinpi(-alpha)
            };
    } else if alpha > MAX_ALPHA_I {
        ml_warn_message_to(&format!(
            "besselI(x, nu): nu={alpha} > max_alpha_i (= {MAX_ALPHA_I}): too large for bessel_i() algorithm"
        ), warnings);
        return ML_NAN;
    }

    let nb: i32 = 1 + (na as i32);
    let alpha_mod = alpha - ((nb - 1) as f64);

    let ncalc = i_bessel(x, alpha_mod, nb, ize, bi);
    if ncalc != nb {
        warn_incomplete(x, alpha_mod, nb, ncalc, warnings);
    }
    bi[(nb - 1) as usize]
}

/// Callback-free positive-order calculation; the caller owns the work array.
/// Gamma arguments inside i_bessel are 1+fraction in [1,2], where gammafn
/// and its bounded Chebyshev evaluation cannot emit warnings.
#[derive(Clone, Copy, Debug)]
pub struct BesselICalculation {
    pub value: f64,
    pub ncalc: i32,
    pub count: i32,
    pub fraction: f64,
}
pub fn bessel_i_positive_status(
    x: f64,
    order: f64,
    expo: f64,
    work: &mut [f64],
) -> Option<BesselICalculation> {
    bessel_i_positive_status_with_workspace(x, order, expo, work)
}

/// Callback-free status over initialized, exclusively borrowed indexed storage.
pub fn bessel_i_positive_status_with_workspace<W: BesselWorkspace + ?Sized>(
    x: f64,
    order: f64,
    expo: f64,
    work: &mut W,
) -> Option<BesselICalculation> {
    if x.is_nan()
        || x < 0.0
        || !order.is_finite()
        || order < 0.0
        || order > MAX_ALPHA_I
        || expo.is_nan()
    {
        return None;
    }
    let count = (floor(order) as i32).checked_add(1)?;
    if work.len() < count as usize {
        return None;
    }
    let fraction = order - f64::from(count - 1);
    let ncalc = i_bessel(x, fraction, count, expo as i32, work);
    Some(BesselICalculation {
        value: work[count as usize - 1],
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
    }
    fn stop(message: &str) {
        record(message);
        panic!("warning promoted to error");
    }
    fn reenter(message: &str) {
        record(message);
        let mut other = [0.0];
        assert_eq!(bessel_i_ex(0.0, 0.0, 1.0, &mut other), 1.0);
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            crate::error::set_warning_hook(None);
        }
    }
    #[test]
    fn invalid_scaling_preserves_initialized_workspace() {
        let _reset = Reset;
        crate::error::set_warning_hook(Some(record));
        let mut work = [42.0];
        assert_eq!(bessel_i_ex(1.0, 0.0, 3.0, &mut work), 42.0);
    }

    #[test]
    fn shared_i_reports_gnu_precision_range_and_reflection_warnings() {
        WARNINGS.with(|warnings| warnings.borrow_mut().clear());
        crate::error::set_warning_hook(Some(record));
        let _reset = Reset;
        assert_eq!(bessel_i(1.0, 500.0, 1.0), 0.0);
        assert_eq!(bessel_i_ex(1.0, 500.0, 2.0, &mut [0.0; 501]), 0.0);
        assert_eq!(bessel_i_ex(1.0, 0.0, 3.0, &mut [42.0]), 42.0);
        let _ = bessel_i_ex(1e-320, -2.25, 1.0, &mut [0.0; 3]);
        WARNINGS.with(|warnings| assert_eq!(&*warnings.borrow(), &[
            "bessel_i(1,nu=500): precision lost in result\n",
            "bessel_i(1,nu=500): precision lost in result\n",
            "bessel_i(1): ncalc (=-1) != nb (=1); alpha=0. Arg. out of range?\n",
            "bessel_i(9.99989e-321,nu=2.25): precision lost in result\n",
            "bessel_k(9.99989e-321): ncalc (=-1) != nb (=3); alpha=0.25. Arg. out of range?\n",
        ]));
    }

    #[test]
    fn shared_i_warning_reentry_and_unwind_preserve_workspace() {
        WARNINGS.with(|warnings| warnings.borrow_mut().clear());
        let _reset = Reset;
        crate::error::set_warning_hook(Some(reenter));
        let mut work = [0.0; 501];
        assert_eq!(bessel_i_ex(1.0, 500.0, 1.0, &mut work), 0.0);
        WARNINGS.with(|warnings| assert_eq!(warnings.borrow().len(), 1));
        WARNINGS.with(|warnings| warnings.borrow_mut().clear());
        crate::error::set_warning_hook(Some(stop));
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bessel_i_ex(1.0, -500.25, 1.0, &mut work)
        }));
        assert!(error.is_err());
        WARNINGS.with(|warnings| assert_eq!(warnings.borrow().len(), 1));
        crate::error::set_warning_hook(Some(record));
        assert_eq!(bessel_i_ex(0.0, 0.0, 1.0, &mut work), 1.0);
    }
}

#[cfg(test)]
mod workspace_parity_tests {
    use super::*;
    #[test]
    fn besseli_workspace_matches_scalar_scaling_reflection_and_tails() {
        for x in [0.0, 1.0, 1000.0] {
            for order in [-2.0_f64, -1.5, -0.5, 0.0, 1.0, 10.0, 500.0] {
                for scale in [1.0, 2.0] {
                    let mut work = vec![0.0; order.abs() as usize + 1];
                    let expected = bessel_i(x, order, scale);
                    let actual = bessel_i_ex(x, order, scale, &mut work);
                    assert!(
                        expected.to_bits() == actual.to_bits()
                            || (expected.is_nan() && actual.is_nan()),
                        "x={x},nu={order},scale={scale},scalar={expected},work={actual}"
                    );
                }
            }
        }
        assert_eq!(bessel_i(1.0, 500.0, 1.0), 0.0);
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    #[test]
    fn small_x_ncalc_uses_gnu_one_based_threshold() {
        for scale in [1.0, 2.0] {
            let short = bessel_i_positive_status(1e-320, 1.25, scale, &mut [0.0; 2]).unwrap();
            let longer = bessel_i_positive_status(1e-320, 2.25, scale, &mut [0.0; 3]).unwrap();
            assert_eq!((short.ncalc, short.count), (2, 2));
            assert_eq!((longer.ncalc, longer.count), (1, 3));
        }
    }
    #[test]
    fn positive_status_preserves_scaling_bits_and_rejects_invalid_shapes() {
        for x in [-0.0, 0.0, 1e-300, 1.0, 12.3456789, 1000.0, f64::INFINITY] {
            for order in [-0.0_f64, 0.5, 1.0, 500.25] {
                for scale in [1.0, 2.0] {
                    let mut old = vec![0.0; order as usize + 1];
                    let expected = bessel_i_ex(x, order, scale, &mut old);
                    let mut work = vec![0.0; order as usize + 1];
                    let actual = bessel_i_positive_status(x, order, scale, &mut work).unwrap();
                    assert_eq!(
                        actual.value.to_bits(),
                        expected.to_bits(),
                        "x={x},order={order},scale={scale}"
                    );
                }
            }
        }
        for (x, n, e) in [
            (f64::NAN, 0.0, 1.0),
            (-1.0, 0.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, f64::NAN, 1.0),
            (1.0, f64::INFINITY, 1.0),
            (1.0, MAX_ALPHA_I + 1.0, 1.0),
            (1.0, 0.0, f64::NAN),
        ] {
            assert!(bessel_i_positive_status(x, n, e, &mut [0.0]).is_none());
        }
        assert!(bessel_i_positive_status(1.0, 1.0, 1.0, &mut [0.0]).is_none());
        for scale in [0.0, 3.0] {
            let status = bessel_i_positive_status(1.0, 0.0, scale, &mut [9.0]).unwrap();
            assert_eq!(status.ncalc, -1);
            assert_eq!(status.value, 9.0);
        }
    }
}
