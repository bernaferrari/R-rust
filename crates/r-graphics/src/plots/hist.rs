//! Histogram binning and plotting (`hist`) plus break-selection helpers.

use crate::axis::axis_primitive;
use crate::drawing::rect_primitive;
use crate::par::{plot_new_primitive, plot_window_primitive, raw_plot_xy_exprs, raw_tagged_args};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args_dots, reals_of_value};

/// GNU's `%g` at the default precision for the breaks warning text: six
/// significant digits, scientific outside [1e-4, 1e6).
fn gnu_g6(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    if !(-4..6).contains(&exponent) {
        let mantissa = value / 10f64.powi(exponent);
        let mut text = format!("{mantissa:.5}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        format!(
            "{text}e{}{:02}",
            if exponent < 0 { '-' } else { '+' },
            exponent.abs()
        )
    } else {
        let decimals = (5 - exponent).max(0) as usize;
        let mut text = format!("{value:.decimals$}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        text
    }
}

/// hist.default's scalar-breaks path: the validity check, the > 1e6 clamp
/// warning, then pretty(range(x), n = breaks, min.n = 1).
fn scalar_break_vector(
    heap: &mut Heap,
    xlo: f64,
    xhi: f64,
    count: f64,
) -> Result<Vec<f64>, EvalError> {
    if !count.is_finite() || count < 1.0 {
        return Err(EvalError::Condition(
            "invalid number of 'breaks'".to_string(),
        ));
    }
    let mut count = count;
    if count > 1e6 {
        let message = format!("'breaks = {}' is too large and set to 1e6", gnu_g6(count));
        r_math::error::warn_message_to(&message, &mut heap.math.warnings);
        count = 1e6;
    }
    let result = r_core::graphics::pretty::r_pretty(
        xlo,
        xhi,
        count as i32,
        1,
        0.75,
        1.5,
        0.5 + 1.5 * 1.5,
        2f64.powi(-20),
        0,
    );
    let ndiv = result.ndiv;
    Ok((0..=ndiv.max(0) as usize)
        .map(|i| {
            let t = i as f64 / ndiv.max(1) as f64;
            result.lo * (1.0 - t) + result.up * t
        })
        .collect())
}

/// hist.default's character-breaks path: match.arg(tolower(breaks), ...)
/// then the nclass.* closure over the finite input, answering the count.
fn nclass_break_count(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    xs: &[f64],
    caller_env: ValueId,
) -> Result<f64, RSignal> {
    const CHOICES: [&str; 4] = ["sturges", "fd", "freedman-diaconis", "scott"];
    let choice = if CHOICES.contains(&text) {
        text
    } else {
        let hits: Vec<&'static str> = CHOICES
            .iter()
            .copied()
            .filter(|choice| choice.starts_with(text))
            .collect();
        match hits.as_slice() {
            [only] => *only,
            _ => {
                let quoted: Vec<String> = CHOICES
                    .iter()
                    .map(|c| format!("\u{201c}{c}\u{201d}"))
                    .collect();
                return Err(EvalError::Condition(format!(
                    "'arg' should be one of {}",
                    quoted.join(", ")
                ))
                .into());
            }
        }
    };
    let function = match choice {
        "sturges" => "nclass.Sturges",
        "fd" | "freedman-diaconis" => "nclass.FD",
        _ => "nclass.scott",
    };
    let symbol = interner.intern_symbol(function);
    let binding = heap
        .packages
        .package_registry
        .get("grDevices")
        .and_then(|ns| r_core::env::lookup_in_frame(heap, *ns, symbol))
        .ok_or_else(|| {
            RSignal::from(EvalError::Condition(format!(
                "grDevices::{function} is unavailable"
            )))
        })?;
    let fun = force_if_promise(heap, interner, binding.value)?;
    let xvec = heap.alloc(RObject::Real(xs.to_vec()));
    let arg = heap.alloc(RObject::Promise {
        expr: xvec,
        env: ValueId::NIL,
        value: xvec,
    });
    let args = heap.alloc(RObject::Pairlist {
        car: arg,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car: fun,
        cdr: args,
        tag: ValueId::NIL,
    });
    let result = eval(heap, interner, call, caller_env)?;
    let result = force_if_promise(heap, interner, result)?;
    Ok(reals_of_value(heap, result)
        .ok()
        .and_then(|values| values.first().copied())
        .unwrap_or(f64::NAN))
}

/// hist(x, breaks, freq, probability, include.lowest, right, fuzz, plot)
/// — GNU's hist.default data path exactly: Sturges through pretty with
/// min.n=1, the diddle fuzz adjustment, boundary binning, densities
/// over un-fuzzed widths — then the plot.histogram composition for
/// plot=TRUE.
pub fn hist_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // xname captures the raw expression exactly as deparse1(substitute).
    let raw = raw_tagged_args(heap, interner, args);
    let (x_expr, _) = raw_plot_xy_exprs(heap, &raw);
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "breaks",
            "freq",
            "probability",
            "include.lowest",
            "right",
            "fuzz",
            "density",
            "angle",
            "col",
            "border",
            "main",
            "xlim",
            "ylim",
            "xlab",
            "ylab",
            "axes",
            "plot",
            "labels",
            "nclass",
            "warn.unused",
        ],
    )?;
    let xname = x_expr
        .map(|expr| r_core::print::deparse(heap, interner, expr))
        .unwrap_or_else(|| "x".to_string());
    let input = slots[0].unwrap_or(ValueId::NIL);
    let xs: Vec<f64> = reals_of_value(heap, input)
        .map_err(RSignal::from)?
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    let n = xs.len();
    // GNU's length check exactly: empty input is only invalid when the
    // breakpoints themselves derive from the data — explicit breaks of
    // any form carry the zero-count lattice with NaN densities.
    let explicit_breaks = slots[1].is_some();
    if n == 0 && !explicit_breaks {
        return Err(EvalError::TypeError("invalid length(x)").into());
    }
    let xlo = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let xhi = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    // Break resolution exactly as GNU: explicit vector, scalar count
    // through pretty with min.n=1, or the Sturges default.
    let mut use_br = false;
    // GNU's function breaks exactly: the closure evaluates ONCE over the
    // finite input, its sorted numeric answer becoming the breakpoints —
    // invalid answers error, never fall back.
    let mut function_breaks: Option<Vec<f64>> = None;
    if let Some(b) = slots[1]
        && matches!(heap.object(b), Some(RObject::Closure { .. }))
    {
        let xvec = heap.alloc(RObject::Real(xs.clone()));
        let node = heap.alloc(RObject::Pairlist {
            car: xvec,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let applied = match heap.object(b).cloned() {
            Some(RObject::Closure {
                formals, body, env, ..
            }) => r_core::eval::apply_closure_public(
                heap, interner, formals, body, env, node, caller_env,
            )?,
            _ => {
                return Err(
                    EvalError::Condition("invalid 'breaks' specification".to_string()).into(),
                );
            }
        };
        let applied = force_if_promise(heap, interner, applied)?;
        let mut vals = reals_of_value(heap, applied).map_err(RSignal::from)?;
        vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        function_breaks = Some(vals);
    }
    let mut int_breaks: Option<Vec<i32>> = None;
    let mut breaks: Vec<f64> = if let Some(vals) = function_breaks {
        use_br = true;
        vals
    } else {
        match slots[1] {
            Some(b) => {
                if let Some(RObject::Integer(ints)) = heap.object(b)
                    && ints.len() > 1
                {
                    let mut sorted = ints.clone();
                    sorted.sort();
                    int_breaks = Some(sorted.clone());
                    use_br = true;
                    sorted.into_iter().map(|v| v as f64).collect()
                } else if matches!(heap.object(b), Some(RObject::String(_))) {
                    // GNU's character breaks exactly: match.arg over the
                    // four algorithm names, then the nclass.* closure over
                    // the finite input, then the shared scalar-count path
                    // (including the > 1e6 clamp warning).
                    let parts_len = match heap.object(b) {
                        Some(RObject::String(parts)) => parts.len(),
                        _ => 0,
                    };
                    if parts_len != 1 {
                        return Err(
                            EvalError::Condition("'arg' must be of length 1".to_string()).into(),
                        );
                    }
                    let text = match heap.object(b) {
                        Some(RObject::String(parts)) => {
                            interner.string_text(parts[0]).to_lowercase()
                        }
                        _ => String::new(),
                    };
                    let count = nclass_break_count(heap, interner, &text, &xs, caller_env)?;
                    scalar_break_vector(heap, xlo, xhi, count)?
                } else {
                    let spec = reals_of_value(heap, b).unwrap_or_default();
                    if spec.len() > 1 {
                        use_br = true;
                        let mut sorted = spec;
                        sorted
                            .sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                        sorted
                    } else if spec.len() == 1 {
                        scalar_break_vector(heap, xlo, xhi, spec[0])?
                    } else {
                        Vec::new()
                    }
                }
            }
            None => Vec::new(),
        }
    };
    if breaks.is_empty() {
        // Sturges exactly as nclass.Sturges — ceiling(log2(n) + 1).
        let sturges = ((n as f64).log2() + 1.0).ceil() as i32;
        let result = r_core::graphics::pretty::r_pretty(
            xlo,
            xhi,
            sturges,
            1,
            0.75,
            1.5,
            0.5 + 1.5 * 1.5,
            2f64.powi(-20),
            0,
        );
        let ndiv = result.ndiv;
        breaks = (0..=ndiv.max(0) as usize)
            .map(|i| {
                let t = i as f64 / ndiv.max(1) as f64;
                result.lo * (1.0 - t) + result.up * t
            })
            .collect();
    }
    let nb = breaks.len() as i32;
    if nb <= 1 {
        return Err(EvalError::TypeError("invalid breakpoints").into());
    }
    let h: Vec<f64> = breaks.windows(2).map(|w| w[1] - w[0]).collect();
    let h_mean = h.iter().sum::<f64>() / h.len() as f64;
    let h_min = h.iter().copied().fold(f64::INFINITY, f64::min);
    let h_max = h.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let equidist = !use_br || (h_max - h_min) < 1e-7 * h_mean;
    // freq resolution exactly as GNU: default follows equidist unless
    // probability overrides.
    let freq1 = match slots[2] {
        Some(f) => {
            matches!(heap.object(f), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0)
        }
        None => match slots[3] {
            Some(prob) => {
                !matches!(heap.object(prob), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0)
            }
            None => equidist,
        },
    };
    let include_lowest = slots[4]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(true);
    let right = slots[5]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(true);
    let fuzz_arg = slots[6]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1e-7);
    // The diddle exactly as GNU: median width for many bins, range
    // for few, smallest positive otherwise.
    let mut sorted_h = h.clone();
    sorted_h.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_h = if sorted_h.len() % 2 == 1 {
        sorted_h[sorted_h.len() / 2]
    } else {
        0.5 * (sorted_h[sorted_h.len() / 2 - 1] + sorted_h[sorted_h.len() / 2])
    };
    let diddle_base = if nb > 5 {
        median_h
    } else if nb <= 3 {
        xhi - xlo
    } else {
        h.iter()
            .copied()
            .filter(|&w| w > 0.0)
            .fold(f64::INFINITY, f64::min)
    };
    let diddle = fuzz_arg * diddle_base;
    // Fuzz directions exactly as GNU's include.lowest interplay.
    let mut fuzzybreaks: Vec<f64> = Vec::new();
    if right {
        for (i, b) in breaks.iter().enumerate() {
            if i == 0 {
                fuzzybreaks.push(b + if include_lowest { -diddle } else { diddle });
            } else {
                fuzzybreaks.push(b + diddle);
            }
        }
    } else {
        for (i, b) in breaks.iter().enumerate() {
            if i == breaks.len() - 1 {
                fuzzybreaks.push(b + if include_lowest { diddle } else { -diddle });
            } else {
                fuzzybreaks.push(b - diddle);
            }
        }
    }
    // BinCount exactly as GNU: right-closed bins with the lowest
    // boundary inclusive when include.lowest.
    let bin_count = breaks.len() - 1;
    let mut counts: Vec<i32> = vec![0; bin_count];
    for &x in &xs {
        for i in 0..bin_count {
            let inside = if right {
                let lower_ok = if i == 0 && include_lowest {
                    x >= fuzzybreaks[0]
                } else {
                    x > fuzzybreaks[i]
                };
                lower_ok && x <= fuzzybreaks[i + 1]
            } else {
                let upper_ok = if i == bin_count - 1 && include_lowest {
                    x <= fuzzybreaks[bin_count]
                } else {
                    x < fuzzybreaks[i + 1]
                };
                x >= fuzzybreaks[i] && upper_ok
            };
            if inside {
                counts[i] += 1;
                break;
            }
        }
    }
    if counts.iter().sum::<i32>() < n as i32 {
        return Err(EvalError::Condition(
            "some 'x' not counted; maybe 'breaks' do not span range of 'x'".to_string(),
        )
        .into());
    }
    let density: Vec<f64> = counts
        .iter()
        .enumerate()
        .map(|(i, &c)| c as f64 / (n as f64 * h[i]))
        .collect();
    let mids: Vec<f64> = if let Some(ref ints) = int_breaks {
        let local_env = r_core::env::new_environment(heap, caller_env);
        let br_sym = interner.intern_symbol("breaks");
        let nb_sym = interner.intern_symbol("nB");
        let br_val = heap.alloc(RObject::Integer(ints.clone()));
        let nb_val = heap.alloc(RObject::Integer(vec![nb]));
        let _ = r_core::env::define(heap, local_env, br_sym, br_val);
        let _ = r_core::env::define(heap, local_env, nb_sym, nb_val);
        if let Ok(exprs) = r_core::parser::parse_native_expressions(
            "0.5 * (breaks[-1L] + breaks[-nB])",
            heap,
            interner,
        ) && let Some(&expr) = exprs.first()
        {
            let val = eval(heap, interner, expr, local_env)?;
            let val = force_if_promise(heap, interner, val)?;
            reals_of_value(heap, val).map_err(RSignal::from)?
        } else {
            (0..bin_count)
                .map(|i| 0.5 * (breaks[i] + breaks[i + 1]))
                .collect()
        }
    } else {
        (0..bin_count)
            .map(|i| 0.5 * (breaks[i] + breaks[i + 1]))
            .collect()
    };
    // The histogram object exactly as GNU's structure(): named list,
    // class attribute.
    let heights: Vec<f64> = if freq1 {
        counts.iter().map(|&c| c as f64).collect()
    } else {
        density.clone()
    };
    let do_plot = slots[17]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(true);
    if do_plot {
        // plot.histogram composition exactly: plot.new, window over
        // range(breaks) x range(y, 0), title, axes, then the bars.
        let main_text = format!("Histogram of {}", xname);
        let ylab_text = if freq1 { "Frequency" } else { "Density" };
        let ymax = heights.iter().copied().fold(0.0f64, f64::max);
        let xlim = heap.alloc(RObject::Real(vec![breaks[0], breaks[breaks.len() - 1]]));
        let ylim = heap.alloc(RObject::Real(vec![0.0, ymax]));
        let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
            heap.alloc(RObject::Pairlist {
                car: v,
                cdr: rest,
                tag: ValueId::NIL,
            })
        };
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let win_args = {
            let second = cell(ylim, ValueId::NIL, heap);
            cell(xlim, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
        // title(main, xlab=xname, ylab)
        let main_obj = heap.alloc(RObject::String(vec![interner.intern_string(&main_text)]));
        let xlab_obj = heap.alloc(RObject::String(vec![interner.intern_string(&xname)]));
        let ylab_obj = heap.alloc(RObject::String(vec![interner.intern_string(ylab_text)]));
        crate::drawing::draw_title(
            heap,
            interner,
            &[
                Some(main_obj),
                None,
                Some(xlab_obj),
                Some(ylab_obj),
                None,
                None,
            ],
            &[],
        )?;
        // axis(1), axis(2)
        let one = heap.alloc(RObject::Real(vec![1.0]));
        let two = heap.alloc(RObject::Real(vec![2.0]));
        let axis1_args = cell(one, ValueId::NIL, heap);
        axis_primitive(heap, interner, axis1_args, caller_env)?;
        let axis2_args = cell(two, ValueId::NIL, heap);
        axis_primitive(heap, interner, axis2_args, caller_env)?;
        // rect(breaks[-nB], 0, breaks[-1], y, col="lightgray")
        let xleft = heap.alloc(RObject::Real(breaks[..bin_count].to_vec()));
        let ybottom = heap.alloc(RObject::Real(vec![0.0]));
        let xright = heap.alloc(RObject::Real(breaks[1..].to_vec()));
        let ytop = heap.alloc(RObject::Real(heights.clone()));
        let rect_args = {
            let col_obj = heap.alloc(RObject::String(vec![interner.intern_string("lightgray")]));
            let col_cell = cell(col_obj, ValueId::NIL, heap);
            let ytop_cell = cell(ytop, col_cell, heap);
            let xright_cell = cell(xright, ytop_cell, heap);
            let ybot_cell = cell(ybottom, xright_cell, heap);
            cell(xleft, ybot_cell, heap)
        };
        rect_primitive(heap, interner, rect_args, caller_env)?;
    } else {
        let warn_unused = slots[20]
            .map(|v| {
                matches!(
                    heap.object(v),
                    Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0
                )
            })
            .unwrap_or(true);
        if warn_unused {
            const PLOT_ONLY: &[(usize, &str)] = &[
                (2, "freq"),
                (3, "probability"),
                (7, "density"),
                (8, "angle"),
                (9, "col"),
                (10, "border"),
                (11, "main"),
                (12, "xlim"),
                (13, "ylim"),
                (14, "xlab"),
                (15, "ylab"),
                (16, "axes"),
                (18, "labels"),
            ];
            let mut unused: Vec<String> = Vec::new();
            for &(idx, name) in PLOT_ONLY {
                if slots[idx].is_some() {
                    unused.push(name.to_string());
                }
            }
            for (tag, _) in &dots {
                if let Some(name) = tag {
                    unused.push(name.clone());
                }
            }
            if !unused.is_empty() {
                let fancy = heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8
                    && heap
                        .eval
                        .options
                        .iter()
                        .find(|(k, _)| k == "useFancyQuotes")
                        .and_then(|(_, v)| heap.object(*v))
                        .is_some_and(
                            |obj| matches!(obj, RObject::Logical(vals) if vals.first() == Some(&1)),
                        );
                let (ql, qr) = if fancy { ("‘", "’") } else { ("'", "'") };
                let joined = unused
                    .iter()
                    .map(|name| format!("{ql}{name}{qr}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let msg = if unused.len() == 1 {
                    format!("argument {joined} is not made use of")
                } else {
                    format!("arguments {joined} are not made use of")
                };
                crate::par_specify::warn(heap, msg);
            }
        }
    }
    // Build the result list with names and class exactly as GNU.
    let breaks_obj = if let Some(ints) = int_breaks {
        heap.alloc(RObject::Integer(ints))
    } else {
        heap.alloc(RObject::Real(breaks.clone()))
    };
    let counts_obj = heap.alloc(RObject::Integer(counts.clone()));
    let density_obj = heap.alloc(RObject::Real(density));
    let mids_obj = heap.alloc(RObject::Real(mids));
    let xname_obj = heap.alloc(RObject::String(vec![interner.intern_string(&xname)]));
    let equidist_obj = heap.alloc(RObject::Logical(vec![if equidist { 1 } else { 0 }]));
    let list = heap.alloc(RObject::List(vec![
        breaks_obj,
        counts_obj,
        density_obj,
        mids_obj,
        xname_obj,
        equidist_obj,
    ]));
    let names_vec: Vec<r_core::intern::InternedStr> =
        ["breaks", "counts", "density", "mids", "xname", "equidist"]
            .iter()
            .map(|n| interner.intern_string(n))
            .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let mut result =
        copy_with_attrib(heap, interner, list, "names", names_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("histogram")]));
    result = copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)?;
    heap.eval.visible = !do_plot;
    Ok(result)
}
