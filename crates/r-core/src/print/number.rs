//! Real and complex scalar formatting — GNU's format.c width, precision,
//! and notation machinery.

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
        1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09, 1e10, 1e11, 1e12, 1e13, 1e14,
        1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
    ];
    if DIGITS >= 16 {
        // GNU's format_via_sprintf exactly as format.c: beyond DBL_DIG the
        // integer alpha lattice exceeds the 53-bit mantissa, so kpower and
        // nsig read off the correctly-rounded %#.*e rendering instead —
        // the significant count scanning the last nonzero decimal digit,
        // the exponent carrying the rounding exactly as printf arranges.
        let rendered = format!("{:.*e}", (DIGITS - 1) as usize, r);
        let epos = rendered.find('e').unwrap_or(rendered.len());
        let kpower: i32 = rendered[epos + 1..].parse().unwrap_or(0);
        let bytes = rendered.as_bytes();
        let mut nsig = 1;
        for i in (2..=DIGITS as usize).rev() {
            if i < bytes.len() && bytes[i] != b'0' {
                nsig = i as i32;
                break;
            }
        }
        return (neg, kpower, nsig, false);
    }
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
    // GNU rounds alpha with nearbyint — half-to-even exactly as the IEEE
    // default rounding mode arranges — not the half-away f64::round.
    let mut alpha = r_prec.round_ties_even();
    let mut nsig = DIGITS;
    for _ in 1..=DIGITS {
        alpha /= 10.0;
        if alpha == alpha.floor() {
            nsig -= 1;
        } else {
            break;
        }
    }
    if nsig == 0 && DIGITS > 0 {
        nsig = 1;
        kp += 1;
    }
    let kpower = kp + DIGITS - 1;
    let right = (digits - kpower).clamp(0, 22) as usize;
    let roundingwidens = (1..=22).contains(&kpower) && r < TBL[kpower as usize] - 0.5 / TBL[right];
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
    format_real_params_with_scipen(vals, digits, 0)
}

fn format_real_params_with_scipen(vals: &[f64], digits: i32, scipen: i32) -> (usize, usize, i32) {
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
                if crate::object::is_na_real(x) {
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
    if w_f <= w.saturating_add(scipen) {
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
        if crate::object::is_na_real(x) {
            "NA".to_string()
        } else {
            "NaN".to_string()
        }
    } else if x.is_infinite() {
        if x > 0.0 {
            "Inf".to_string()
        } else {
            "-Inf".to_string()
        }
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
        format!(
            "{}e{}{:02}",
            mantissa_part,
            if exp_value < 0 { "-" } else { "+" },
            exp_value.abs()
        )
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
    format_real_scalar_with_scipen(v, digits, 0)
}

pub fn format_real_scalar_with_scipen(v: f64, digits: i32, scipen: i32) -> String {
    if v.is_nan() {
        return if crate::object::is_na_real(v) {
            "NA".to_string()
        } else {
            "NaN".to_string()
        };
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "Inf".to_string()
        } else {
            "-Inf".to_string()
        };
    }
    let (w, d, e) = format_real_params_with_scipen(&[v], digits, scipen);
    encode_real(v, w, d, e).trim_start().to_string()
}

/// GNU's per-element scalar rendering exactly as EncodeElement0: the
/// element formats through the formatReal width lattice at digits=7 —
/// the single shared machinery carrying GNU's denormal-aware exponent
/// analysis and the correctly-rounded digit generation. A dedicated
/// manual-scaling implementation once lived here; its mantissa division
/// by 10^kpower underflowed in subnormal territory, rendering the
/// "infe-311" corruption — the shared lattice is the fix exactly as
/// printutils.c's printf-driven arrangement arranges.
pub fn format_real(v: f64) -> String {
    format_real_scalar_d(v, 7)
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
    let rounded: f64 = format!("{:.*e}", 6, abs).parse().unwrap_or(abs);
    let _ = rough_exp;
    let s = format!("{:e}", rounded);
    let (mantissa, exponent) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let kpower: i32 = exponent.parse().unwrap_or(0);
    let nsig_actual = mantissa.chars().filter(|c| c.is_ascii_digit()).count() as i32;
    let nsig = 7.min(nsig_actual).max(1);
    (neg, kpower, nsig)
}

/// One complex element's display text — real part, explicit imaginary
/// sign, magnitude, trailing i exactly as GNU's complex printing; an NA
/// in either part renders the whole element NA.
pub fn format_complex(z: crate::object::RComplex) -> String {
    format_complex_scalar_d(z, 7)
}

pub fn format_complex_scalar_d(z: crate::object::RComplex, digits: i32) -> String {
    format_complex_scalar_with_scipen(z, digits, 0)
}

pub fn format_complex_scalar_with_scipen(
    z: crate::object::RComplex,
    digits: i32,
    scipen: i32,
) -> String {
    if crate::object::is_na_real(z.r) || crate::object::is_na_real(z.i) {
        return "NA".to_string();
    }
    let sign = if z.i < 0.0 { "-" } else { "+" };
    let real = format_real_scalar_with_scipen(z.r, digits, scipen);
    let imag = format_real_scalar_with_scipen(z.i.abs(), digits, scipen);
    format!("{real}{sign}{imag}i")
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

#[cfg(test)]
mod tests {
    use super::*;

    /// GNU R's actual bit patterns for subnormal literals — R's own
    /// Rstrtod misrounds a few subnormals by one or two ulp and rport's
    /// parser replicates the lattice bug-for-bug, so the doubles reaching
    /// the formatting machinery carry these exact bits. Expected strings
    /// are byte-copied from Rscript 4.6.2 output.
    const SUBNORMAL_CASES: &[(u64, &str, &str, &str)] = &[
        // (bits, format_real digits=7, scalar digits=15, scalar digits=7)
        (
            0x0000000000000001,
            "4.940656e-324",
            "4.94065645841247e-324",
            "4.940656e-324",
        ),
        (
            0x0000000000000002,
            "9.881313e-324",
            "9.88131291682493e-324",
            "9.881313e-324",
        ),
        (
            0x00000075d04938f4,
            "2.5e-312",
            "2.49999999999863e-312",
            "2.5e-312",
        ),
        (
            0x000012688b70e62b,
            "1e-310",
            "9.99999999999997e-311",
            "1e-310",
        ),
        (
            0x000730d67819e8d1,
            "1e-308",
            "9.99999999999999e-309",
            "1e-308",
        ),
        (0x000fd1d7d505cd00, "2.2e-308", "2.2e-308", "2.2e-308"),
    ];

    #[test]
    fn subnormal_scalars_match_gnu() {
        for &(bits, d7, d15, scalar7) in SUBNORMAL_CASES {
            let v = f64::from_bits(bits);
            assert_eq!(format_real(v), d7, "format_real bits={bits:#x}");
            assert_eq!(
                format_real_scalar_d(v, 15),
                d15,
                "scalar_d15 bits={bits:#x}"
            );
            assert_eq!(
                format_real_scalar_d(v, 7),
                scalar7,
                "scalar_d7 bits={bits:#x}"
            );
            let neg = -v;
            assert_eq!(
                format_real(neg),
                format!("-{d7}"),
                "neg format_real bits={bits:#x}"
            );
        }
    }

    #[test]
    fn subnormal_wide_digits_match_gnu() {
        // GNU's format_via_sprintf lattice at digits >= 16 — correctly-
        // rounded significant counts byte-compared against Rscript print.
        let v = f64::from_bits(0x00000075d04938f4u64); // 2.5e-312
        assert_eq!(format_real_scalar_d(v, 17), "2.4999999999986337e-312");
        assert_eq!(format_real_scalar_d(v, 22), "2.499999999998633681806e-312");
        let dmin = f64::from_bits(1u64); // 4.94e-324 denormal minimum
        assert_eq!(format_real_scalar_d(dmin, 17), "4.9406564584124654e-324");
    }

    #[test]
    fn normal_scalars_unchanged() {
        // The conformance-pinned surface: ordinary magnitudes render
        // exactly as they did before the subnormal correction.
        assert_eq!(format_real(0.1), "0.1");
        assert_eq!(format_real(1.5), "1.5");
        assert_eq!(format_real(1.0 / 3.0), "0.3333333");
        assert_eq!(format_real(100000.0), "1e+05");
        assert_eq!(format_real(1e300), "1e+300");
        assert_eq!(format_real(1e-300), "1e-300");
        assert_eq!(format_real(-0.0), "0");
        assert_eq!(
            format_real_scalar_d(std::f64::consts::PI, 15),
            "3.14159265358979"
        );
        assert_eq!(format_real_scalar_d(1.0 / 3.0, 15), "0.333333333333333");
        assert_eq!(
            format_real_scalar_d(std::f64::consts::PI, 22),
            "3.141592653589793115998"
        );
    }

    #[test]
    fn scalar_sweep_agrees_with_lattice() {
        // format_real is format_real_scalar_d at digits=7 exactly — the
        // sweep pins the delegation across magnitudes and bit patterns.
        let mut samples: Vec<f64> = Vec::new();
        for e in -308i32..=308 {
            for m in [1.0, 1.5, 2.5, 9.99, 3.333333, 1.23456789, 5.000001] {
                samples.push(m * 10f64.powi(e));
                samples.push(-m * 10f64.powi(e));
            }
        }
        let mut state = 0x9e3779b97f4a7c15u64;
        for _ in 0..20000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let bits = state & !(0x7ffu64 << 52) | ((state >> 8) & 0x7ff) << 52;
            let v = f64::from_bits(bits);
            if v.is_finite() && v != 0.0 {
                samples.push(v);
            }
        }
        for v in samples {
            assert_eq!(format_real(v), format_real_scalar_d(v, 7), "v={v:e}");
        }
    }
}
