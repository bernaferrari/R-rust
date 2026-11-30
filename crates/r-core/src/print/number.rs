//! Real and complex scalar formatting — GNU's format.c width, precision,
//! and notation machinery.

use crate::object::NA_REAL_BITS;

/// Format a real scalar exactly as R's 7-significant-digit default.
/// NA is the dedicated bit pattern; NaN (a different payload) prints as
/// The digit-parameterized core of gnu_scientific — coercion paths run
/// the identical analysis at DBL_DIG exactly as coerce.c arranges.
#[allow(non_snake_case)] // DIGITS mirrors format.c's integer constant
fn gnu_scientific_d(x: f64, digits: i32) -> (bool, i32, i32, bool) {
    // Returns (neg, kpower, nsig, roundingwidens).
    if x == 0.0 {
        return (false, 0, 1, false);
    }
    let neg = x < 0.0;
    let r = x.abs();
    let DIGITS: i32 = digits;
    const TBL: [f64; 23] = [
        1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09,
        1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19,
        1e20, 1e21, 1e22,
    ];
    let mut kp = r.log10().floor() as i32 - DIGITS + 1;
    let mut r_prec = r;
    if kp.abs() <= 22 {
        if kp >= 0 {
            r_prec /= TBL[kp as usize];
        } else {
            r_prec *= TBL[(-kp) as usize];
        }
    } else if kp <= -308 {
        // GNU's denormal-aware path exactly: scaling up by 1e+303 first
        // keeps every intermediate inside the normal range — direct
        // 10^kp evaluation would bottom out in subnormal imprecision.
        r_prec = (r_prec * 1e303) / 10f64.powi(kp + 303);
    } else {
        r_prec /= 10f64.powi(kp);
    }
    if r_prec < TBL[(DIGITS - 1) as usize] {
        r_prec *= 10.0;
        kp -= 1;
    }
    let mut alpha = r_prec.round();
    // nearbyint rounds half-to-even exactly as GNU — f64::round is
    // half-away, so correct the exact-half boundary cases.
    if (r_prec - r_prec.floor() - 0.5).abs() < 1e-9 && (r_prec.floor() as i64) % 2 == 1 {
        // exactly at .5 with odd floor — half-to-even rounds down, not up
        if r_prec.fract() == 0.5 {
            alpha = r_prec.floor();
        }
    }
    let mut nsig = DIGITS;
    for _ in 1..=DIGITS {
        alpha /= 10.0;
        if alpha == alpha.floor() {
            nsig -= 1;
        } else {
            break;
        }
    }
    let mut roundingwidens = false;
    if nsig == 0 && DIGITS > 0 {
        nsig = 1;
        kp += 1;
        roundingwidens = true;
    }
    let kpower = kp + DIGITS - 1;
    (neg, kpower, nsig, roundingwidens)
}

/// GNU's formatReal width decision exactly as format.c: the uniform
/// (width, decimals, scientific-flag) triple for printing a whole real
/// vector — fixed notation whenever its width does not exceed the
/// scientific width plus scipen, trailing decimals uniform across every
/// element. nsmall is zero in the print paths the corpus exercises.
pub fn format_real_params(vals: &[f64]) -> (usize, usize, i32) {
    format_real_params_d(vals, 7)
}

/// formatReal at an explicit digit count exactly as the coercion paths
/// require — DBL_DIG pinning inside StringFromReal.
pub fn format_real_params_d(vals: &[f64], digits: i32) -> (usize, usize, i32) {
    let mut naflag = false;
    let mut nanflag = false;
    let mut posinf = false;
    let mut neginf = false;
    let mut neg = 0i32;
    let mut mnl = i32::MAX;
    let mut mxl = i32::MIN;
    let mut rgt = i32::MIN;
    let mut mxsl = i32::MIN;
    let mut mxns = i32::MIN;
    let mut any_finite = false;
    for &x in vals {
        if !x.is_finite() {
            if x.is_nan() {
                if x.to_bits() == crate::object::NA_REAL_BITS {
                    naflag = true;
                } else {
                    nanflag = true;
                }
            } else if x > 0.0 {
                posinf = true;
            } else {
                neginf = true;
            }
        } else {
            any_finite = true;
            let (n, kpower, nsig, rw) = gnu_scientific_d(x, digits);
            let neg_i = if n { 1 } else { 0 };
            let mut left = kpower + 1;
            if rw {
                left -= 1;
            }
            let sleft = neg_i + if left <= 0 { 1 } else { left };
            let right = nsig - left;
            if n {
                neg = 1;
            }
            rgt = rgt.max(right);
            mxl = mxl.max(left);
            mnl = mnl.min(left);
            mxsl = mxsl.max(sleft);
            mxns = mxns.max(nsig);
        }
    }
    if !any_finite {
        // All non-finite: width answers the widest sentinel alone.
        let mut w = 0i32;
        if naflag && w < 2 {
            w = 2;
        }
        if nanflag && w < 3 {
            w = 3;
        }
        if posinf && w < 3 {
            w = 3;
        }
        if neginf && w < 4 {
            w = 4;
        }
        return (w.max(0) as usize, 0, 0);
    }
    if rgt < 0 {
        rgt = 0;
    }
    if mxl < 0 {
        mxsl = 1 + neg;
    }
    let mut w_f = mxsl + rgt + if rgt != 0 { 1 } else { 0 };
    let mut e = if mxl > 100 || mnl <= -99 { 2 } else { 1 };
    let mut d = mxns - 1;
    let mut w = neg + if d > 0 { 1 } else { 0 } + d + 4 + e;
    if w_f <= w {
        // scipen = 0 exactly as the default print options pin.
        e = 0;
        w = w_f;
        d = rgt;
    }
    let _ = &mut w_f;
    let _ = &mut e;
    if naflag && w < 2 {
        w = 2;
    }
    if nanflag && w < 3 {
        w = 3;
    }
    if posinf && w < 3 {
        w = 3;
    }
    if neginf && w < 4 {
        w = 4;
    }
    (w.max(0) as usize, d.max(0) as usize, e)
}

/// GNU's EncodeReal0 exactly as printutils.c: fixed notation carrying
/// precisely d decimals — trailing zeros KEPT, the uniformity being the
/// point — or scientific notation with the C printf %#e shape: d decimal
/// digits, a signed exponent of at least two digits. Everything right-
/// justifies inside the width.
pub fn encode_real(x: f64, w: usize, d: usize, e: i32) -> String {
    let body = if x.is_nan() {
        if x.to_bits() == crate::object::NA_REAL_BITS {
            "NA".to_string()
        } else {
            "NaN".to_string()
        }
    } else if x.is_infinite() {
        if x > 0.0 { "Inf".to_string() } else { "-Inf".to_string() }
    } else if e != 0 {
        // C's %#w.de shape: mantissa with exactly d decimals — zeros
        // kept — then e, the sign, and at least two exponent digits.
        // Rust's {:.*e} rounding is correctly rounded even in subnormal
        // territory where manual scaling loses precision; the exponent
        // reshapes to printf form after.
        let x = if x == 0.0 { 0.0 } else { x };
        let raw = format!("{:.*e}", d, x);
        let (mantissa_part, exp_part) = raw.split_once('e').unwrap_or((raw.as_str(), "0"));
        let exp_value: i32 = exp_part.parse().unwrap_or(0);
        format!("{}e{}{:02}", mantissa_part, if exp_value < 0 { "-" } else { "+" }, exp_value.abs())
    } else {
        let x = if x == 0.0 { 0.0 } else { x };
        format!("{:.*}", d, x)
    };
    if body.len() >= w {
        body
    } else {
        format!("{}{}", " ".repeat(w - body.len()), body)
    }
}

/// GNU's coercion rendering exactly as StringFromReal: the scalar
/// formats through formatReal at the given digit count — 15 for
/// as.character — trailing zeros trimmed through the significant-digit
/// analysis rather than the fixed width.
pub fn format_real_scalar_d(v: f64, digits: i32) -> String {
    if v.is_nan() {
        return if v.to_bits() == crate::object::NA_REAL_BITS {
            "NA".to_string()
        } else {
            "NaN".to_string()
        };
    }
    if v.is_infinite() {
        return if v > 0.0 { "Inf".to_string() } else { "-Inf".to_string() };
    }
    let (w, d, e) = format_real_params_d(&[v], digits);
    encode_real(v, w, d, e).trim_start().to_string()
}

pub fn format_real(v: f64) -> String {
    if v.is_nan() {
        return if v.to_bits() == NA_REAL_BITS {
            "NA".to_string()
        } else {
            "NaN".to_string()
        };
    }
    if v.is_infinite() {
        return if v > 0.0 { "Inf".to_string() } else { "-Inf".to_string() };
    }
    if v == 0.0 {
        return "0".to_string();
    }
    // GNU format.c's formatReal exactly: fixed notation whenever its
    // width does not exceed scientific width plus scipen — a width
    // comparison, not an exponent threshold. digits=7 and scipen=0
    // are the pinned defaults.
    let (_neg, kpower, nsig) = scientific_parts(v);
    let left = kpower + 1;
    let right = nsig - left;
    let rgt = right.max(0);
    let _d = nsig - 1;
    if needs_scientific(v) {
        // Scientific exactly as GNU: nsig significant digits in the
        // mantissa, two-digit minimum exponent.
        let mantissa = v / 10f64.powi(kpower);
        // Rounding to nsig significant digits can carry into the next
        // power exactly as GNU — the exponent shifts with it.
        let mut mantissa_text = trim_fixed(mantissa, (nsig - 1).max(0) as usize);
        let mut kpower = kpower;
        if mantissa_text.parse::<f64>().unwrap_or(0.0).abs() >= 10.0 {
            mantissa_text = trim_fixed(mantissa / 10.0, (nsig - 1).max(0) as usize);
            kpower += 1;
        }
        let sign = if kpower < 0 { "-" } else { "+" };
        format!("{}e{}{:02}", mantissa_text, sign, kpower.abs())
    } else {
        trim_fixed(v, rgt as usize)
    }
}

/// GNU format.c's scientific(): (neg, kpower, nsig) with nsig the
/// lesser of digits=7 and the shortest round-trip significant count.
fn scientific_parts(v: f64) -> (i32, i32, i32) {
    let neg = if v < 0.0 { 1 } else { 0 };
    // GNU rounds to digits significant figures FIRST — carry-over
    // changes both the exponent and the significant count exactly as
    // 999999999999 rounding into 1e12 demonstrates.
    let abs = v.abs();
    let rough_exp = abs.log10().floor() as i32;
    let rounded: f64 = format!("{:.*e}", 6, abs)
        .parse()
        .unwrap_or(abs);
    let _ = rough_exp;
    let s = format!("{:e}", rounded);
    let (mantissa, exponent) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let kpower: i32 = exponent.parse().unwrap_or(0);
    let nsig_actual = mantissa.chars().filter(|c| c.is_ascii_digit()).count() as i32;
    let nsig = 7.min(nsig_actual).max(1);
    (neg, kpower, nsig)
}

/// Fixed-notation formatting with trailing zeros and a trailing decimal
/// point trimmed — GNU drops both: 2.0 prints as "2", 0.10 as "0.1".
fn trim_fixed(v: f64, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, v);
    if text.contains('.') {
        let trimmed = text.trim_end_matches('0').trim_end_matches('.');
        trimmed.to_string()
    } else {
        text
    }
}

/// The decimals a fixed-notation element actually uses after trailing-zero
/// trimming — the input to GNU's uniform-decimal computation.
/// One complex element's display text — real part, explicit imaginary
/// sign, magnitude, trailing i exactly as GNU's complex printing; an NA
/// in either part renders the whole element NA.
pub fn format_complex(z: crate::object::RComplex) -> String {
    if z.r.to_bits() == crate::object::NA_REAL_BITS
        || z.i.to_bits() == crate::object::NA_REAL_BITS
    {
        return "NA".to_string();
    }
    let sign = if z.i.is_sign_negative() && !z.i.is_nan() { "-" } else { "+" };
    format!("{}{}{}{}", format_real(z.r), sign, format_real(z.i.abs()), "i")
}

/// GNU's fixed-vs-scientific decision exactly as formatReal: fixed
/// whenever its width does not exceed scientific width (scipen = 0).
fn needs_scientific(v: f64) -> bool {
    if !v.is_finite() || v == 0.0 {
        return false;
    }
    let (neg, kpower, nsig) = scientific_parts(v);
    let left = kpower + 1;
    let sleft = neg + if left <= 0 { 1 } else { left };
    let right = nsig - left;
    let rgt = right.max(0);
    let w_f = sleft + rgt + i32::from(rgt != 0);
    let e = if left > 100 || left <= -99 { 2 } else { 1 };
    let d = nsig - 1;
    let w_e = neg + i32::from(d > 0) + d + 4 + e;
    w_f > w_e
}

pub(super) fn decimals_used(v: f64) -> Option<usize> {
    if v.is_nan() || v.is_infinite() || v == 0.0 {
        return Some(0);
    }
    if needs_scientific(v) {
        return None;
    }
    // Fixed-notation decimals exactly as formatReal's rgt — trailing
    // zeros trimmed after rendering at the computed precision.
    let (_, kpower, nsig) = scientific_parts(v);
    let left = kpower + 1;
    let rgt = (nsig - left).max(0) as usize;
    let text = format!("{:.*}", rgt, v);
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    Some(trimmed.split('.').nth(1).map(|s| s.len()).unwrap_or(0))
}

/// Fixed-notation formatting at an exact decimal count — no trimming,
/// since uniformity is the point.
pub(super) fn fixed_exact(v: f64, decimals: usize) -> String {
    format!("{:.*}", decimals, v)
}

