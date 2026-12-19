// Elementary ancillary routines for ACM TOMS 708 (exponentials, logarithms,
// error functions, Horner evaluation, and machine constants).

use crate::sysmath::{c_madd, fabs, log1p, nmath_madd};
use crate::utils::fmax2;

#[cfg(not(target_arch = "wasm32"))]
use crate::sysmath::{exp, log};
#[cfg(target_arch = "wasm32")]
use crate::wasm_real::{exp, log};

pub(super) const DBL_EPSILON: f64 = 2.220446049250313e-16;
const M_LN2: f64 = 0.693147180559945309417232121458;

// TOMS 708 uses its own rexpm1 approximation for log complements.
// The generic mathlib macro rounds differently in the upper beta tail.
pub(super) fn r_log1_exp(x: f64) -> f64 {
    if x > -M_LN2 {
        log(-rexpm1(x))
    } else {
        log1p(-exp(x))
    }
}

// logspace_add(logx, logy) = log(exp(logx) + exp(logy))
#[inline]
pub(super) fn logspace_add(logx: f64, logy: f64) -> f64 {
    fmax2(logx, logy) + log1p(exp(-fabs(logx - logy)))
}

pub(super) fn exparg(l: i32) -> f64 {
    // If l = 0 then  exparg(l) = The largest positive W for which
    // exp(W) can be computed.
    // if l = 1 (nonzero) then  exparg(l) = the largest negative W for
    // which the computed value of exp(W) is nonzero.
    // Note... only an approximate value for exparg(L) is needed.

    let lnb = 0.69314718055995_f64;
    // Rf_i1mach(16) = max exponent for double (1024 on IEEE 754)
    // Rf_i1mach(15) = min exponent for double (-1021 on IEEE 754)
    let m = if l == 0 { 1024i32 } else { -1021i32 - 1 };
    m as f64 * lnb * 0.99999
}

pub(super) fn esum(mu: i32, x: f64, give_log: bool) -> f64 {
    // EVALUATION OF EXP(MU + X)
    if give_log {
        return x + mu as f64;
    }

    // else :
    let w: f64;
    if x > 0.0 {
        if mu > 0 {
            return exp(mu as f64) * exp(x);
        }
        w = mu as f64 + x;
        if w < 0.0 {
            return exp(mu as f64) * exp(x);
        }
    } else {
        if mu < 0 {
            return exp(mu as f64) * exp(x);
        }
        w = mu as f64 + x;
        if w > 0.0 {
            return exp(mu as f64) * exp(x);
        }
    }
    exp(w)
}

pub(super) fn rexpm1(x: f64) -> f64 {
    // EVALUATION OF THE FUNCTION EXP(X) - 1

    let p1 = 9.14041914819518e-10_f64;
    let p2 = 0.0238082361044469_f64;
    let q1 = -0.499999999085958_f64;
    let q2 = 0.107141568980644_f64;
    let q3 = -0.0119041179760821_f64;
    let q4 = 5.95130811860248e-4_f64;

    if fabs(x) <= 0.15 {
        let numerator = nmath_madd(nmath_madd(p2, x, p1), x, 1.0);
        let denominator = nmath_madd(
            nmath_madd(nmath_madd(nmath_madd(q4, x, q3), x, q2), x, q1),
            x,
            1.0,
        );
        x * (numerator / denominator)
    } else {
        let w = exp(x);
        if x > 0.0 {
            w * (0.5 - 1.0 / w + 0.5)
        } else {
            w - 0.5 - 0.5
        }
    }
}

pub(super) fn alnrel(a: f64) -> f64 {
    // Evaluation of the function ln(1 + a)

    if fabs(a) > 0.375 {
        return log(1.0 + a);
    }
    // else : |a| <= 0.375
    let p1 = -1.29418923021993_f64;
    let p2 = 0.405303492862024_f64;
    let p3 = -0.0178874546012214_f64;
    let q1 = -1.62752256355323_f64;
    let q2 = 0.747811014037616_f64;
    let q3 = -0.0845104217945565_f64;
    let t = a / (a + 2.0);
    let t2 = t * t;
    let w = (((p3 * t2 + p2) * t2 + p1) * t2 + 1.0) / (((q3 * t2 + q2) * t2 + q1) * t2 + 1.0);
    t * 2.0 * w
}

pub(super) fn rlog1(x: f64) -> f64 {
    // Evaluation of the function  x - ln(1 + x)

    let a = 0.0566749439387324_f64;
    let b = 0.0456512608815524_f64;
    let p0 = 0.333333333333333_f64;
    let p1 = -0.224696413112536_f64;
    let p2 = 0.00620886815375787_f64;
    let q1 = -1.27408923933623_f64;
    let q2 = 0.354508718369557_f64;

    let _h: f64;
    let _r: f64;
    let _t: f64;
    let w: f64;
    let _w1: f64;
    if x < -0.39 || x > 0.57 {
        // direct evaluation
        w = x + 0.5 + 0.5;
        return x - log(w);
    }
    // else
    let (h, w1) = if x < -0.18 {
        // L10:
        let h_val = x + 0.3;
        let h_scaled = h_val / 0.7;
        let w1_val = a - h_scaled * 0.3;
        (h_scaled, w1_val)
    } else if x > 0.18 {
        // L20:
        let h_val = x * 0.75 - 0.25;
        let w1_val = b + h_val / 3.0;
        (h_val, w1_val)
    } else {
        // Argument Reduction
        (x, 0.0)
    };

    // L30: Series Expansion
    let r = h / (h + 2.0);
    let t = r * r;
    let w = ((p2 * t + p1) * t + p0) / ((q2 * t + q1) * t + 1.0);
    t * 2.0 * (1.0 / (1.0 - r) - r * w) + w1
}

pub(super) fn erf__(x: f64) -> f64 {
    // EVALUATION OF THE REAL ERROR FUNCTION

    let c = 0.564189583547756_f64;
    let a = [
        7.7105849500132e-5_f64,
        -0.00133733772997339_f64,
        0.0323076579225834_f64,
        0.0479137145607681_f64,
        0.128379167095513_f64,
    ];
    let b = [
        0.00301048631703895_f64,
        0.0538971687740286_f64,
        0.375795757275549_f64,
    ];
    let p = [
        -1.36864857382717e-7_f64,
        0.564195517478974_f64,
        7.21175825088309_f64,
        43.1622272220567_f64,
        152.98928504694_f64,
        339.320816734344_f64,
        451.918953711873_f64,
        300.459261020162_f64,
    ];
    let q = [
        1.0_f64,
        12.7827273196294_f64,
        77.0001529352295_f64,
        277.585444743988_f64,
        638.980264465631_f64,
        931.35409485061_f64,
        790.950925327898_f64,
        300.459260956983_f64,
    ];
    let r = [
        2.10144126479064_f64,
        26.2370141675169_f64,
        21.3688200555087_f64,
        4.6580782871847_f64,
        0.282094791773523_f64,
    ];
    let s = [
        94.153775055546_f64,
        187.11481179959_f64,
        99.0191814623914_f64,
        18.0124575948747_f64,
    ];

    let ax = fabs(x);
    if ax <= 0.5 {
        let t = x * x;
        let top = (((a[0] * t + a[1]) * t + a[2]) * t + a[3]) * t + a[4] + 1.0;
        let bot = ((b[0] * t + b[1]) * t + b[2]) * t + 1.0;
        return x * (top / bot);
    }

    // else: |x| > 0.5
    if ax <= 4.0 {
        let top = ((((((p[0] * ax + p[1]) * ax + p[2]) * ax + p[3]) * ax + p[4]) * ax + p[5]) * ax
            + p[6])
            * ax
            + p[7];
        let bot = ((((((q[0] * ax + q[1]) * ax + q[2]) * ax + q[3]) * ax + q[4]) * ax + q[5]) * ax
            + q[6])
            * ax
            + q[7];
        let r_val = 0.5 - exp(-x * x) * top / bot + 0.5;
        return if x < 0.0 { -r_val } else { r_val };
    }

    // else: |x| > 4
    if ax >= 5.8 {
        return if x > 0.0 { 1.0 } else { -1.0 };
    }

    // else: 4 < |x| < 5.8
    let x2 = x * x;
    let t = 1.0 / x2;
    let top = (((r[0] * t + r[1]) * t + r[2]) * t + r[3]) * t + r[4];
    let bot = (((s[0] * t + s[1]) * t + s[2]) * t + s[3]) * t + 1.0;
    let t = (c - top / (x2 * bot)) / ax;
    let r_val = 0.5 - exp(-x2) * t + 0.5;
    if x < 0.0 { -r_val } else { r_val }
}

pub(super) fn erfc1(ind: i32, x: f64) -> f64 {
    // EVALUATION OF THE COMPLEMENTARY ERROR FUNCTION
    // ERFC1(ind,X) = ERFC(X)            if ind = 0
    // ERFC1(ind,X) = EXP(X*X)*ERFC(X)   otherwise, the *scaled* erfc()

    let c = 0.564189583547756_f64;
    let a = [
        7.7105849500132e-5_f64,
        -0.00133733772997339_f64,
        0.0323076579225834_f64,
        0.0479137145607681_f64,
        0.128379167095513_f64,
    ];
    let b = [
        0.00301048631703895_f64,
        0.0538971687740286_f64,
        0.375795757275549_f64,
    ];
    let p = [
        -1.36864857382717e-7_f64,
        0.564195517478974_f64,
        7.21175825088309_f64,
        43.1622272220567_f64,
        152.98928504694_f64,
        339.320816734344_f64,
        451.918953711873_f64,
        300.459261020162_f64,
    ];
    let q = [
        1.0_f64,
        12.7827273196294_f64,
        77.0001529352295_f64,
        277.585444743988_f64,
        638.980264465631_f64,
        931.35409485061_f64,
        790.950925327898_f64,
        300.459260956983_f64,
    ];
    let r = [
        2.10144126479064_f64,
        26.2370141675169_f64,
        21.3688200555087_f64,
        4.6580782871847_f64,
        0.282094791773523_f64,
    ];
    let s = [
        94.153775055546_f64,
        187.11481179959_f64,
        99.0191814623914_f64,
        18.0124575948747_f64,
    ];

    let mut ret_val: f64;
    let e: f64;
    let t: f64;
    let w: f64;
    let _bot: f64;
    let _top: f64;

    let ax = fabs(x);
    // |X| <= 0.5
    if ax <= 0.5 {
        let t = x * x;
        let top = (((a[0] * t + a[1]) * t + a[2]) * t + a[3]) * t + a[4] + 1.0;
        let bot = ((b[0] * t + b[1]) * t + b[2]) * t + 1.0;
        ret_val = 0.5 - x * (top / bot) + 0.5;
        if ind != 0 {
            ret_val = exp(t) * ret_val;
        }
        return ret_val;
    }
    // else (L10:): 0.5 < |X| <= 4
    if ax <= 4.0 {
        let top = ((((((p[0] * ax + p[1]) * ax + p[2]) * ax + p[3]) * ax + p[4]) * ax + p[5]) * ax
            + p[6])
            * ax
            + p[7];
        let bot = ((((((q[0] * ax + q[1]) * ax + q[2]) * ax + q[3]) * ax + q[4]) * ax + q[5]) * ax
            + q[6])
            * ax
            + q[7];
        ret_val = top / bot;
    } else {
        // |X| > 4
        if x <= -5.6 {
            // L50: LIMIT VALUE FOR "LARGE" NEGATIVE X
            ret_val = 2.0;
            if ind != 0 {
                ret_val = exp(x * x) * 2.0;
            }
            return ret_val;
        }
        if ind == 0 && (x > 100.0 || x * x > -exparg(1)) {
            // Underflow to limit for large positive x when ind = 0
            return 0.0;
        }

        // L30: -5.6 < x < -4  or  4 < x <= 26.6286..
        let t = 1.0 / (x * x);
        let top = (((r[0] * t + r[1]) * t + r[2]) * t + r[3]) * t + r[4];
        let bot = (((s[0] * t + s[1]) * t + s[2]) * t + s[3]) * t + 1.0;
        ret_val = (c - t * top / bot) / ax;
    }

    // L40: FINAL ASSEMBLY
    if ind != 0 {
        if x < 0.0 {
            ret_val = exp(x * x) * 2.0 - ret_val;
        }
    } else {
        // L41: ind == 0 :
        w = x * x;
        t = w;
        e = w - t; // should be 0.0, but for C compatibility
        ret_val = (0.5 - e + 0.5) * exp(-t) * ret_val;
        if x < 0.0 {
            ret_val = 2.0 - ret_val;
        }
    }
    ret_val
}

// Evaluate the coefficient arrays in the order of TOMS 708's
// nested polynomials, including the pinned arm64 contraction.
pub(super) fn horner(x: f64, coefficients: &[f64]) -> f64 {
    coefficients
        .iter()
        .rev()
        .fold(0.0, |value, &c| c_madd(value, x, c))
}
