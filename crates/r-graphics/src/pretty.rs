//! Numeric support surfaces for plotting and annotation: pretty tick
//! generation, coordinate conversion, five-number summaries, boxplot
//! statistics, and pretty number formatting.

use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_args, eval_matched_args, first_real, reals_of_value};

/// `.Internal(pretty(l, u, n, min.n, shrink.sml, biases, eps.correct, bounds))`
/// — GNU util.c's worker contract exactly. The user-facing generic and
/// pretty.default are base-R closures; this primitive returns the worker's
/// endpoint list, never the interpolated tick vector.
pub fn pretty_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 8)?;
    let invalid = |name: &str| {
        RSignal::Error(EvalError::Condition(format!("invalid '{name}' argument")))
    };
    let lo = first_real(heap, operands[0]).map_err(|_| invalid("l"))?;
    if !lo.is_finite() {
        return Err(invalid("l"));
    }
    let up = first_real(heap, operands[1]).map_err(|_| invalid("u"))?;
    if !up.is_finite() {
        return Err(invalid("u"));
    }
    let n = first_real(heap, operands[2]).map_err(|_| invalid("n"))? as i32;
    if n < 0 {
        return Err(invalid("n"));
    }
    let min_n = first_real(heap, operands[3]).map_err(|_| invalid("min.n"))? as i32;
    if min_n < 0 || min_n > n {
        return Err(invalid("min.n"));
    }
    let shrink_sml = first_real(heap, operands[4]).map_err(|_| invalid("shrink.sml"))?;
    if !shrink_sml.is_finite() || shrink_sml <= 0.0 {
        return Err(invalid("shrink.sml"));
    }
    let biases = reals_of_value(heap, operands[5]).map_err(RSignal::from)?;
    let high_u_bias = biases.first().copied().unwrap_or(f64::NAN);
    if !high_u_bias.is_finite() || high_u_bias < 0.0 {
        return Err(invalid("high.u.bias"));
    }
    let u5_bias = biases.get(1).copied().unwrap_or(f64::NAN);
    if !u5_bias.is_finite() || u5_bias < 0.0 {
        return Err(invalid("u5.bias"));
    }
    let f_min = biases.get(2).copied().unwrap_or(f64::NAN);
    if !f_min.is_finite() || f_min <= 0.0 {
        return Err(invalid("f.min"));
    }
    let eps_correct = first_real(heap, operands[6]).map_err(|_| {
        RSignal::Error(EvalError::Condition(
            "'eps.correct' must be 0, 1, or 2".to_string(),
        ))
    })? as i32;
    if !(0..=2).contains(&eps_correct) {
        return Err(RSignal::Error(EvalError::Condition(
            "'eps.correct' must be 0, 1, or 2".to_string(),
        )));
    }
    let bounded = match heap.object(operands[7]) {
        Some(RObject::Logical(values)) if !values.is_empty() => values[0],
        Some(RObject::Integer(values)) if !values.is_empty() => values[0],
        Some(RObject::Real(values)) if !values.is_empty() => values[0] as i32,
        _ => r_core::object::NA_INTEGER,
    };
    if bounded == r_core::object::NA_INTEGER {
        return Err(RSignal::Error(EvalError::Condition(
            "'bounds' must be TRUE or FALSE".to_string(),
        )));
    }
    let result = r_core::graphics::pretty::r_pretty(
        lo,
        up,
        n,
        min_n,
        shrink_sml,
        high_u_bias,
        u5_bias,
        f_min,
        eps_correct,
    );
    let scalar_real = |heap: &mut Heap, value: f64| heap.alloc(RObject::Real(vec![value]));
    let n_value = heap.alloc(RObject::Integer(vec![result.ndiv]));
    if bounded != 0 {
        let l_value = scalar_real(heap, result.lo);
        let u_value = scalar_real(heap, result.up);
        r_core::prim::named_list(
            heap,
            interner,
            vec![("l", l_value), ("u", u_value), ("n", n_value)],
        )
    } else {
        let ns_value = scalar_real(heap, result.ns);
        let nu_value = scalar_real(heap, result.nu);
        let unit_value = scalar_real(heap, result.unit);
        r_core::prim::named_list(
            heap,
            interner,
            vec![
                ("ns", ns_value),
                ("nu", nu_value),
                ("n", n_value),
                ("unit", unit_value),
            ],
        )
    }
}

/// grconvertX/grconvertY(value, from, to) — GNU's coordinate query
/// exactly as far as user and device reach: user maps through the
/// plot-region conversion, device is raster units with the y-down
/// flip already inside. Other units remain unwired pending the full
/// GMapUnits ladder.
pub fn grconvert_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    x_axis: bool,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "from", "to"])?;
    let values = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let unit_name = |slot: usize| -> String {
        match slots[slot].and_then(|v| match heap.object(v) {
            Some(RObject::String(values)) => {
                values.first().map(|s| interner.string_text(*s).to_string())
            }
            _ => None,
        }) {
            Some(text) => text,
            None => "user".to_string(),
        }
    };
    let from = unit_name(1);
    let to = unit_name(2);
    let converted: Vec<f64> = values
        .iter()
        .map(|v| {
            if !v.is_finite() {
                return *v;
            }
            // user → device exactly as the primitive conversion; the
            // inverse divides back through the same linear map.
            let usr = match heap.graphics.query("usr") {
                Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
                _ => vec![0.0, 1.0, 0.0, 1.0],
            };
            let plot = heap.graphics.layout.regions().plot;
            let (lo_u, hi_u, lo_d, hi_d) = if x_axis {
                (usr[0], usr[1], plot[0], plot[2])
            } else {
                // y grows upward in user space, downward in raster —
                // device bottom pairs with user low exactly as the
                // conversion flips.
                (usr[2], usr[3], plot[3], plot[1])
            };
            let height = heap.graphics.layout.device_size().1;
            let user_to_dev = |u: f64| lo_d + (u - lo_u) / (hi_u - lo_u) * (hi_d - lo_d);
            match (from.as_str(), to.as_str()) {
                ("user", "device") => {
                    if x_axis {
                        user_to_dev(*v)
                    } else {
                        height - user_to_dev(*v)
                    }
                }
                ("device", "user") => {
                    let dev = if x_axis { *v } else { height - *v };
                    lo_u + (dev - lo_d) / (hi_d - lo_d) * (hi_u - lo_u)
                }
                _ => *v,
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(converted)))
}

/// prettyNum(x, big.mark, big.interval, decimal.mark) — GNU's mark
/// insertion core: the integer part grouped from the right every
/// big.interval digits, decimal point replaced exactly.
pub fn prettynum_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "big.mark",
            "big.interval",
            "small.mark",
            "small.interval",
            "decimal.mark",
        ],
    )?;
    let big_mark = match slots[1].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => String::new(),
    };
    let interval = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(3.0) as usize;
    let decimal_mark = match slots[5].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => ".".to_string(),
    };
    let input = slots[0].unwrap_or(ValueId::NIL);
    // Character input passes through the mark insertion exactly as
    // GNU; numeric input formats first.
    let raw: Vec<String> = match heap.object(input).cloned() {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect(),
        _ => {
            let xs = reals_of_value(heap, input).map_err(RSignal::from)?;
            xs.iter().map(|x| r_core::print::format_real(*x)).collect()
        }
    };
    let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
    for text in &raw {
        let trimmed = text.trim();
        // Split at the decimal point exactly as GNU's integer/fraction
        // separation, preserving sign and exponent untouched.
        let (mantissa, exponent) = match trimmed.find(['e', 'E']) {
            Some(pos) => (&trimmed[..pos], &trimmed[pos..]),
            None => (trimmed, ""),
        };
        let (int_part, frac_part) = match mantissa.find('.') {
            Some(pos) => (&mantissa[..pos], Some(&mantissa[pos + 1..])),
            None => (mantissa, None),
        };
        let (sign, digits) = if let Some(stripped) = int_part.strip_prefix('-') {
            ("-", stripped)
        } else {
            ("", int_part)
        };
        // Group from the right every interval digits exactly as GNU.
        let mut grouped = String::new();
        if !big_mark.is_empty() && digits.len() > interval && interval > 0 {
            let first = digits.len() % interval;
            let mut pos = 0;
            if first > 0 {
                grouped.push_str(&digits[..first]);
                pos = first;
                if pos < digits.len() {
                    grouped.push_str(&big_mark);
                }
            }
            while pos < digits.len() {
                grouped.push_str(&digits[pos..(pos + interval).min(digits.len())]);
                pos += interval;
                if pos < digits.len() {
                    grouped.push_str(&big_mark);
                }
            }
        } else {
            grouped.push_str(digits);
        }
        let mut result = format!("{}{}", sign, grouped);
        if let Some(frac) = frac_part {
            result.push_str(&decimal_mark);
            result.push_str(frac);
        }
        result.push_str(exponent);
        out.push(interner.intern_string(&result));
    }
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::String(out)))
}

/// GNU fivenum: n4 = floor((n+3)/2)/2, indices c(1, n4, (n+1)/2,
/// n+1-n4, n), averaged floor/ceiling pairs exactly.
pub fn fivenum_values(xs: &[f64]) -> Vec<f64> {
    let mut sorted: Vec<f64> = xs.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    if n == 0 {
        return vec![f64::NAN; 5];
    }
    let n4 = ((n + 3) / 2) as f64 / 2.0;
    let nf = n as f64;
    let d = [1.0, n4, (nf + 1.0) / 2.0, nf + 1.0 - n4, nf];
    d.iter()
        .map(|&di| {
            // R indices are 1-based; the fractional index averages its
            // floor and ceiling exactly as GNU.
            let lo = sorted[(di.floor() as usize).saturating_sub(1).min(n - 1)];
            let hi = sorted[(di.ceil() as usize).saturating_sub(1).min(n - 1)];
            0.5 * (lo + hi)
        })
        .collect()
}

pub fn fivenum_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "na.rm"])?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let xs: Vec<f64> = reals_of_value(heap, input)
        .map_err(RSignal::from)?
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    let result = heap.alloc(RObject::Real(fivenum_values(&xs)));
    heap.eval.visible = true;
    Ok(result)
}

/// boxplot.stats(x, coef, do.conf, do.out) — GNU's grDevices calc.R
/// exactly: fivenum hinges, coef*iqr fences, whisker extension to
/// in-fence range, the 1.58/sqrt(n) confidence interval, outlier
/// extraction.
pub fn boxplot_stats_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "coef", "do.conf", "do.out"],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let xs: Vec<f64> = reals_of_value(heap, input).map_err(RSignal::from)?;
    let finite: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    let n = finite.len();
    let coef = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.5);
    let mut stats = fivenum_values(&finite);
    let iqr = stats[3] - stats[1];
    let mut out: Vec<f64> = Vec::new();
    if coef != 0.0 && iqr.is_finite() {
        let lo_fence = stats[1] - coef * iqr;
        let hi_fence = stats[3] + coef * iqr;
        let mut in_fence: Vec<f64> = Vec::new();
        for &x in &finite {
            if x < lo_fence || x > hi_fence {
                out.push(x);
            } else {
                in_fence.push(x);
            }
        }
        if !out.is_empty() && !in_fence.is_empty() {
            stats[0] = in_fence.iter().copied().fold(f64::INFINITY, f64::min);
            stats[4] = in_fence.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        }
    }
    let conf_lo = stats[2] - 1.58 * iqr / (n as f64).sqrt();
    let conf_hi = stats[2] + 1.58 * iqr / (n as f64).sqrt();
    let stats_obj = heap.alloc(RObject::Real(stats));
    let n_obj = heap.alloc(RObject::Real(vec![n as f64]));
    let conf_obj = heap.alloc(RObject::Real(vec![conf_lo, conf_hi]));
    let out_obj = heap.alloc(RObject::Real(out));
    let list = heap.alloc(RObject::List(vec![stats_obj, n_obj, conf_obj, out_obj]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["stats", "n", "conf", "out"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let with_names = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    heap.eval.visible = true;
    Ok(with_names)
}
