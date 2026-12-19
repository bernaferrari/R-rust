//! `sbart_` smoothing spline driver and its Brent minimization helpers.

use std::os::raw::c_int;

use super::SplineArithmetic;
use super::system::{sgram, sslvrg, stxwx};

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
                    // trace exactly as the dead tracing branch arranges.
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
