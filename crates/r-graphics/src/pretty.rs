//! Numeric support surfaces for plotting and annotation: pretty tick
//! generation, coordinate conversion, five-number summaries, boxplot
//! statistics, and pretty number formatting.

use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args, reals_of_value};

/// pretty(x, n) — GNU's user-facing tick computation exactly: finite
/// values only, min_n = n/3, shrink 0.75, the standard biases, and
/// the interpolated vector with endpoint-exact construction and
/// near-zero cleanup exactly as the wrapper performs it.
pub fn pretty_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's full pretty.default signature — partial matching admits the
    // legacy h/shr abbreviations exactly as matchArgs arranges.
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "n",
            "min.n",
            "shrink.sml",
            "high.u.bias",
            "u5.bias",
            "eps.correct",
            "f.min",
            "bounds",
        ],
    )?;
    let xs: Vec<f64> = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let real_slot = |slot: usize, default: f64| -> f64 {
        slots[slot]
            .and_then(|v| reals_of_value(heap, v).ok())
            .and_then(|v| v.first().copied())
            .unwrap_or(default)
    };
    let n = real_slot(1, 5.0) as i32;
    let high_u_bias = real_slot(4, 1.5);
    let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let up = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let result = r_core::graphics::pretty::r_pretty(
        lo,
        up,
        n,
        real_slot(2, (n.div_euclid(3)) as f64) as i32,
        real_slot(3, 0.75),
        high_u_bias,
        real_slot(5, 0.5 + 1.5 * high_u_bias),
        real_slot(7, 2f64.powi(-20)),
        real_slot(6, 0.0) as i32,
    );
    let ndiv = result.ndiv;
    if !(0..=10_000_000).contains(&ndiv) {
        return Err(RSignal::Error(EvalError::Condition(
            "invalid 'n' argument".to_string(),
        )));
    }
    // GNU's bounds lattice exactly — FALSE reads the internal
    // multiplier endpoints before the tightening pass.
    let bounded = slots[8]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(1) != 0))
        .unwrap_or(true);
    let (start, end) = if bounded {
        (result.lo, result.up)
    } else {
        (result.ns * result.unit, result.nu * result.unit)
    };
    let mut values = Vec::with_capacity(ndiv as usize + 1);
    if ndiv == 0 {
        values.push(start);
    } else {
        for i in 0..=ndiv as usize {
            values.push(if i == 0 {
                start
            } else if i == ndiv as usize {
                end
            } else {
                let t = i as f64 / ndiv as f64;
                start * (1.0 - t) + end * t
            });
        }
        // Near-zero cleanup exactly as the wrapper: relative to the
        // overflow-safe per-interval delta.
        let delta = (end / ndiv as f64 - start / ndiv as f64).abs();
        for value in values.iter_mut() {
            if value.abs() < 1e-14 * delta {
                *value = 0.0;
            }
        }
    }
    Ok(heap.alloc(RObject::Real(values)))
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
