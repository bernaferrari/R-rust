use super::*;

/// GNU's formatReal scientific-determination lattice exactly as format.c —
/// per element computing the decimal exponent and significant-digit count
/// under the print-digits cap exactly as the alpha arrangement arranges.
/// Returns (negative, kpower, nsig, roundingwidens).
fn format_scientific_params(x: f64, digits: usize) -> (bool, i32, usize, bool) {
    // GNU format.c's scientific() exactly on the double-precision aarch64
    // lattice: exact power-table scaling where possible, the denormal-safe
    // (r * 1e303) / 10^(kp+303) rearrangement below the normal range,
    // nearbyint's ties-to-even alpha rounding, and the sprintf lattice once
    // the requested precision exceeds the double mantissa. The earlier
    // naive r/10^kp division underflowed for subnormals and produced the
    // "infe-311" mantissa corruption.
    const TBL: [f64; 23] = [
        1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09, 1e10, 1e11, 1e12, 1e13, 1e14,
        1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
    ];
    const KP_MAX: i32 = 22;
    if x == 0.0 {
        return (false, 0, 1, false);
    }
    let neg = x < 0.0;
    let r = x.abs();
    let dig = digits as i32;
    if dig >= 16 {
        // format_via_sprintf: read the exponent and last nonzero digit off
        // the correctly-rounded %#.*e rendering exactly as GNU does once
        // digits exceeds DBL_DIG.
        let rendered = format!("{:.*e}", (dig - 1) as usize, r);
        let epos = rendered.find('e').unwrap_or(rendered.len());
        let kpower: i32 = rendered[epos + 1..].parse().unwrap_or(0);
        let bytes = rendered.as_bytes();
        let mut nsig = 1usize;
        for i in (2..=dig as usize).rev() {
            if i < bytes.len() && bytes[i] != b'0' {
                nsig = i;
                break;
            }
        }
        return (neg, kpower, nsig, false);
    }
    let mut kp = r.log10().floor() as i32 - dig + 1;
    let mut r_prec = r;
    if kp.abs() <= KP_MAX {
        if kp >= 0 {
            r_prec /= TBL[kp as usize];
        } else {
            r_prec *= TBL[(-kp) as usize];
        }
    } else if kp <= -308 {
        r_prec = (r_prec * 1e303) / 10f64.powi(kp + 303);
    } else {
        r_prec /= 10f64.powi(kp);
    }
    if r_prec < TBL[(dig - 1) as usize] {
        r_prec *= 10.0;
        kp -= 1;
    }
    let mut alpha = r_prec.round_ties_even();
    let mut nsig = digits;
    for _ in 1..=digits {
        alpha /= 10.0;
        if alpha == alpha.floor() {
            nsig -= 1;
        } else {
            break;
        }
    }
    let mut kp2 = kp;
    if nsig == 0 && digits > 0 {
        nsig = 1;
        kp2 += 1;
    }
    let kpower = kp2 + dig - 1;
    // roundingwidens exactly as the fuzz arrangement.
    let mut rgt = dig - kpower;
    rgt = rgt.clamp(0, KP_MAX);
    let fuzz = 0.5 / TBL[rgt as usize];
    let roundingwidens = kpower > 0 && kpower <= KP_MAX && r < TBL[kpower as usize] - fuzz;
    (neg, kpower, nsig, roundingwidens)
}

/// GNU's formatReal vector arrangement exactly as format.c — deciding the
/// fixed-versus-scientific lattice by width comparison, fixed winning ties
/// exactly as the scipen arrangement arranges. Returns (width, decimals,
/// scientific_exp_digits) with scientific_exp_digits zero for fixed.
/// Return arrangement: (width, decimals, exp_digits, fixed_width,
/// fixed_decimals) — the scientific triple riding exp_digits nonzero and
/// the fixed pair feeding forced arrangements exactly as format.c arranges.
pub(in crate::primitives) fn format_real_vector_params(
    xs: &[f64],
    digits: usize,
    nsmall: usize,
    scipen: i32,
) -> (usize, usize, i32, usize, usize) {
    let mut neg = false;
    let mut mnl = i32::MAX;
    let mut mxl = i32::MIN;
    let mut rgt = i32::MIN;
    let mut mxsl = i32::MIN;
    let mut mxns = i32::MIN;
    for &x in xs {
        if !x.is_finite() {
            continue;
        }
        let (neg_i, kpower, nsig, rw) = format_scientific_params(x, digits);
        let mut left = kpower + 1;
        if rw {
            left -= 1;
        }
        let sleft = (neg_i as i32) + if left <= 0 { 1 } else { left };
        let right = nsig as i32 - left;
        if neg_i {
            neg = true;
        }
        if right > rgt {
            rgt = right;
        }
        if left > mxl {
            mxl = left;
        }
        if left < mnl {
            mnl = left;
        }
        if sleft > mxsl {
            mxsl = sleft;
        }
        if nsig as i32 > mxns {
            mxns = nsig as i32;
        }
    }
    if digits == 0 {
        rgt = 0;
    }
    if mxl < 0 {
        mxsl = 1 + neg as i32;
    }
    if rgt < 0 {
        rgt = 0;
    }
    let w_f = mxsl + rgt + if rgt != 0 { 1 } else { 0 };
    let e = if mxl > 100 || mnl <= -99 { 2 } else { 1 };
    if mxns == i32::MIN {
        return (0, 0, 0, 0, 0);
    }
    let mut d = mxns - 1;
    let neg_i = neg as i32;
    let w_e = neg_i + if d > 0 { 1 } else { 0 } + d + 4 + e;
    // Both arrangements answering exactly as the format.c lattice — the
    // fixed pair riding the nsmall adjustment exactly as GNU arranges.
    let mut fixed_rgt = rgt;
    let mut fixed_wf = w_f;
    if nsmall as i32 > fixed_rgt {
        fixed_rgt = nsmall as i32;
        fixed_wf = mxsl + fixed_rgt + if fixed_rgt != 0 { 1 } else { 0 };
    }
    if w_f <= w_e + scipen {
        (
            fixed_wf as usize,
            fixed_rgt as usize,
            0,
            fixed_wf as usize,
            fixed_rgt as usize,
        )
    } else {
        let w = neg_i + if d > 0 { 1 } else { 0 } + d + 4 + e;
        if d < 0 {
            d = 0;
        }
        (
            w as usize,
            d as usize,
            e,
            fixed_wf as usize,
            fixed_rgt as usize,
        )
    }
}

pub(in crate::primitives) fn format_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_formatinfo exactly — format.info(x, digits,
    // nsmall) positional: digits NULL keeps R_print.digits at
    // the seven-default, anything outside 1..=22 is GNU's
    // invalid-digits error, nsmall outside 0..=20 the invalid
    // nsmall one. Real input answers the width/digits/exponent
    // triple exactly as formatReal's fixed-versus-scientific
    // arrangement; complex its re/im pair; other atomic vectors
    // the single maximum width; anything else GNU's atomic-only
    // error.
    fn scientific(x: f64, digits: i32) -> (i32, i32, i32, bool) {
        // GNU's scientific() exactly — neg, kpower, nsig and the
        // roundingwidens flag, the double-precision branch
        // matching GNU's aarch64 build where long double
        // carries no extra precision.
        const TBL: [f64; 23] = [
            1e00, 1e01, 1e02, 1e03, 1e04, 1e05, 1e06, 1e07, 1e08, 1e09, 1e10, 1e11, 1e12, 1e13,
            1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
        ];
        const KP_MAX: i32 = 22;
        if x == 0.0 {
            return (0, 0, 1, false);
        }
        let neg = if x < 0.0 { 1 } else { 0 };
        let r = x.abs();
        if digits >= 16 {
            // format_via_sprintf for beyond-double precision:
            // parse the %#.*e rendering exactly as GNU.
            let d = digits as usize;
            let rendered = format!("{:.*e}", d - 1, r);
            let epos = rendered.find('e').unwrap_or(rendered.len());
            let kpower: i32 = rendered[epos + 1..].parse().unwrap_or(0);
            let mantissa = &rendered[..epos];
            let mut nsig = d as i32;
            let digits_part: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
            for i in (2..=d as i32).rev() {
                let idx = i as usize - 1;
                if idx < digits_part.len() && digits_part.as_bytes()[idx] != b'0' {
                    nsig = i;
                    break;
                }
                if i == 2 {
                    nsig = 1;
                }
            }
            return (neg, kpower, nsig, false);
        }
        let mut kp = r.log10().floor() as i32 - digits + 1;
        let mut r_prec = r;
        if kp.abs() <= KP_MAX {
            if kp >= 0 {
                r_prec /= TBL[kp as usize];
            } else {
                r_prec *= TBL[(-kp) as usize];
            }
        } else if kp <= -308 {
            r_prec = (r_prec * 1e303) / 10f64.powi((kp + 303).min(308));
        } else {
            r_prec /= 10f64.powi(kp);
        }
        if digits >= 1 && (digits as usize) <= TBL.len() && r_prec < TBL[(digits - 1) as usize] {
            r_prec *= 10.0;
            kp -= 1;
        }
        let mut alpha = r_prec.round_ties_even();
        let mut nsig = digits;
        for _ in 1..=digits {
            alpha /= 10.0;
            if alpha == alpha.floor() {
                nsig -= 1;
            } else {
                break;
            }
        }
        if nsig == 0 && digits > 0 {
            nsig = 1;
            kp += 1;
        }
        let kpower = kp + digits - 1;
        let mut rgt = digits - kpower;
        rgt = rgt.clamp(0, KP_MAX);
        let fuzz = 0.5 / TBL[rgt as usize];
        let roundingwidens = kpower > 0 && kpower <= KP_MAX && r < TBL[kpower as usize] - fuzz;
        (neg, kpower, nsig, roundingwidens)
    }
    fn format_real_widths(
        vals: &[f64],
        nsmall: i32,
        digits_opt: i32,
        na_width: i32,
        scipen: i32,
    ) -> (i32, i32, i32) {
        // GNU's formatReal exactly — the fixed-versus-scientific
        // trade with the exact mxsl/rgt/mxns accumulation.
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
        for &v in vals {
            let finite = v.is_finite();
            if !finite {
                if r_core::object::is_na_real(v) {
                    naflag = true;
                } else if v.is_nan() {
                    nanflag = true;
                } else if v > 0.0 {
                    posinf = true;
                } else {
                    neginf = true;
                }
            } else {
                let (neg_i, kpower, nsig, roundingwidens) = scientific(v, digits_opt);
                let mut left = kpower + 1;
                if roundingwidens {
                    left -= 1;
                }
                let sleft = neg_i + if left <= 0 { 1 } else { left };
                let right = nsig - left;
                if neg_i != 0 {
                    neg = 1;
                }
                if right > rgt {
                    rgt = right;
                }
                if left > mxl {
                    mxl = left;
                }
                if left < mnl {
                    mnl = left;
                }
                if sleft > mxsl {
                    mxsl = sleft;
                }
                if nsig > mxns {
                    mxns = nsig;
                }
            }
        }
        if digits_opt == 0 {
            rgt = 0;
        }
        if mxl < 0 {
            mxsl = 1 + neg;
        }
        if rgt < 0 {
            rgt = 0;
        }
        let mut w_f = mxsl + rgt + i32::from(rgt != 0);
        let mut e = if mxl > 100 || mnl <= -99 { 2 } else { 1 };
        let mut d;
        let mut w;
        if mxns != i32::MIN {
            d = mxns - 1;
            w = neg + i32::from(d > 0) + d + 4 + e;
            if w_f <= w + scipen {
                e = 0;
                if nsmall > rgt {
                    rgt = nsmall;
                    w_f = mxsl + rgt + i32::from(rgt != 0);
                }
                d = rgt;
                w = w_f;
            }
        } else {
            w = 0;
            d = 0;
            e = 0;
        }
        if naflag && w < na_width {
            w = na_width;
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
        (w, d, e)
    }
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let x = operands[0];
    let mut digits = lookup_option(heap, interner, "digits")
        .and_then(|value| numeric_vector(heap, value).first().copied())
        .filter(|d| d.is_finite())
        .map(|d| d as i32)
        .unwrap_or(7)
        .clamp(1, 22);
    if operands[1] != ValueId::NIL {
        let dv = numeric_vector(heap, operands[1])
            .first()
            .copied()
            .unwrap_or(f64::NAN);
        if dv.is_nan() || dv < 1.0 || dv > 22.0 {
            return Err(EvalError::Condition("invalid 'digits' argument".to_string()).into());
        }
        digits = dv as i32;
    }
    let nsv = numeric_vector(heap, operands[2])
        .first()
        .copied()
        .unwrap_or(f64::NAN);
    if nsv.is_nan() || nsv < 0.0 || nsv > 20.0 {
        return Err(EvalError::Condition("invalid 'nsmall' argument".to_string()).into());
    }
    let nsmall = nsv as i32;
    let na_width = 2i32;
    let scipen = lookup_option(heap, interner, "scipen")
        .and_then(|value| numeric_vector(heap, value).first().copied())
        .filter(|d| d.is_finite())
        .map(|d| d as i32)
        .unwrap_or(0);
    let nchar_len = |s: &str| s.chars().count() as i32;
    let widths: Vec<i32> = match heap.object(x) {
        Some(RObject::Logical(vals)) => {
            let mut w = 1i32;
            for &v in vals {
                if v == r_core::object::NA_INTEGER {
                    if w < na_width {
                        w = na_width;
                    }
                } else if v != 0 && w < 4 {
                    w = 4;
                } else if v == 0 && w < 5 {
                    w = 5;
                    break;
                }
            }
            vec![w]
        }
        Some(RObject::Integer(vals)) => {
            let mut w = 1i32;
            for &v in vals {
                if v == r_core::object::NA_INTEGER {
                    if w < na_width {
                        w = na_width;
                    }
                } else {
                    w = w.max(v.to_string().len() as i32);
                }
            }
            vec![w]
        }
        Some(RObject::Real(vals)) => {
            let (w, d, e) = format_real_widths(vals, nsmall, digits, na_width, scipen);
            vec![w, d, e]
        }
        Some(RObject::Complex(vals)) => {
            // GNU's formatComplex arrangement — the real parts
            // formatting exactly as formatReal, the imaginary
            // parts magnitude-wise with the sign position extra.
            let re: Vec<f64> = vals.iter().map(|c| c.r).collect();
            let im_abs: Vec<f64> = vals
                .iter()
                .map(|c| {
                    if r_core::object::is_na_real(c.i) {
                        c.i
                    } else if c.i.is_nan() {
                        f64::NAN
                    } else {
                        c.i.abs()
                    }
                })
                .collect();
            let (w, d, e) = format_real_widths(&re, nsmall, digits, na_width, scipen);
            let (wi, di, ei) = format_real_widths(&im_abs, nsmall, digits, na_width, scipen);
            vec![w, d, e, wi, di, ei]
        }
        Some(RObject::String(vals)) => {
            let mut w = 0i32;
            for s in vals {
                let text = interner.string_text(*s);
                if text != "\0NA" && text != "__NA__" {
                    w = w.max(nchar_len(text));
                }
            }
            vec![w]
        }
        Some(RObject::Raw(_)) => vec![2],
        _ => {
            return Err(EvalError::Condition("atomic vector arguments only".to_string()).into());
        }
    };
    Ok(heap.alloc(RObject::Integer(widths)))
}
