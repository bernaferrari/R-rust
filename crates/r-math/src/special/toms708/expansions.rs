// Continued-fraction, incomplete-gamma, and asymptotic expansions (bfrac,
// bgrat, grat_r, basym) for ACM TOMS 708.

use super::elementary::{alnrel, erf__, erfc1, logspace_add, rexpm1, rlog1};
use super::gamma::{algdiv, bcorr, gam1};
use super::ratio::brcomp;
use crate::constants::{ML_NAN, ML_NEGINF};
use crate::diagnostics::{General, Text};
use crate::sysmath::{fabs, ldexp, log1p, nmath_madd, sqrt};
use core::fmt::Write;

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::{exp, log};
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::{exp, log};

const M_SQRT_PI: f64 = 1.772453850905516027298167483341;

pub(super) fn bfrac(a: f64, b: f64, x: f64, y: f64, lambda: f64, eps: f64, log_p: bool) -> f64 {
    if !lambda.is_finite() {
        return ML_NAN;
    }

    let brc = brcomp(a, b, x, y, log_p);
    if brc.is_nan() {
        return ML_NAN;
    }
    if !log_p && brc == 0.0 {
        return 0.0;
    }

    let c = lambda + 1.0;
    let c0 = b / a;
    let c1 = 1.0 / a + 1.0;
    let yp1 = y + 1.0;
    let mut n = 0.0_f64;
    let mut p = 1.0_f64;
    let mut s = a + 1.0;
    let mut an = 0.0_f64;
    let mut bn = 1.0_f64;
    let mut anp1 = 1.0_f64;
    let mut bnp1 = c / c1;
    let mut r = c1 / c;
    let mut r0: f64;

    // CONTINUED FRACTION CALCULATION
    let bfrac_maxit = 1000u32;
    let mut iter = 0u32;
    loop {
        n += 1.0;
        iter += 1;
        let mut w = n * x * (b - n); // overflows when b is almost DBL_MAX !
        let rescale = !w.is_finite();
        if rescale {
            w = n * x * ldexp(b - n, -20);
        }
        let t = n / a;
        let e = a / s;
        let alpha = p * (p + c0) * e * e * (w * x);
        let e2 = (t + 1.0) / (c1 + t + t);
        let beta = w / s
            + (if rescale {
                ldexp(n + e2 * (c + n * yp1), -20)
            } else {
                n + e2 * (c + n * yp1)
            });
        p = t + 1.0;
        s += 2.0;

        // update an, bn, anp1, and bnp1
        let tt = alpha * an + beta * anp1;
        an = anp1;
        anp1 = tt;
        let tt = alpha * bn + beta * bnp1;
        bn = bnp1;
        bnp1 = tt;

        r0 = r;
        r = anp1 / bnp1;
        if fabs(r - r0) <= eps * r {
            break;
        }

        // rescale an, bn, anp1, and bnp1
        an /= bnp1;
        bn /= bnp1;
        anp1 = r;
        bnp1 = 1.0;

        if iter >= bfrac_maxit {
            break;
        }
    }

    if log_p { brc + log(r) } else { brc * r }
}

#[allow(clippy::too_many_arguments)] // parameter list mirrors the reference C/Fortran routine plus its explicit diagnostic sink
pub(super) fn bgrat(
    a: f64,
    b: f64,
    x: f64,
    y: f64,
    w: &mut f64,
    eps: f64,
    ierr: &mut i32,
    log_w: bool,
    warnings: &mut crate::error::WarningSink,
) {
    let n_terms_bgrat = 30usize;
    let mut c = [0.0_f64; 30];
    let mut d = [0.0_f64; 30];
    let bm1 = b - 0.5 - 0.5;
    let nu = a + bm1 * 0.5;
    let lnx = if y > 0.375 { log(x) } else { alnrel(-y) };
    let z = -nu * lnx;

    if b * z == 0.0 {
        // Keep the numerical fallback, and tell callers the expansion failed.
        let mut message = Text::<192>::new();
        write!(
            &mut message,
            "bgrat(a={}, b={}, x={}, y={}): z={}, b*z == 0 underflow, hence inaccurate pbeta()",
            General(a),
            General(b),
            General(x),
            General(y),
            General(z),
        )
        .expect("bounded bgrat underflow diagnostic");
        crate::error::ml_warn_message_to(message.text(), warnings);
        *ierr = 1;
        return;
    }

    // COMPUTATION OF THE EXPANSION
    let log_r = nmath_madd(nu, lnx, nmath_madd(b, log(z), log(b) + log1p(gam1(b))));
    let log_u = log_r - nmath_madd(b, log(nu), algdiv(b, a));
    let u = exp(log_u);

    if log_u == ML_NEGINF {
        // THE EXPANSION CANNOT BE COMPUTED
        *ierr = 2;
        return;
    }

    let u_0 = u == 0.0;
    let l = if log_w {
        if *w == ML_NEGINF {
            0.0
        } else {
            exp(*w - log_u)
        }
    } else {
        if *w == 0.0 { 0.0 } else { exp(log(*w) - log_u) }
    };

    let q_r = grat_r(b, z, log_r, eps);
    let v = 0.25 / (nu * nu);
    let t2 = lnx * 0.25 * lnx;
    let mut j = q_r;
    let mut sum = j;
    let mut t = 1.0;
    let mut cn = 1.0;
    let mut n2 = 0.0_f64;

    for n in 1..=n_terms_bgrat {
        let bp2n = b + n2;
        j = (bp2n * (bp2n + 1.0) * j + (z + bp2n + 1.0) * t) * v;
        n2 += 2.0;
        t *= t2;
        cn /= n2 * (n2 + 1.0);
        let nm1 = n - 1;
        c[nm1] = cn;
        let mut s = 0.0;

        if n > 1 {
            let mut coef = b - n as f64;
            for i in 1..=nm1 {
                s += coef * c[i - 1] * d[nm1 - i];
                coef += b;
            }
        }
        d[nm1] = bm1 * cn + s / n as f64;
        let dj = d[nm1] * j;
        sum += dj;
        if sum <= 0.0 {
            // THE EXPANSION CANNOT BE COMPUTED
            *ierr = 3;
            return;
        }
        if fabs(dj) <= eps * (sum + l) {
            *ierr = 0;
            break;
        } else if n == n_terms_bgrat {
            *ierr = 4;
        }
    }

    // ADD THE RESULTS TO W
    if log_w {
        *w = logspace_add(*w, log_u + log(sum));
    } else {
        *w += if u_0 { exp(log_u + log(sum)) } else { u * sum };
    }
}

fn grat_r(a: f64, x: f64, log_r: f64, eps: f64) -> f64 {
    // Scaled complement of incomplete gamma ratio function
    // grat_r(a,x,r) := Q(a,x) / r
    // It is assumed that a <= 1.  eps is the tolerance to be used.

    if a * x == 0.0 {
        if x <= a { exp(-log_r) } else { 0.0 }
    } else if a == 0.5 {
        // e.g. when called from pt()
        if x < 0.25 {
            let p = erf__(sqrt(x));
            (0.5 - p + 0.5) * exp(-log_r)
        } else {
            // improvement for "large" x: direct computation of q/r:
            let sx = sqrt(x);
            erfc1(1, sx) / sx * M_SQRT_PI
        }
    } else if x < 1.1 {
        // L10: Taylor series for P(a,x)/x^a
        let mut an = 3.0;
        let mut cc = x;
        let mut sum = x / (a + 3.0);
        let tol = eps * 0.1 / (a + 1.0);
        let mut t: f64;
        loop {
            an += 1.0;
            cc *= -(x / an);
            t = cc / (a + an);
            sum += t;
            if !(fabs(t) > tol) {
                break;
            }
        }

        let j = a * x * nmath_madd(sum / 6.0 - 0.5 / (a + 2.0), x, 1.0 / (a + 1.0));
        let z = a * log(x);
        let h = gam1(a);
        let g = h + 1.0;

        if (x >= 0.25 && (a < x / 2.59)) || (z > -0.13394) {
            // L40:
            let l = rexpm1(z);
            let q = nmath_madd(nmath_madd(l + 0.5 + 0.5, j, -l), g, -h);
            if q <= 0.0 { 0.0 } else { q * exp(-log_r) }
        } else {
            let p = exp(z) * g * (0.5 - j + 0.5);
            (0.5 - p + 0.5) * exp(-log_r)
        }
    } else {
        // L50: (x >= 1.1) Continued Fraction Expansion
        let mut a2n_1 = 1.0;
        let mut a2n = 1.0;
        let mut b2n_1 = x;
        let mut b2n = x + (1.0 - a);
        let mut cc = 1.0;
        let mut am0: f64;
        let mut an0: f64;

        loop {
            a2n_1 = nmath_madd(x, a2n, cc * a2n_1);
            b2n_1 = nmath_madd(x, b2n, cc * b2n_1);
            am0 = a2n_1 / b2n_1;
            cc += 1.0;
            let c_a = cc - a;
            a2n = nmath_madd(c_a, a2n, a2n_1);
            b2n = nmath_madd(c_a, b2n, b2n_1);
            an0 = a2n / b2n;
            if !(fabs(an0 - am0) >= eps * an0) {
                break;
            }
        }

        an0
    }
}

pub(super) fn basym(a: f64, b: f64, lambda: f64, eps: f64, log_p: bool) -> f64 {
    // ASYMPTOTIC EXPANSION FOR I_x(A,B) FOR LARGE A AND B.
    // lambda := a y - b x = (a + b)y - b = a - (a+b)x  {using x + y == 1},
    // and eps is the tolerance used.
    // It is assumed that lambda >= 0, i.e., x <= a/(a+b), and both a, b >= 15

    let num_it = 20usize;
    let e0 = 1.12837916709551_f64; // e0 == 2/sqrt(pi)
    let e1 = 0.353553390593274_f64; // e1 == 2^(-3/2)
    let ln_e0 = 0.120782237635245_f64; // == ln(e0)

    let mut a0 = [0.0_f64; 21];
    let mut b0 = [0.0_f64; 21];
    let mut cc = [0.0_f64; 21];
    let mut dd = [0.0_f64; 21];

    let f = a * rlog1(-lambda / a) + b * rlog1(lambda / b);
    let t: f64;
    if log_p {
        t = -f;
    } else {
        t = exp(-f);
        if t == 0.0 {
            return 0.0; // once underflow, always underflow ..
        }
    }
    let z0 = sqrt(f);
    let z = z0 / e1 * 0.5;
    let z2 = f + f;
    let h: f64;
    let r0: f64;
    let r1: f64;
    let w0: f64;

    if a < b {
        h = a / b;
        r0 = 1.0 / (h + 1.0);
        r1 = (b - a) / b;
        w0 = 1.0 / sqrt(a * (h + 1.0));
    } else {
        h = b / a;
        r0 = 1.0 / (h + 1.0);
        r1 = (b - a) / a;
        w0 = 1.0 / sqrt(b * (h + 1.0));
    }

    a0[0] = r1 * 0.66666666666666663;
    cc[0] = a0[0] * -0.5;
    dd[0] = -cc[0];
    let mut j0 = 0.5 / e0 * erfc1(1, z0);
    let mut j1 = e1;
    let mut sum = j0 + dd[0] * w0 * j1;

    let mut s = 1.0;
    let h2 = h * h;
    let mut hn = 1.0;
    let mut w = w0;
    let mut znm1 = z;
    let mut zn = z2;

    let mut n: usize = 2;
    while n <= num_it {
        hn *= h2;
        a0[n - 1] = r0 * 2.0 * (h * hn + 1.0) / ((n + 2) as f64);
        let np1 = n + 1;
        s += hn;
        a0[np1 - 1] = r1 * 2.0 * s / ((n + 3) as f64);

        for i in n..=np1 {
            let r = ((i + 1) as f64) * -0.5;
            b0[0] = r * a0[0];
            for m in 2..=i {
                let mut bsum = 0.0;
                for jj in 1..=(m - 1) {
                    let mmj = m - jj;
                    bsum += (jj as f64 * r - mmj as f64) * a0[jj - 1] * b0[mmj - 1];
                }
                b0[m - 1] = r * a0[m - 1] + bsum / m as f64;
            }
            cc[i - 1] = b0[i - 1] / ((i + 1) as f64);

            let mut dsum = 0.0;
            for jj in 1..=(i - 1) {
                dsum += dd[i - jj - 1] * cc[jj - 1];
            }
            dd[i - 1] = -(dsum + cc[i - 1]);
        }

        j0 = e1 * znm1 + ((n - 1) as f64) * j0;
        j1 = e1 * zn + (n as f64) * j1;
        znm1 = z2 * znm1;
        zn = z2 * zn;
        w *= w0;
        let t0 = dd[n - 1] * w * j0;
        w *= w0;
        let t1 = dd[np1 - 1] * w * j1;
        sum += t0 + t1;
        if fabs(t0) + fabs(t1) <= eps * sum {
            break;
        }
        n += 2;
    }

    if log_p {
        ln_e0 + t - bcorr(a, b) + log(sum)
    } else {
        let u = exp(-bcorr(a, b));
        e0 * t * u * sum
    }
}
