//! GNU's axis-scale arithmetic shared by the graphics package and
//! grDevices: `GEPretty` (engine.c), `GLPretty`/`GAxisPars`
//! (main/graphics.c), `GScale` (library/graphics/src/graphics.c) and
//! `CreateAtVector` (main/plot.c). Floating-point operation order is
//! transliterated verbatim: the stored `usr`/`xaxp` values are
//! byte-pinned by `par()` queries.

const DBL_EPSILON: f64 = f64::EPSILON;
const DBL_MAX: f64 = f64::MAX;
const DBL_MIN: f64 = f64::MIN_POSITIVE;

/// C's `%g` (precision 6).
pub fn c_format_g(x: f64) -> String {
    c_format_g_wp(x, 0, 6)
}

/// C's `%W.Pg`: width-padded general format with P significant digits.
pub fn c_format_g_wp(x: f64, width: usize, precision: usize) -> String {
    let body = if x.is_nan() {
        "nan".to_string()
    } else if x.is_infinite() {
        if x < 0.0 { "-inf" } else { "inf" }.to_string()
    } else {
        let p = precision.max(1);
        let probe = format!("{:.*e}", p - 1, x);
        let epos = probe.rfind('e').unwrap_or(probe.len());
        let exp: i32 = probe[epos + 1..].parse().unwrap_or(0);
        let strip = |text: String| -> String {
            if text.contains('.') {
                text.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                text
            }
        };
        if exp < -4 || exp >= p as i32 {
            let mantissa = strip(probe[..epos].to_string());
            let sign = if exp < 0 { '-' } else { '+' };
            format!("{mantissa}e{sign}{:02}", exp.abs())
        } else {
            let decimals = (p as i32 - 1 - exp).max(0) as usize;
            strip(format!("{x:.decimals$}"))
        }
    };
    format!("{body:>width$}")
}

/// GNU's Rexp10 — `pow(10., x)`.
fn rexp10(x: f64) -> f64 {
    10f64.powf(x)
}

/// GEPretty (engine.c): linear-scale tick coverage.
pub fn ge_pretty(
    lo: &mut f64,
    up: &mut f64,
    ndiv: &mut i32,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    if *ndiv <= 0 {
        return Err(format!("invalid axis extents [GEPretty(.,.,n={})", *ndiv));
    }
    if !lo.is_finite() || !up.is_finite() {
        return Err(format!(
            "non-finite axis extents [GEPretty({},{}, n={})]",
            c_format_g(*lo),
            c_format_g(*up),
            *ndiv
        ));
    }
    let res = super::pretty::r_pretty(*lo, *up, *ndiv, 1, 0.25, 0.8, 1.7, 1.125, 2);
    if let Some((cell, adjusted)) = res.cell_warning {
        let (size, action) = if cell < adjusted {
            ("small", "increased")
        } else {
            ("large", "decreased")
        };
        warnings.push(format!(
            "R_pretty(): very {size} range 'cell'={}, {action} to {}",
            c_format_g_wp(cell, 0, 3),
            c_format_g(adjusted)
        ));
    }
    let mut ns = res.ns;
    let mut nu = res.nu;
    *ndiv = res.ndiv;
    let unit = res.unit;
    const ROUNDING_EPS: f64 = 1e-10;
    if nu >= ns + 1.0 {
        let mut modified = false;
        if ns * unit < *lo - ROUNDING_EPS * unit {
            ns += 1.0;
            modified = true;
        }
        if nu > ns + 1.0 && nu * unit > *up + ROUNDING_EPS * unit {
            nu -= 1.0;
            modified = true;
        }
        if modified {
            *ndiv = (nu - ns) as i32;
        }
    }
    *lo = ns * unit;
    *up = nu * unit;
    Ok(())
}

/// GLPretty (main/graphics.c): log-scale tick coverage setup.
pub fn gl_pretty(
    ul: &mut f64,
    uh: &mut f64,
    n: &mut i32,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    const LPR_SMALL: i32 = 2;
    const LPR_MEDIUM: i32 = 3;
    let dl = *ul;
    let dh = *uh;
    let mut p1 = dl.log10().ceil() as i32;
    let mut p2 = dh.log10().floor() as i32;
    if p2 <= p1 && dh / dl > 10.0 {
        p1 = (dl.log10() - 0.5).ceil() as i32;
        p2 = (dh.log10() + 0.5).floor() as i32;
    }
    if p2 <= p1 {
        ge_pretty(ul, uh, n, warnings)?;
        *n = -*n;
    } else {
        *ul = rexp10(f64::from(p1));
        *uh = rexp10(f64::from(p2));
        *n = if p2 - p1 <= LPR_SMALL {
            3
        } else if p2 - p1 <= LPR_MEDIUM {
            2
        } else {
            1
        };
    }
    Ok(())
}

/// GAxisPars (main/graphics.c): `(usr range, n) -> (axp range, n)`.
/// `axis` is only consulted for the small-range warning; 0 suppresses
/// it exactly as grDevices' `.axisPars()`. Warnings are appended.
pub fn g_axis_pars(
    min: &mut f64,
    max: &mut f64,
    n: &mut i32,
    log: bool,
    axis: i32,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    const EPS_FAC_2: f64 = 16.0;
    let swap = *min > *max;
    if swap {
        std::mem::swap(min, max);
    }
    let min_o = *min;
    let max_o = *max;
    if log {
        if *max > 308.0 {
            *max = 308.0;
            if *min > *max {
                *min = *max;
            }
        }
        if *min < -307.0 {
            *min = -307.0;
            if *max < *min {
                *max = *min;
            }
        }
        *min = rexp10(*min);
        *max = rexp10(*max);
        gl_pretty(min, max, n, warnings)?;
    } else {
        ge_pretty(min, max, n, warnings)?;
    }
    let t = max.abs().max(min.abs());
    let mut tf = if t > 1.0 {
        (t * DBL_EPSILON) * EPS_FAC_2
    } else {
        (t * EPS_FAC_2) * DBL_EPSILON
    };
    if tf == 0.0 {
        tf = DBL_MIN;
    }
    if (*max - *min).abs() <= tf {
        if axis != 0 {
            warnings.push(format!(
                "axis({}, *): range of values ({}) is small wrt |M| = {} --> not pretty()",
                axis,
                c_format_g_wp((*max - *min).abs(), 5, 2),
                c_format_g_wp(t, 7, 2)
            ));
        }
        *min = min_o;
        *max = max_o;
        let eps = 0.005 * (*max - *min);
        *min += eps;
        *max -= eps;
        if log {
            *min = rexp10(*min);
            *max = rexp10(*max);
        }
        *n = 1;
    }
    if swap {
        std::mem::swap(min, max);
    }
    Ok(())
}

/// The coordinate state one GScale call establishes for one axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisScale {
    /// `usr` in data units (10^logusr on log axes).
    pub usr: [f64; 2],
    /// `logusr` — only meaningful on log axes.
    pub logusr: [f64; 2],
    /// `xaxp`/`yaxp` as GAxisPars leaves them.
    pub axp: [f64; 3],
}

/// GScale (library/graphics/src/graphics.c): the default axis
/// information for one axis given the data limits, `lab` count, axis
/// style and log flag. Warnings are appended in emission order.
pub fn g_scale(
    mut min: f64,
    mut max: f64,
    axis: i32,
    n: i32,
    style: char,
    log: bool,
    warnings: &mut Vec<String>,
) -> Result<AxisScale, String> {
    const EPS_FAC_1: f64 = 16.0;
    if log {
        min = min.log10();
        max = max.log10();
    }
    if !min.is_finite() || !max.is_finite() {
        warnings.push(format!(
            "nonfinite axis={} limits [GScale({},{},..); log={}] -- corrected now",
            axis,
            c_format_g(min),
            c_format_g(max),
            if log { "TRUE" } else { "F" }
        ));
        if log {
            if !min.is_finite() {
                min = if min < 0.0 { -320.0 } else { 308.254715559 };
            }
            if !max.is_finite() {
                max = if max < 0.0 { -320.0 } else { 308.254715559 };
            }
        } else {
            if !min.is_finite() {
                min = 0.45 * if min < 0.0 { -DBL_MAX } else { DBL_MAX };
            }
            if !max.is_finite() {
                max = 0.45 * if max < 0.0 { -DBL_MAX } else { DBL_MAX };
            }
        }
    }
    let mut temp = max.abs().max(min.abs());
    if temp == 0.0 {
        min = -1.0;
        max = 1.0;
    } else {
        let mut tf = if temp > 1.0 {
            (temp * DBL_EPSILON) * EPS_FAC_1
        } else {
            (temp * EPS_FAC_1) * DBL_EPSILON
        };
        if tf == 0.0 {
            tf = DBL_MIN;
        }
        if (max - min).abs() < tf {
            temp *= if min == max { 0.4 } else { 1e-2 };
            min -= temp;
            max += temp;
        }
    }
    match style {
        'r' => {
            temp = if temp > 100.0 {
                0.04 * max - 0.04 * min
            } else {
                0.04 * (max - min)
            };
            if !log {
                let d = min - temp;
                min = if d.is_finite() {
                    d
                } else if d < 0.0 {
                    -DBL_MAX
                } else {
                    DBL_MAX
                };
                let d = max + temp;
                max = if d.is_finite() {
                    d
                } else if d < 0.0 {
                    -DBL_MAX
                } else {
                    DBL_MAX
                };
            } else {
                min -= temp;
                max += temp;
            }
        }
        'i' => {}
        other => return Err(format!("axis style \"{other}\" unimplemented")),
    }
    let mut tmp2 = 0.0;
    if log {
        temp = rexp10(min);
        if temp == 0.0 {
            temp = 1.01 * DBL_MIN;
            min = temp.log10();
        }
        if max >= 308.25035 {
            tmp2 = 0.99 * DBL_MAX;
            max = tmp2.log10();
        } else {
            tmp2 = rexp10(max);
        }
    }
    let (usr, logusr) = if log {
        ([temp, tmp2], [min, max])
    } else {
        ([min, max], [0.0, 0.0])
    };
    let mut n = n;
    g_axis_pars(&mut min, &mut max, &mut n, log, axis, warnings)?;
    Ok(AxisScale {
        usr,
        logusr,
        axp: [min, max, f64::from(n)],
    })
}

/// CreateAtVector (main/plot.c): default tick locations for axis().
/// `usr` is in data units (10^usr for log axes).
pub fn create_at_vector(
    axp_in: [f64; 3],
    usr: [f64; 2],
    nint: i32,
    logflag: bool,
    warnings: &mut Vec<String>,
) -> Result<Vec<f64>, String> {
    let mut axp = axp_in;
    const SMALL_F: f64 = 100.0;
    let mut at: Vec<f64>;
    if !logflag || axp[2] < 0.0 {
        let n = (axp[2].abs() + 0.25) as usize;
        let dn = (n.max(1)) as f64;
        let mut rng = axp[1] - axp[0];
        at = vec![0.0; n + 1];
        if !rng.is_finite() {
            let at_ = axp[0] / dn;
            rng = axp[1] / dn - at_;
            let small = rng.abs() / SMALL_F;
            let n2 = n / 2;
            for (i, slot) in at.iter_mut().enumerate().take(n2 + 1) {
                let a_i = axp[0] + (i as f64) * rng;
                *slot = if a_i.abs() < small { 0.0 } else { a_i };
            }
            for i2 in 0..(n - n2) {
                let i = n - i2;
                let a_i = axp[1] - (i2 as f64) * rng;
                at[i] = if a_i.abs() < small { 0.0 } else { a_i };
            }
        } else {
            let small = rng.abs() / SMALL_F / dn;
            for (i, slot) in at.iter_mut().enumerate() {
                let a_i = axp[0] + ((i as f64) / dn) * rng;
                *slot = if a_i.abs() < small { 0.0 } else { a_i };
            }
        }
    } else {
        let mut reversed = false;
        let mut umin = usr[0];
        let mut umax = usr[1];
        let mode = (axp[2] + 0.5) as i32;
        if umin > umax {
            reversed = axp[0] > axp[1];
            if reversed {
                umin = usr[1];
                umax = usr[0];
                axp.swap(0, 1);
            }
        }
        let fuzz_lo = 1.0 - 1e-12;
        if (umin * fuzz_lo).abs() > 0.0 {
            umin *= fuzz_lo;
        }
        let fuzz_hi = 1.0 + 1e-12;
        if (umax * fuzz_hi).abs() <= DBL_MAX {
            umax *= fuzz_hi;
        }
        let mut dn = axp[0];
        if dn <= 0.0 {
            return Err(format!(
                "CreateAtVector [log-axis()]: axp[0] = {} < 0!",
                c_format_g(dn)
            ));
        }
        if dn < DBL_MIN {
            warnings.push(format!(
                "CreateAtVector [log-axis()]: small axp[0] = {}",
                c_format_g(dn)
            ));
        }
        at = Vec::new();
        match mode {
            1 => {
                let i = (axp[1].log10().floor() - axp[0].log10().ceil() + 0.25) as i32;
                let mut ne = if nint > 0 { i / nint } else { 1 };
                let l10_max = umax.log10();
                let d0_exp = l10_max - dn.log10();
                if ne < 1 {
                    ne = 1;
                } else {
                    while ne > 1 && f64::from(nint) * f64::from(ne) > d0_exp {
                        ne -= 1;
                    }
                }
                let k = 1 + ne / 308;
                if k > 1 {
                    ne = k * (ne / k);
                }
                let d1 = d0_exp - f64::from(nint) * f64::from(ne);
                let mut d0 = dn;
                if d1 > 5.0 {
                    d0 = dn * rexp10((d1 / 2.0).floor());
                }
                let rng = rexp10(f64::from(ne) / f64::from(k));
                dn = d0;
                while dn < umax {
                    at.push(dn);
                    for _ in 0..k {
                        dn *= rng;
                    }
                }
                if at.is_empty() {
                    return Err(
                        "log - axis(), 'at' creation, _LARGE_ range: invalid {xy}axp or par"
                            .to_string(),
                    );
                }
            }
            2 => {
                if 0.5 * dn >= umin {
                    at.push(0.5 * dn);
                }
                loop {
                    if dn > umax {
                        break;
                    }
                    at.push(dn);
                    if 5.0 * dn > umax {
                        break;
                    }
                    at.push(5.0 * dn);
                    dn *= 10.0;
                }
                if at.is_empty() {
                    return Err(
                        "log - axis(), 'at' creation, _MEDIUM_ range: invalid {xy}axp or par"
                            .to_string(),
                    );
                }
            }
            3 => {
                if 0.2 * dn >= umin {
                    at.push(0.2 * dn);
                }
                if 0.5 * dn >= umin {
                    at.push(0.5 * dn);
                }
                loop {
                    if dn > umax {
                        break;
                    }
                    at.push(dn);
                    if 2.0 * dn > umax {
                        break;
                    }
                    at.push(2.0 * dn);
                    if 5.0 * dn > umax {
                        break;
                    }
                    at.push(5.0 * dn);
                    dn *= 10.0;
                }
                if at.is_empty() {
                    return Err(
                        "log - axis(), 'at' creation, _SMALL_ range: invalid {xy}axp or par"
                            .to_string(),
                    );
                }
            }
            _ => {
                return Err(format!(
                    "log - axis(), 'at' creation: INVALID {{xy}}axp[3] = {}",
                    c_format_g(axp[2])
                ));
            }
        }
        if reversed {
            at.reverse();
        }
    }
    Ok(at)
}
