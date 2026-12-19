// Scaled and unscaled beta-ratio factor evaluation (brcomp, brcmp1) for
// ACM TOMS 708.

use super::elementary::{alnrel, esum, rlog1};
use super::gamma::{algdiv, bcorr, betaln, gam1, gamln1};
use crate::constants::ML_NEGINF;
use crate::dpq::r_d_exp;
use crate::sysmath::{c_madd, fabs, log1p, sqrt};

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::{exp, log};
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::{exp, log};

const M_LN_SQRT_2PI: f64 = 0.918938533204672741780329736406;

pub(super) fn brcomp(a: f64, b: f64, x: f64, y: f64, log_p: bool) -> f64 {
    if x == 0.0 || y == 0.0 {
        return if log_p { ML_NEGINF } else { 0.0 };
    }
    let a0 = a.min(b);
    if a0 < 8.0 {
        let lnx: f64;
        let lny: f64;
        if x <= 0.375 {
            lnx = log(x);
            lny = alnrel(-x);
        } else if y > 0.375 {
            lnx = log(x);
            lny = log(y);
        } else {
            lnx = alnrel(-y);
            lny = log(y);
        }

        let mut z = a * lnx + b * lny;
        if a0 >= 1.0 {
            z -= betaln(a, b);
            return r_d_exp(z, log_p);
        }
        // else : PROCEDURE FOR a < 1 OR b < 1
        let mut b0 = a.max(b);
        if b0 >= 8.0 {
            // L80:
            let u = gamln1(a0) + algdiv(a0, b0);
            return if log_p {
                log(a0) + (z - u)
            } else {
                a0 * exp(z - u)
            };
        }
        // else :
        if b0 <= 1.0 {
            // algorithm for max(a,b) = b0 <= 1
            let e_z = r_d_exp(z, log_p);
            if !log_p && e_z == 0.0 {
                // exp() underflow
                return 0.0;
            }

            let apb = a + b;
            if apb > 1.0 {
                z = (gam1(apb - 1.0) + 1.0) / apb;
            } else {
                z = gam1(apb) + 1.0;
            }
            let c = (gam1(a) + 1.0) * (gam1(b) + 1.0) / z;
            return if log_p {
                e_z + log(a0 * c) - log1p(a0 / b0)
            } else {
                e_z * (a0 * c) / (a0 / b0 + 1.0)
            };
        }

        // else : ALGORITHM FOR 1 < b0 < 8
        let mut u = gamln1(a0);
        let nn = b0 as i32 - 1;
        if nn >= 1 {
            let mut cc = 1.0;
            for _i in 1..=nn {
                b0 += -1.0;
                cc *= b0 / (a0 + b0);
            }
            u = log(cc) + u;
        }
        z -= u;
        b0 += -1.0;
        let apb = a0 + b0;
        let t = if apb > 1.0 {
            let uu = a0 + b0 - 1.0;
            (gam1(uu) + 1.0) / apb
        } else {
            gam1(apb) + 1.0
        };

        if log_p {
            log(a0) + z + log1p(gam1(b0)) - log(t)
        } else {
            a0 * exp(z) * (gam1(b0) + 1.0) / t
        }
    } else {
        // PROCEDURE FOR a >= 8 AND b >= 8
        let const__ = 0.398942280401433_f64; // == 1/sqrt(2*pi);
        let h: f64;
        let x0: f64;
        let y0: f64;
        let apb = a + b;
        let lambda = if apb.is_finite() {
            if a <= b { a - apb * x } else { apb * y - b }
        } else {
            a * y - b * x
        };

        if a <= b {
            h = a / b;
            x0 = h / (h + 1.0);
            y0 = 1.0 / (h + 1.0);
        } else {
            h = b / a;
            x0 = 1.0 / (h + 1.0);
            y0 = h / (h + 1.0);
        }

        let e = -lambda / a;
        let u: f64 = if fabs(e) > 0.6 {
            e - log(x / x0)
        } else {
            rlog1(e)
        };

        let e = lambda / b;
        let v: f64 = if fabs(e) <= 0.6 {
            rlog1(e)
        } else {
            e - log(y / y0)
        };

        let z: f64 = if log_p {
            -(a * u + b * v)
        } else {
            exp(-(a * u + b * v))
        };

        if log_p {
            -M_LN_SQRT_2PI + 0.5 * log(b * x0) + z - bcorr(a, b)
        } else {
            const__ * sqrt(b * x0) * z * exp(-bcorr(a, b))
        }
    }
}

pub(super) fn brcmp1(mu: i32, a: f64, b: f64, x: f64, y: f64, give_log: bool) -> f64 {
    let a0 = a.min(b);
    if a0 < 8.0 {
        let lnx: f64;
        let lny: f64;
        if x <= 0.375 {
            lnx = log(x);
            lny = alnrel(-x);
        } else if y > 0.375 {
            lnx = log(x);
            lny = log(y);
        } else {
            lnx = alnrel(-y);
            lny = log(y);
        }

        // L20:
        let mut z = c_madd(a, lnx, b * lny);
        if a0 >= 1.0 {
            z -= betaln(a, b);
            return esum(mu, z, give_log);
        }
        // else : PROCEDURE FOR a < 1 OR b < 1
        // L30:
        let mut b0 = a.max(b);
        if b0 >= 8.0 {
            // L80:
            let u = gamln1(a0) + algdiv(a0, b0);
            return if give_log {
                log(a0) + esum(mu, z - u, true)
            } else {
                a0 * esum(mu, z - u, false)
            };
        } else if b0 <= 1.0 {
            // a0 < 1, b0 <= 1
            let ans = esum(mu, z, give_log);
            if ans == (if give_log { ML_NEGINF } else { 0.0 }) {
                return ans;
            }

            let apb = a + b;
            let z_val = if apb > 1.0 {
                (gam1(apb - 1.0) + 1.0) / apb
            } else {
                gam1(apb) + 1.0
            };
            // L50:
            let c = if give_log {
                log1p(gam1(a)) + log1p(gam1(b)) - log(z_val)
            } else {
                (gam1(a) + 1.0) * (gam1(b) + 1.0) / z_val
            };
            return if give_log {
                ans + log(a0) + c - log1p(a0 / b0)
            } else {
                ans * (a0 * c) / (a0 / b0 + 1.0)
            };
        }
        // else: algorithm for a0 < 1 < b0 < 8
        // L60:
        let mut u = gamln1(a0);
        let nn = b0 as i32 - 1;
        if nn >= 1 {
            let mut cc = 1.0;
            for _i in 1..=nn {
                b0 += -1.0;
                cc *= b0 / (a0 + b0);
            }
            u += log(cc);
        }
        // L70:
        z -= u;
        b0 += -1.0;
        let apb = a0 + b0;
        let t = if apb > 1.0 {
            (gam1(apb - 1.0) + 1.0) / apb
        } else {
            gam1(apb) + 1.0
        };
        // L72:
        if give_log {
            log(a0) + esum(mu, z, true) + log1p(gam1(b0)) - log(t)
        } else {
            a0 * esum(mu, z, false) * (gam1(b0) + 1.0) / t
        }
    } else {
        // PROCEDURE FOR A >= 8 AND B >= 8
        let const__ = 0.398942280401433_f64; // == 1/sqrt(2*pi);
        // L100:
        let apb = a + b;
        let lambda = if apb.is_finite() {
            if a <= b { a - apb * x } else { apb * y - b }
        } else {
            a * y - b * x
        };

        let h: f64;
        let x0: f64;
        let y0: f64;
        if a > b {
            // L101:
            h = b / a;
            x0 = 1.0 / (h + 1.0);
            y0 = h / (h + 1.0);
        } else {
            h = a / b;
            x0 = h / (h + 1.0);
            y0 = 1.0 / (h + 1.0);
        }
        let lx0 = -log1p(b / a); // in both cases

        // L110:
        let e = -lambda / a;
        let u: f64 = if fabs(e) > 0.6 {
            e - log(x / x0)
        } else {
            rlog1(e)
        };

        // L120:
        let e = lambda / b;
        let v: f64 = if fabs(e) > 0.6 {
            e - log(y / y0)
        } else {
            rlog1(e)
        };

        // L130:
        let z: f64 = esum(mu, -(a * u + b * v), give_log);
        if give_log {
            log(const__) + (log(b) + lx0) / 2.0 + z - bcorr(a, b)
        } else {
            const__ * sqrt(b * x0) * z * exp(-bcorr(a, b))
        }
    }
}
