// Power-series and upward-recursion routines (fpser, apser, bpser, bup) for
// ACM TOMS 708.

use super::elementary::exparg;
use super::gamma::{algdiv, betaln, gam1, gamln1, psi};
use super::ratio::brcmp1;
use crate::constants::ML_NEGINF;
use crate::sysmath::{fabs, log1p, nmath_madd, pow};

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::{exp, log};
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::{exp, log};

pub(super) fn fpser(a: f64, b: f64, x: f64, eps: f64, log_p: bool) -> f64 {
    let mut ans: f64;
    let mut c: f64;
    let mut s: f64;
    let mut t: f64;
    let mut an: f64;

    // SET  ans := x^a :
    if log_p {
        ans = a * log(x);
    } else if a > eps * 0.001 {
        t = a * log(x);
        if t < exparg(1) {
            // exp(t) would underflow
            return 0.0;
        }
        ans = exp(t);
    } else {
        ans = 1.0;
    }

    // NOTE THAT 1/B(A,B) = B

    if log_p {
        ans += log(b) - log(a);
    } else {
        ans *= b / a;
    }

    let tol: f64 = eps / a;
    an = a + 1.0;
    t = x;
    s = t / an;
    loop {
        an += 1.0;
        t = x * t;
        c = t / an;
        s += c;
        if !(fabs(c) > tol) {
            break;
        }
    }

    if log_p {
        ans += log1p(a * s);
    } else {
        ans *= a * s + 1.0;
    }
    ans
}

pub(super) fn apser(a: f64, b: f64, x: f64, eps: f64) -> f64 {
    let g: f64 = 0.577215664901533;

    let mut j: f64;
    let mut s: f64;
    let mut t: f64;
    let mut aj: f64;
    let bx = b * x;

    t = x - bx;
    let c: f64 = if b * eps <= 0.02 {
        log(x) + psi(b) + g + t
    } else {
        // b > 2e13 : psi(b) ~= log(b)
        log(bx) + g + t
    };

    let tol: f64 = eps * 5.0 * fabs(c);
    j = 1.0;
    s = 0.0;
    loop {
        j += 1.0;
        t *= x - bx / j;
        aj = t / j;
        s += aj;
        if !(fabs(aj) > tol) {
            break;
        }
    }

    -a * (c + s)
}

/// C's `%g` formatting exactly as MATHLIB_WARNING3 arranges — six
/// significant digits, trailing zeros stripped, scientific notation below
/// 1e-4 or at 1e6 exactly as printf arranges.
fn format_c_g(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let exp = v.abs().log10().floor() as i32;
    if !(-4..6).contains(&exp) {
        let raw = format!("{:.5e}", v);
        let (mantissa, exponent) = raw.split_once('e').unwrap_or((raw.as_str(), "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exp_num: i32 = exponent.parse().unwrap_or(0);
        return format!(
            "{}e{}{:02}",
            mantissa,
            if exp_num < 0 { "-" } else { "+" },
            exp_num.abs()
        );
    }
    let decimals = (6 - exp - 1).max(0) as usize;
    let raw = format!("{:.*}", decimals, v);
    if raw.contains('.') {
        raw.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        raw
    }
}

pub(super) fn bpser(
    a: f64,
    b: f64,
    x: f64,
    eps: f64,
    log_p: bool,
    warnings: &mut crate::error::WarningSink,
) -> f64 {
    if x == 0.0 {
        return if log_p { ML_NEGINF } else { 0.0 };
    }

    // compute the factor  x^a/(a*Beta(a,b))
    let a0 = a.min(b);
    let mut ans: f64;

    if a0 >= 1.0 {
        // 1 <= a0 <= b0
        let z = nmath_madd(a, log(x), -betaln(a, b));
        ans = if log_p { z - log(a) } else { exp(z) / a };
    } else {
        let t: f64;
        let mut u: f64;
        let apb: f64;
        let mut b0 = a.max(b);
        if b0 < 8.0 {
            if b0 <= 1.0 {
                // a0 < 1  and  a0 <= b0 <= 1
                if log_p {
                    ans = a * log(x);
                } else {
                    ans = pow(x, a);
                    if ans == 0.0 {
                        // once underflow, always underflow ..
                        return ans;
                    }
                }
                apb = a + b;
                let c: f64 = if apb > 1.0 {
                    u = a + b - 1.0;
                    (gam1(u) + 1.0) / apb
                } else {
                    gam1(apb) + 1.0
                };
                let c_val = (gam1(a) + 1.0) * (gam1(b) + 1.0) / c;
                if log_p {
                    ans += log(c_val * (b / apb));
                } else {
                    ans *= c_val * (b / apb);
                }
            } else {
                // a0 < 1 < b0 < 8
                u = gamln1(a0);
                let m = b0 as i32 - 1;
                if m >= 1 {
                    let mut cc = 1.0;
                    for _i in 1..=m {
                        b0 += -1.0;
                        cc *= b0 / (a0 + b0);
                    }
                    u += log(cc);
                }

                let z = nmath_madd(a, log(x), -u);
                b0 += -1.0; // => b0 in (0, 7)
                let apb = a0 + b0;
                if apb > 1.0 {
                    let uu = a0 + b0 - 1.0;
                    t = (gam1(uu) + 1.0) / apb;
                } else {
                    t = gam1(apb) + 1.0;
                }

                if log_p {
                    ans = z + log(a0 / a) + log1p(gam1(b0)) - log(t);
                } else {
                    ans = exp(z) * (a0 / a) * (gam1(b0) + 1.0) / t;
                }
            }
        } else {
            // a0 < 1 < 8 <= b0
            u = gamln1(a0) + algdiv(a0, b0);
            let z = nmath_madd(a, log(x), -u);
            if log_p {
                ans = z + log(a0 / a);
            } else {
                ans = a0 / a * exp(z);
            }
        }
    }

    if ans == (if log_p { ML_NEGINF } else { 0.0 }) || (!log_p && a <= eps * 0.1) {
        return ans;
    }

    // COMPUTE THE SERIES
    let tol = eps / a;
    let mut n: f64 = 0.0;
    let mut sum: f64 = 0.0;
    let mut ww: f64;
    let mut c = 1.0;
    loop {
        n += 1.0;
        c *= (0.5 - b / n + 0.5) * x;
        ww = c / (a + n);
        sum += ww;
        if !(n < 1e7 && fabs(ww) > tol) {
            break;
        }
    }
    // the series may not have converged in time, but we proceed

    if log_p {
        if a * sum > -1.0 {
            ans += log1p(a * sum);
        } else {
            if ans > ML_NEGINF {
                crate::error::ml_warn_message_to(
                    &format!(
                        "pbeta(*, log.p=TRUE) -> bpser(a={}, b={}, x={},...) underflow to -Inf",
                        format_c_g(a),
                        format_c_g(b),
                        format_c_g(x)
                    ),
                    warnings,
                );
            }
            ans = ML_NEGINF;
        }
    } else if a * sum > -1.0 {
        ans *= nmath_madd(a, sum, 1.0);
    } else {
        ans = 0.0;
    }
    ans
}

pub(super) fn bup(a: f64, b: f64, x: f64, y: f64, n: i32, eps: f64, give_log: bool) -> f64 {
    let mut ret_val: f64;

    // Obtain the scaling factor exp(-mu) and exp(mu)*(x^a * y^b / beta(a,b))/a
    let apb = a + b;
    let ap1 = a + 1.0;

    let (mu, d) = if n > 1 && a >= 1.0 && apb >= ap1 * 1.1 {
        let mu_val = fabs(exparg(1)) as i32;
        let k_val = exparg(0) as i32;
        let mu_final = if mu_val > k_val { k_val } else { mu_val };
        (mu_final, exp(-(mu_final as f64)))
    } else {
        (0, 1.0)
    };

    // L10:
    ret_val = if give_log {
        brcmp1(mu, a, b, x, y, true) - log(a)
    } else {
        brcmp1(mu, a, b, x, y, false) / a
    };

    if n == 1 || (give_log && ret_val == ML_NEGINF) || (!give_log && ret_val == 0.0) {
        return ret_val;
    }

    let nm1 = n - 1;
    let mut d = d;
    let mut w = d;

    // LET K BE THE INDEX OF THE MAXIMUM TERM
    let mut k = 0;
    if b > 1.0 {
        if y > 1e-4 {
            let r = (b - 1.0) * x / y - a;
            if r >= 1.0 {
                k = if r < nm1 as f64 { r as i32 } else { nm1 };
            }
        } else {
            k = nm1;
        }

        // ADD THE INCREASING TERMS OF THE SERIES - if k > 0
        // L30:
        for i in 0..k {
            let l = i as f64;
            d *= (apb + l) / (ap1 + l) * x;
            w += d;
        }
    }

    // L40: ADD THE REMAINING TERMS OF THE SERIES
    for i in k..nm1 {
        let l = i as f64;
        d *= (apb + l) / (ap1 + l) * x;
        w += d;
        if d <= eps * w {
            break;
        }
    }

    // L50: TERMINATE THE PROCEDURE
    if give_log {
        ret_val += log(w);
    } else {
        ret_val *= w;
    }

    ret_val
}
