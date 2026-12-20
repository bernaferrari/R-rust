use super::marshal::foreign_scalar_real;
use super::marshal::{
    int_arg, real_arg, replace_integer_prefix, replace_real_prefix, scalar_real_arg, string_arg,
};
use super::*;

/// C printf's `%g` significant-digit layout for the small set of finite and
/// non-finite values the Fortran trace helpers can print. Rust's scientific
/// formatter supplies the correctly rounded significant digits; the layout
/// below applies C's exponent threshold, zero trimming, and two-digit exponent.
pub(super) fn format_c_g(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        }
        .to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let precision = precision.max(1);
    let rendered = format!("{:.*e}", precision - 1, value);
    let Some((mantissa, exponent)) = rendered.split_once('e') else {
        return rendered;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let mantissa = mantissa.trim_start_matches(['-', '+']);
    let mut digits: String = mantissa
        .bytes()
        .filter(|&b| b != b'.')
        .map(char::from)
        .collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if negative { "-" } else { "" };
    if exponent < -4 || exponent >= precision as i32 {
        let mut out = String::new();
        out.push_str(sign);
        out.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!("e{exponent:+03}"));
        out
    } else {
        let decimal = exponent + 1;
        if decimal <= 0 {
            format!("{sign}0.{}{digits}", "0".repeat((-decimal) as usize))
        } else if decimal as usize >= digits.len() {
            format!(
                "{sign}{digits}{}",
                "0".repeat(decimal as usize - digits.len())
            )
        } else {
            let split = decimal as usize;
            format!("{sign}{}.{}", &digits[..split], &digits[split..])
        }
    }
}

fn padded(text: String, width: usize) -> String {
    if text.len() >= width {
        text
    } else {
        format!("{}{}", " ".repeat(width - text.len()), text)
    }
}

fn format_supsmu_trace(event: r_stats::supsmu::TraceEvent) -> String {
    match event {
        r_stats::supsmu::TraceEvent::Smooth {
            span,
            iper,
            variance,
            covariance,
        } => format!(
            "smooth(span={}, iper={:+2}) -> (var, cvar) = ({}, {})\n",
            padded(format_c_g(span, 6), 4),
            iper,
            format_c_g(variance, 6),
            format_c_g(covariance, 6)
        ),
        r_stats::supsmu::TraceEvent::Spline {
            df,
            gcvpen,
            ismethod,
            lambda,
            edf,
        } => format!(
            "spline(df={}, g.pen={}, ismeth.={:+2}) -> (lambda, edf) = ({}, {})\n",
            padded(format_c_g(df, 3), 5),
            padded(format_c_g(gcvpen, 6), 11),
            ismethod,
            format_c_g(lambda, 7),
            padded(format!("{edf:.2}"), 5)
        ),
    }
}

pub(super) fn smart_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "smart";
    if values.len() != 16 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 16));
    }

    // ppr.f's actual ABI is five integer dimensions, four double input
    // vectors, then the packed model/workspace extents and buffers. GNU's
    // registration carries no parameterTypes; these types come from the
    // pinned Fortran definition.
    let m = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let mu = foreign_dimension(heap, values, 1, SYMBOL, 1)?;
    let p = foreign_dimension(heap, values, 2, SYMBOL, 1)?;
    let q = foreign_dimension(heap, values, 3, SYMBOL, 1)?;
    let n = foreign_dimension(heap, values, 4, SYMBOL, 1)?;
    if mu > m {
        return Err(
            EvalError::Condition("number of ppr terms exceeds max.terms".to_string()).into(),
        );
    }
    let w = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let x = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let y = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let ww = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut smod = foreign_real_arg(heap, values, 9, SYMBOL)?;
    let nsmod = foreign_dimension(heap, values, 10, SYMBOL, 0)?;
    let mut sp = foreign_real_arg(heap, values, 11, SYMBOL)?;
    let nsp = foreign_dimension(heap, values, 12, SYMBOL, 0)?;
    let mut dp = foreign_real_arg(heap, values, 13, SYMBOL)?;
    let ndp = foreign_dimension(heap, values, 14, SYMBOL, 0)?;
    let mut edf = foreign_real_arg(heap, values, 15, SYMBOL)?;

    let multiply = |left: usize, right: usize| {
        left.checked_mul(right)
            .ok_or_else(|| EvalError::Condition("native dimension product overflow".to_string()))
    };
    let add = |left: usize, right: usize| {
        left.checked_add(right)
            .ok_or_else(|| EvalError::Condition("native dimension sum overflow".to_string()))
    };
    require_foreign_length(SYMBOL, 5, w.len(), n)?;
    require_foreign_length(SYMBOL, 6, x.len(), multiply(p, n)?)?;
    require_foreign_length(SYMBOL, 7, y.len(), multiply(q, n)?)?;
    require_foreign_length(SYMBOL, 8, ww.len(), q)?;
    let smod_need = add(
        q + 7 + multiply(m, add(add(p, q)?, multiply(2, n)?)?)?,
        15.min(m + 1),
    )?;
    require_foreign_length(SYMBOL, 9, smod.len(), smod_need)?;
    require_foreign_length(SYMBOL, 10, nsmod, smod_need)?;
    let sp_need = add(
        add(add(multiply(q, n)?, multiply(15, n)?)?, q)?,
        multiply(3, p)?,
    )?;
    require_foreign_length(SYMBOL, 11, sp.len(), sp_need)?;
    require_foreign_length(SYMBOL, 12, nsp, sp_need)?;
    let dp_need = add(p * (p + 1) / 2, multiply(6, p)?)?;
    require_foreign_length(SYMBOL, 13, dp.len(), dp_need)?;
    require_foreign_length(SYMBOL, 14, ndp, dp_need)?;
    require_foreign_length(SYMBOL, 15, edf.len(), m)?;
    for (index, data) in [(5, &w), (6, &x), (7, &y), (8, &ww)] {
        if data.iter().any(|value| !value.is_finite()) {
            return Err(EvalError::Condition(format!(
                "smart argument {} must contain only finite values",
                index + 1
            ))
            .into());
        }
    }

    let settings = heap.stats_fortran_common;
    let mut trace_events = Vec::new();
    let result = r_stats::smart::smart(
        settings,
        m,
        mu,
        p,
        q,
        n,
        &w,
        &x,
        &y,
        &ww,
        &mut smod,
        &mut sp,
        &mut dp,
        &mut edf,
        &mut trace_events,
    );
    for event in trace_events {
        heap.emit(&format_supsmu_trace(event));
    }
    result.map_err(EvalError::Condition)?;

    let updates = [
        (9, real_copyback(heap, values[9], smod)),
        (11, real_copyback(heap, values[11], sp)),
        (13, real_copyback(heap, values[13], dp)),
        (15, real_copyback(heap, values[15], edf)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn setppr_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "setppr";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let span = foreign_scalar_real(heap, values, 0, SYMBOL)?;
    let alpha = foreign_scalar_real(heap, values, 1, SYMBOL)?;
    let optlevel = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    let ism = foreign_scalar_integer(heap, values, 3, SYMBOL)?;
    let df = foreign_scalar_real(heap, values, 4, SYMBOL)?;
    let gcvpen = foreign_scalar_real(heap, values, 5, SYMBOL)?;
    heap.stats_fortran_common
        .setppr(span, alpha, optlevel, ism, df, gcvpen);
    foreign_copyback_result(heap, interner, tagged, values, &[])
}

pub(super) fn setsmu_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "setsmu";
    if values.len() != 1 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 1));
    }
    let trace = foreign_scalar_integer(heap, values, 0, SYMBOL)?;
    heap.stats_fortran_common.setsmu(trace);
    foreign_copyback_result(heap, interner, tagged, values, &[])
}

pub(super) fn supsmu_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "supsmu";
    if values.len() != 10 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 10));
    }

    // ppr.f's actual ABI is integer n, three double observation vectors,
    // integer iper, two double control scalars, and three double output
    // buffers. The registration object has no parameterTypes.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    require_foreign_length(SYMBOL, 1, x.len(), n)?;
    let y = foreign_real_arg(heap, values, 2, SYMBOL)?;
    let w = foreign_real_arg(heap, values, 3, SYMBOL)?;
    // The constant boundary returns before reading iper, span, alpha, sc, or
    // edf. GNU-valid constant neighbors may therefore pass zero-length unused
    // scalar slots; nonconstant data still requires genuine scalars.
    let constant_boundary = x[n - 1] <= x[0];
    let spline_boundary = !constant_boundary && heap.stats_fortran_common.ismethod != 0;
    let controls_unread = constant_boundary || spline_boundary;
    let integer_control = |index: usize| -> Result<i32, RSignal> {
        let data = foreign_integer_arg(heap, values, index, SYMBOL)?;
        if data.is_empty() && controls_unread {
            Ok(0)
        } else {
            require_foreign_length(SYMBOL, index, data.len(), 1)?;
            Ok(data[0])
        }
    };
    let real_control = |index: usize| -> Result<f64, RSignal> {
        let data = foreign_real_arg(heap, values, index, SYMBOL)?;
        if data.is_empty() && controls_unread {
            Ok(0.0)
        } else {
            require_foreign_length(SYMBOL, index, data.len(), 1)?;
            Ok(data[0])
        }
    };
    let iper = integer_control(4)?;
    let span = real_control(5)?;
    let alpha_data = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let alpha = if alpha_data.is_empty() && (controls_unread || span > 0.0) {
        0.0
    } else {
        require_foreign_length(SYMBOL, 6, alpha_data.len(), 1)?;
        alpha_data[0]
    };
    let mut smo = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let mut sc = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut edf = foreign_real_arg(heap, values, 9, SYMBOL)?;
    for (index, actual) in [(2, y.len()), (3, w.len()), (7, smo.len())] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    let common = heap.stats_fortran_common;
    let trace_events = r_stats::supsmu::supsmu_native(
        n, &x, &y, &w, iper, span, alpha, &mut smo, &mut sc, &mut edf, &common,
    )
    .map_err(|error| EvalError::Condition(error.to_string()))?;
    for event in trace_events {
        heap.emit(&format_supsmu_trace(event));
    }

    let updates = [
        (7, real_copyback(heap, values[7], smo)),
        (8, real_copyback(heap, values[8], sc)),
        (9, real_copyback(heap, values[9], edf)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn loess_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    use r_stats::loess_native::{Workspace, check_workspace};
    let validate = |n: usize, d: usize, x: &[f64], y: &[f64], queries: Option<(usize, &[f64])>| {
        if x.len() < n.saturating_mul(d)
            || y.len() < n
            || queries.is_some_and(|(m, xe)| xe.len() < m.saturating_mul(d))
        {
            return Err(EvalError::TypeError("invalid loess dimensions"));
        }
        Ok(())
    };
    let mut updates: Vec<(usize, ValueId)> = Vec::new();
    match symbol {
        "loess_raw" => {
            if values.len() != 24 {
                return Err(EvalError::TypeError("loess_raw expects 24 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let weights = real_arg(heap, values, 2);
            let robust = real_arg(heap, values, 3);
            let d = int_arg(heap, values, 4).max(1) as usize;
            let n = int_arg(heap, values, 5).max(0) as usize;
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 11);
            let surf = string_arg(heap, interner, values, 12);
            let setlf = int_arg(heap, values, 23) != 0;
            // The C entry receives span*cell in wv(2). loessf's driver keeps
            // the R-level control cell and performs that multiplication in its
            // ntol calculation, so recover the control value here.
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            validate(n, d, &x, &y, None)?;
            check_workspace(
                heap,
                n,
                d,
                if surf.starts_with("interpolate/") {
                    Workspace::Interpolate {
                        span,
                        predictions: 0,
                    }
                } else {
                    Workspace::Direct {
                        queries: n,
                        matrices: if surf.ends_with("/exact") { 3 } else { 1 },
                    }
                },
            )?;
            let out = r_stats::loess_native::raw(
                &y, &x, &weights, &robust, d, n, span, degree, cell, &surf, setlf,
            );
            if let Some(v) = out.fitted {
                updates.push((13, replace_real_prefix(heap, values[13], &v)));
            }
            if let Some(v) = out.parameter {
                updates.push((14, replace_integer_prefix(heap, values[14], &v)));
            }
            if let Some(v) = out.a {
                updates.push((15, replace_integer_prefix(heap, values[15], &v)));
            }
            if let Some(v) = out.xi {
                updates.push((16, replace_real_prefix(heap, values[16], &v)));
            }
            if let Some(v) = out.vert {
                updates.push((17, replace_real_prefix(heap, values[17], &v)));
            }
            if let Some(v) = out.vval {
                updates.push((18, replace_real_prefix(heap, values[18], &v)));
            }
            if let Some(v) = out.diagonal {
                updates.push((19, replace_real_prefix(heap, values[19], &v)));
            }
            if let Some(v) = out.trl {
                updates.push((20, replace_real_prefix(heap, values[20], &[v])));
            }
            if let Some(v) = out.delta1 {
                updates.push((21, replace_real_prefix(heap, values[21], &[v])));
            }
            if let Some(v) = out.delta2 {
                updates.push((22, replace_real_prefix(heap, values[22], &[v])));
            }
        }
        "loess_dfit" => {
            if values.len() != 13 {
                return Err(EvalError::TypeError("loess_dfit expects 13 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let d = int_arg(heap, values, 9).max(1) as usize;
            let n = int_arg(heap, values, 10).max(0) as usize;
            let m = int_arg(heap, values, 11).max(0) as usize;
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Direct {
                    queries: m,
                    matrices: 1,
                },
            )?;
            let fit = r_stats::loess_native::dfit(&y, &x, &xe, &weights, span, degree, d, n, m);
            updates.push((12, replace_real_prefix(heap, values[12], &fit)));
        }
        "loess_dfitse" => {
            if values.len() != 16 {
                return Err(EvalError::TypeError("loess_dfitse expects 16 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let family = int_arg(heap, values, 5);
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let d = int_arg(heap, values, 11).max(1) as usize;
            let n = int_arg(heap, values, 12).max(0) as usize;
            let m = int_arg(heap, values, 13).max(0) as usize;
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Direct {
                    queries: m,
                    matrices: 2,
                },
            )?;
            let (fit, l) = r_stats::loess_native::dfitse(
                &y, &x, &xe, &weights, &robust, family, span, degree, d, n, m,
            );
            updates.push((14, replace_real_prefix(heap, values[14], &fit)));
            updates.push((15, replace_real_prefix(heap, values[15], &l)));
        }
        "loess_ifit" => {
            if values.len() != 8 {
                return Err(EvalError::TypeError("loess_ifit expects 8 arguments").into());
            }
            let parameter: Vec<i32> = strict_integer_vector(heap, values[0]).unwrap_or_default();
            let a: Vec<i32> = strict_integer_vector(heap, values[1]).unwrap_or_default();
            let xi = real_arg(heap, values, 2);
            let vert = real_arg(heap, values, 3);
            let vval = real_arg(heap, values, 4);
            let m = int_arg(heap, values, 5).max(0) as usize;
            let xe = real_arg(heap, values, 6);
            let fit = r_stats::loess_native::ifit(&parameter, &a, &xi, &vert, &vval, &xe, m)
                .ok_or_else(|| {
                    EvalError::Condition("invalid or corrupted loess object".to_string())
                })?;
            updates.push((7, replace_real_prefix(heap, values[7], &fit)));
        }
        "loess_ise" => {
            if values.len() != 15 {
                return Err(EvalError::TypeError("loess_ise expects 15 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 9);
            let d = int_arg(heap, values, 10).max(1) as usize;
            let n = int_arg(heap, values, 11).max(0) as usize;
            let m = int_arg(heap, values, 12).max(0) as usize;
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            validate(n, d, &x, &y, Some((m, &xe)))?;
            check_workspace(
                heap,
                n,
                d,
                Workspace::Interpolate {
                    span,
                    predictions: m,
                },
            )?;
            let l = r_stats::loess_native::ise(&y, &x, &xe, &weights, span, degree, cell, d, n, m);
            // loess_ise leaves fit untouched and writes only L (argument 14).
            updates.push((14, replace_real_prefix(heap, values[14], &l)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn loess_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    let mut updates = Vec::new();
    match symbol {
        "lowesw" => {
            if values.len() != 4 {
                return Err(EvalError::TypeError("lowesw expects 4 arguments").into());
            }
            let resid = real_arg(heap, values, 0);
            let robust = r_stats::loessf::lowesw(&resid);
            updates.push((2, replace_real_prefix(heap, values[2], &robust)));
        }
        "lowesp" => {
            if values.len() != 7 {
                return Err(EvalError::TypeError("lowesp expects 7 arguments").into());
            }
            let y = real_arg(heap, values, 1);
            let fitted = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let pseudo = r_stats::loessf::lowesp(&y, &fitted, &weights, &robust);
            updates.push((6, replace_real_prefix(heap, values[6], &pseudo)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn kernsmooth_linbin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("linbin expects 7 arguments").into());
    }
    let invalid = || EvalError::TypeError("invalid linbin input");
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid)?;
    let length = int_arg(heap, values, 1);
    let lower = scalar_real_arg(heap, values, 2);
    let upper = scalar_real_arg(heap, values, 3);
    let count = int_arg(heap, values, 4);
    let truncate = int_arg(heap, values, 5);
    if length < 0
        || length as usize != x.len()
        || count < 2
        || vector_length(heap, values[6]) != Some(count as usize)
        || !matches!(truncate, 0 | 1)
    {
        return Err(invalid().into());
    }
    heap.check_allocation(count as usize, size_of::<f64>())?;
    let mut result = vec![0.0; count as usize];
    kernsmooth_linbin_kernel(&x, lower, upper, truncate != 0, &mut result).ok_or_else(invalid)?;
    let bins = heap.alloc(RObject::Real(result));
    foreign_copyback_result(heap, interner, tagged, values, &[(6, bins)])
}

/// Apply KernSmooth's linear binning kernel to a caller-owned output buffer.
///
/// This is a safe Rust translation of linbin.f from KernSmooth 2.23-27.
/// Copyright (C) 1995 M. P. Wand. Unlimited use and distribution.
fn kernsmooth_linbin_kernel(
    values: &[f64],
    lower: f64,
    upper: f64,
    truncate: bool,
    bins: &mut [f64],
) -> Option<()> {
    let count = bins.len();
    if count < 2 || !values.iter().all(|value| value.is_finite()) {
        return None;
    }
    let delta = (upper - lower) / (count - 1) as f64;
    if !delta.is_finite() || delta <= 0.0 {
        return None;
    }

    bins.fill(0.0);
    let countf = count as f64;
    for &value in values {
        let location = (value - lower) / delta + 1.0;
        if location >= 1.0 && location < countf {
            let index = location as usize;
            let fraction = location - index as f64;
            bins[index - 1] += 1.0 - fraction;
            bins[index] += fraction;
        } else if !truncate {
            bins[if location < 1.0 { 0 } else { count - 1 }] += 1.0;
        }
    }
    Some(())
}

#[cfg(test)]
mod linbin_tests {
    use super::kernsmooth_linbin_kernel;

    #[test]
    fn linbin_splits_mass_between_neighboring_bins() {
        let mut bins = [99.0; 5];
        assert_eq!(
            kernsmooth_linbin_kernel(&[0.375], 0.0, 1.0, true, &mut bins),
            Some(())
        );
        assert_eq!(bins, [0.0, 0.5, 0.5, 0.0, 0.0]);
    }

    #[test]
    fn linbin_places_exact_grid_points_in_their_bin() {
        let mut bins = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin_kernel(&[0.5], 0.0, 1.0, true, &mut bins),
            Some(())
        );
        assert_eq!(bins, [0.0, 0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn linbin_truncates_or_accumulates_outside_values() {
        let mut truncated = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin_kernel(&[-1.0, 2.0], 0.0, 1.0, true, &mut truncated),
            Some(())
        );
        assert_eq!(truncated, [0.0; 5]);

        let mut kept = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin_kernel(&[-1.0, 2.0], 0.0, 1.0, false, &mut kept),
            Some(())
        );
        assert_eq!(kept, [1.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn linbin_rejects_invalid_input_without_touching_bins() {
        let mut bins = [7.0; 5];
        assert_eq!(
            kernsmooth_linbin_kernel(&[0.4], 1.0, 1.0, true, &mut bins),
            None
        );
        assert_eq!(
            kernsmooth_linbin_kernel(&[f64::NAN], 0.0, 1.0, true, &mut bins),
            None
        );
        assert_eq!(
            kernsmooth_linbin_kernel(&[0.4], 0.0, 1.0, true, &mut bins[..1]),
            None
        );
        assert_eq!(bins, [7.0; 5]);
    }
}
