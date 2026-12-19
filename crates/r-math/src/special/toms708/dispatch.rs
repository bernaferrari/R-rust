// Public entry points and region dispatch (bratio, bratio_with_warnings,
// Rf_bratio) for ACM TOMS 708.

use super::elementary::{DBL_EPSILON, r_log1_exp};
use super::expansions::{basym, bfrac, bgrat};
use super::series::{apser, bpser, bup, fpser};
use crate::constants::ML_NEGINF;
use crate::sysmath::{expm1, fabs, log1p, pow};

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::{exp, log};
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::{exp, log};

const DBL_MIN: f64 = 2.2250738585072014e-308;

// R_D_exp(z) when log_p is known: if log_p { z } else { exp(z) }
// We'll pass log_p explicitly

/// Main entry point for the incomplete beta function.
///
/// Evaluates I_x(a,b) and 1 - I_x(a,b).
///
/// # Returns
/// (w, w1, ierr) where:
/// - w = I_x(a,b)  (or log(I_x(a,b)) when log_p is true)
/// - w1 = 1 - I_x(a,b)  (or log(1-I_x(a,b)) when log_p is true)
/// - ierr: 0 = success, nonzero = error code
pub fn bratio(a: f64, b: f64, x: f64, y: f64, log_p: bool) -> (f64, f64, i32) {
    crate::error::with_stderr_warnings(|warnings| bratio_with_warnings(a, b, x, y, log_p, warnings))
}

/// Explicit-sink form of [`bratio`].
pub fn bratio_with_warnings(
    a: f64,
    b: f64,
    x: f64,
    y: f64,
    log_p: bool,
    warnings: &mut crate::error::WarningSink,
) -> (f64, f64, i32) {
    let mut ierr: i32;
    let mut ierr1: i32 = 0;
    let mut w: f64;
    let mut w1: f64;

    // eps is a machine dependent constant: the smallest
    // floating point number for which   1. + eps > 1.
    // NOTE: for almost all purposes it is replaced by 1e-15 (~= 4.5 times larger) below
    let mut eps = 2.0 * DBL_EPSILON;

    w = if log_p { ML_NEGINF } else { 0.0 };
    w1 = if log_p { ML_NEGINF } else { 0.0 };

    // IEEE_754: safeguard, preventing infinite loops further down
    if x.is_nan() || y.is_nan() || a.is_nan() || b.is_nan() {
        ierr = 9;
        return (w, w1, ierr);
    }
    if a < 0.0 || b < 0.0 {
        ierr = 1;
        return (w, w1, ierr);
    }
    if a == 0.0 && b == 0.0 {
        ierr = 2;
        return (w, w1, ierr);
    }
    if x < 0.0 || x > 1.0 {
        ierr = 3;
        return (w, w1, ierr);
    }
    if y < 0.0 || y > 1.0 {
        ierr = 4;
        return (w, w1, ierr);
    }

    // check that  'y == 1 - x' :
    let z = x + y - 0.5 - 0.5;

    if fabs(z) > eps * 3.0 {
        ierr = 5;
        return (w, w1, ierr);
    }

    ierr = 0;

    // L200:
    if x == 0.0 {
        if a == 0.0 {
            ierr = 6;
            return (w, w1, ierr);
        }
        // L201:
        w = if log_p { ML_NEGINF } else { 0.0 };
        w1 = if log_p { 0.0 } else { 1.0 };
        return (w, w1, ierr);
    }

    // L210:
    if y == 0.0 {
        if b == 0.0 {
            ierr = 7;
            return (w, w1, ierr);
        }
        // L211:
        w = if log_p { 0.0 } else { 1.0 };
        w1 = if log_p { ML_NEGINF } else { 0.0 };
        return (w, w1, ierr);
    }

    if a == 0.0 {
        // L211:
        w = if log_p { 0.0 } else { 1.0 };
        w1 = if log_p { ML_NEGINF } else { 0.0 };
        return (w, w1, ierr);
    }
    if b == 0.0 {
        // L201:
        w = if log_p { ML_NEGINF } else { 0.0 };
        w1 = if log_p { 0.0 } else { 1.0 };
        return (w, w1, ierr);
    }

    eps = if eps > 1e-15 { eps } else { 1e-15 };
    let a_lt_b = a < b;

    if (if a_lt_b { b } else { a }) < eps * 0.001 {
        // L230: result *independent* of x (!)
        // w = a/(a+b) and w1 = b/(a+b):
        if log_p {
            if a_lt_b {
                w = log1p(-a / (a + b));
                w1 = log(a / (a + b));
            } else {
                w = log(b / (a + b));
                w1 = log1p(-b / (a + b));
            }
        } else {
            w = b / (a + b);
            w1 = a / (a + b);
        }
        return (w, w1, ierr);
    }

    let do_swap: bool;
    let mut a0: f64;
    let mut b0: f64;
    let x0: f64;
    let y0: f64;
    let mut lambda: f64;
    let mut n: i32 = 0;

    if a.min(b) <= 1.0 {
        // min(a,b) <= 1
        do_swap = x > 0.5;
        if do_swap {
            a0 = b;
            x0 = y;
            b0 = a;
            y0 = x;
        } else {
            a0 = a;
            x0 = x;
            b0 = b;
            y0 = y;
        }
        // now have  x0 <= 1/2 <= y0  (still  x0+y0 == 1)

        // L80:
        if b0 < eps.min(eps * a0) {
            w = fpser(a0, b0, x0, eps, log_p);
            w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
            // L_end:
            if do_swap {
                std::mem::swap(&mut w, &mut w1);
            }
            return (w, w1, ierr);
        }

        // L90:
        if a0 < eps.min(eps * b0) && b0 * x0 <= 1.0 {
            w1 = apser(a0, b0, x0, eps);
            // L_end_from_w1:
            if log_p {
                w = log1p(-w1);
                w1 = log(w1);
            } else {
                w = 0.5 - w1 + 0.5;
            }
            // L_end:
            if do_swap {
                std::mem::swap(&mut w, &mut w1);
            }
            return (w, w1, ierr);
        }

        let mut did_bup = false;
        if a0.max(b0) > 1.0 {
            // L20: min(a,b) <= 1 < max(a,b)
            if b0 <= 1.0 {
                // L_w_bpser:
                w = bpser(a0, b0, x0, eps, log_p, warnings);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            if x0 >= 0.29 {
                // L_w1_bpser:
                w1 = bpser(b0, a0, y0, eps, log_p, warnings);
                w = if log_p {
                    r_log1_exp(w1)
                } else {
                    0.5 - w1 + 0.5
                };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            if x0 < 0.1 && pow(x0 * b0, a0) <= 0.7 {
                // L_w_bpser:
                w = bpser(a0, b0, x0, eps, log_p, warnings);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            if b0 > 15.0 {
                w1 = 0.0;
                // goto L131
            } else {
                // L20: b0 <= 15, need bup + bgrat
                // This branch handles min(a,b)<=1 < max(a,b), b0 > 1, x0 < 0.29, b0 <= 15
                // Fall through to the bup+bgrat path below
                n = 20;
                w1 = bup(b0, a0, y0, x0, n, eps, false);
                did_bup = true;
                b0 += n as f64;
                // L131:
                bgrat(
                    b0,
                    a0,
                    y0,
                    x0,
                    &mut w1,
                    15.0 * eps,
                    &mut ierr1,
                    false,
                    warnings,
                );
                if w1 == 0.0 || (0.0 < w1 && w1 < DBL_MIN) {
                    // denormalized or underflow (?) -> retrying
                    if did_bup {
                        w1 = bup(b0 - n as f64, a0, y0, x0, n, eps, true);
                    } else {
                        w1 = ML_NEGINF;
                    }
                    bgrat(
                        b0,
                        a0,
                        y0,
                        x0,
                        &mut w1,
                        15.0 * eps,
                        &mut ierr1,
                        true,
                        warnings,
                    );
                    if ierr1 != 0 {
                        ierr = 10 + ierr1;
                    }
                    // L_end_from_w1_log:
                    if log_p {
                        w = r_log1_exp(w1);
                    } else {
                        w = -expm1(w1);
                        w1 = exp(w1);
                    }
                    // L_end:
                    if do_swap {
                        std::mem::swap(&mut w, &mut w1);
                    }
                    return (w, w1, ierr);
                }
                if ierr1 != 0 {
                    ierr = 10 + ierr1;
                }
                // L_end_from_w1:
                if log_p {
                    w = log1p(-w1);
                    w1 = log(w1);
                } else {
                    w = 0.5 - w1 + 0.5;
                }
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }
        } else {
            // a, b <= 1
            if a0 >= 0.2_f64.min(b0) {
                // L_w_bpser:
                w = bpser(a0, b0, x0, eps, log_p, warnings);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            if pow(x0, a0) <= 0.9 {
                // L_w_bpser:
                w = bpser(a0, b0, x0, eps, log_p, warnings);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            if x0 >= 0.3 {
                // L_w1_bpser:
                w1 = bpser(b0, a0, y0, eps, log_p, warnings);
                w = if log_p {
                    r_log1_exp(w1)
                } else {
                    0.5 - w1 + 0.5
                };
                // L_end:
                if do_swap {
                    std::mem::swap(&mut w, &mut w1);
                }
                return (w, w1, ierr);
            }

            n = 20;
            w1 = bup(b0, a0, y0, x0, n, eps, false);
            did_bup = true;
            b0 += n as f64;
        }

        // L131:
        bgrat(
            b0,
            a0,
            y0,
            x0,
            &mut w1,
            15.0 * eps,
            &mut ierr1,
            false,
            warnings,
        );
        if w1 == 0.0 || (0.0 < w1 && w1 < DBL_MIN) {
            // denormalized or underflow (?) -> retrying
            if did_bup {
                w1 = bup(b0 - n as f64, a0, y0, x0, n, eps, true);
            } else {
                w1 = ML_NEGINF;
            }
            bgrat(
                b0,
                a0,
                y0,
                x0,
                &mut w1,
                15.0 * eps,
                &mut ierr1,
                true,
                warnings,
            );
            if ierr1 != 0 {
                ierr = 10 + ierr1;
            }
            // L_end_from_w1_log:
            if log_p {
                w = r_log1_exp(w1);
            } else {
                w = -expm1(w1);
                w1 = exp(w1);
            }
            // L_end:
            if do_swap {
                std::mem::swap(&mut w, &mut w1);
            }
            return (w, w1, ierr);
        }
        if ierr1 != 0 {
            ierr = 10 + ierr1;
        }
        // L_end_from_w1:
        if log_p {
            w = log1p(-w1);
            w1 = log(w1);
        } else {
            w = 0.5 - w1 + 0.5;
        }
        // L_end:
        if do_swap {
            std::mem::swap(&mut w, &mut w1);
        }
        (w, w1, ierr)
    } else {
        // L30: both a, b > 1 {a0 > 1  &  b0 > 1}

        // lambda := a y - b x  =  (a + b)y - b  =  a - (a+b)x    {using x + y == 1},
        // using the numerically best version :
        lambda = if (a + b).is_finite() {
            if a > b {
                (a + b) * y - b
            } else {
                a - (a + b) * x
            }
        } else {
            a * y - b * x
        };

        do_swap = lambda < 0.0;
        if do_swap {
            lambda = -lambda;
            a0 = b;
            x0 = y;
            b0 = a;
            y0 = x;
        } else {
            a0 = a;
            x0 = x;
            b0 = b;
            y0 = y;
        }

        if b0 < 40.0 {
            if b0 * x0 <= 0.7 || (log_p && lambda > 650.0) {
                // L_w_bpser:
                w = bpser(a0, b0, x0, eps, log_p, warnings);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
            } else {
                // L140:
                n = b0 as i32;
                b0 -= n as f64;
                if b0 == 0.0 {
                    n -= 1;
                    b0 = 1.0;
                }

                w = bup(b0, a0, y0, x0, n, eps, false);

                if w < DBL_MIN && log_p {
                    // do not believe it; try bpser() :
                    b0 += n as f64;
                    // which is only valid if b0 <= 1 || b0*x0 <= 0.7
                    // L_w_bpser:
                    w = bpser(a0, b0, x0, eps, log_p, warnings);
                    w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
                } else {
                    if x0 <= 0.7 {
                        w += bpser(a0, b0, x0, eps, false, warnings);
                        // L_end_from_w:
                        if log_p {
                            w1 = log1p(-w);
                            w = log(w);
                        } else {
                            w1 = 0.5 - w + 0.5;
                        }
                    } else {
                        // L150:
                        if a0 <= 15.0 {
                            n = 20;
                            w += bup(a0, b0, x0, y0, n, eps, false);
                            a0 += n as f64;
                        }
                        bgrat(
                            a0,
                            b0,
                            x0,
                            y0,
                            &mut w,
                            15.0 * eps,
                            &mut ierr1,
                            false,
                            warnings,
                        );
                        if ierr1 != 0 {
                            ierr = 10 + ierr1;
                        }
                        // L_end_from_w:
                        if log_p {
                            w1 = log1p(-w);
                            w = log(w);
                        } else {
                            w1 = 0.5 - w + 0.5;
                        }
                    }
                }
            }
        } else if a0 > b0 {
            // a0 > b0 >= 40
            if b0 <= 100.0 || lambda > b0 * 0.03 {
                // L_bfrac:
                w = bfrac(a0, b0, x0, y0, lambda, eps * 15.0, log_p);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
            } else {
                // L180: basym
                w = basym(a0, b0, lambda, eps * 100.0, log_p);
                w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
            }
        } else if a0 <= 100.0 {
            // a0 <= 100; a0 <= b0 >= 40
            // L_bfrac:
            w = bfrac(a0, b0, x0, y0, lambda, eps * 15.0, log_p);
            w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
        } else if lambda > a0 * 0.03 {
            // b0 >= a0 > 100; lambda > a0 * 0.03
            // L_bfrac:
            w = bfrac(a0, b0, x0, y0, lambda, eps * 15.0, log_p);
            w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
        } else {
            // L180: basym
            w = basym(a0, b0, lambda, eps * 100.0, log_p);
            w1 = if log_p { r_log1_exp(w) } else { 0.5 - w + 0.5 };
        }

        // L_end:
        if do_swap {
            std::mem::swap(&mut w, &mut w1);
        }
        (w, w1, ierr)
    }
}

// =====================================================================
// C FFI shims
// =====================================================================

/// C-compatible bratio: stores results via mutable references.
#[allow(clippy::too_many_arguments)] // parameter list mirrors the reference C/Fortran routine's signature
pub fn Rf_bratio(
    a: f64,
    b: f64,
    x: f64,
    y: f64,
    w: &mut f64,
    w1: &mut f64,
    ierr: &mut std::os::raw::c_int,
    log_p: std::os::raw::c_int,
) {
    let (w_val, w1_val, ierr_val) = bratio(a, b, x, y, log_p != 0);
    *w = w_val;
    *w1 = w1_val;
    *ierr = ierr_val;
}
