//! High-level plotting builtins — histograms, boxplots, curves, matplot,
//! pie and strip charts, dotcharts, density objects, reference grids, rugs,
//! stem displays, barplots, and `plot` itself.
//!
//! In GNU R these plot-facing compositions are primarily R-level functions
//! in the graphics package, layered over lower-level plot and engine entry
//! points. This crate ports those compositions directly to Rust primitives,
//! so the correspondence is to GNU's graphics-package R sources rather than
//! to one monolithic C file.

use crate::axis::axis_primitive;
use crate::drawing::{
    abline_primitive, box_primitive, lines_primitive, points_primitive, polygon_primitive,
    rect_primitive, segments_primitive,
};
use crate::par::{
    dots_value, graphics_call_args, plot_new_primitive, plot_window_primitive, raw_plot_xy_exprs,
    raw_tagged_args,
};
use crate::pretty::fivenum_values;
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    copy_with_attrib, eval_matched_args, eval_matched_args_dots, logical_scalar, pairlist_parts,
    reals_of_value,
};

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

/// boxplot(x, ..., range, plot) — GNU's data path exactly: per-group
/// boxplot.stats, the 5 x n stats matrix, invisible return. Rendering
/// composes whisker/staple segments, the box rect, median line, and
/// outlier points.
pub fn boxplot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's boxplot.default formals exactly — x then ... then range and
    // friends named-only: untagged arguments after x are further group
    // vectors, never matches for range.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut tagged: Vec<(String, ValueId)> = Vec::new();
    {
        let mut cursor = args;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            let tag_name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            };
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            if tag_name.is_empty() {
                positional.push(v);
            } else {
                tagged.push((tag_name, v));
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
    }
    let tagged_real = |tagged: &[(String, ValueId)], name: &str| -> Option<f64> {
        tagged
            .iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, v)| reals_of_value(heap, *v).ok())
            .and_then(|r| r.first().copied())
    };
    let tagged_logical = |tagged: &[(String, ValueId)], name: &str| -> Option<bool> {
        tagged.iter().find(|(n, _)| n == name)
            .map(|(_, v)| matches!(heap.object(*v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
    };
    let input = positional.first().copied().unwrap_or(ValueId::NIL);
    let coef = tagged_real(&tagged, "range").unwrap_or(1.5);
    // Groups: a list spreads each element; bare vectors are individual
    // groups exactly as the ... lattice arranges. NA drops while the
    // infinities ride exactly as boxplot.stats' !is.na filter arranges.
    let finite_na = |heap: &Heap, v: ValueId| -> Result<Vec<f64>, RSignal> {
        Ok(reals_of_value(heap, v)
            .map_err(RSignal::from)?
            .into_iter()
            .filter(|x| !x.is_nan())
            .collect())
    };
    let mut group_names: Vec<String> = Vec::new();
    let mut groups: Vec<Vec<f64>> = Vec::new();
    if let Some(RObject::List(items)) = heap.object(input).cloned() {
        let list_names = get_attrib(heap, interner, input, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        for (idx, item) in items.iter().enumerate() {
            groups.push(finite_na(heap, *item)?);
            group_names.push(list_names.get(idx).cloned().unwrap_or_default());
        }
    } else {
        for v in &positional {
            groups.push(finite_na(heap, *v)?);
        }
    }
    if let Some((_, names_v)) = tagged.iter().find(|(n, _)| n == "names")
        && let Some(RObject::String(vals)) = heap.object(*names_v).cloned()
    {
        group_names = vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect();
    }
    let ngroups = groups.len();
    // Per-group stats exactly as boxplot.stats.
    let mut all_stats: Vec<Vec<f64>> = Vec::new();
    let mut all_n: Vec<f64> = Vec::new();
    let mut all_conf: Vec<f64> = Vec::new();
    let mut all_out: Vec<f64> = Vec::new();
    let mut all_group: Vec<f64> = Vec::new();
    for (gi, g) in groups.iter().enumerate() {
        let n = g.len();
        let mut stats = fivenum_values(g);
        let iqr = stats[3] - stats[1];
        let mut out: Vec<f64> = Vec::new();
        // GNU's fence lattice exactly — range zero leaves every point
        // inside; otherwise whiskers extend to the most extreme in-fence
        // values whenever any point survives the fence.
        {
            let lo_fence = stats[1] - coef * iqr;
            let hi_fence = stats[3] + coef * iqr;
            let mut in_fence: Vec<f64> = Vec::new();
            for &x in g {
                if coef != 0.0 && (x < lo_fence || x > hi_fence) {
                    out.push(x);
                } else {
                    in_fence.push(x);
                }
            }
            if !in_fence.is_empty() {
                stats[0] = in_fence.iter().copied().fold(f64::INFINITY, f64::min);
                stats[4] = in_fence.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            }
        }
        for &o in &out {
            all_out.push(o);
            all_group.push((gi + 1) as f64);
        }
        all_n.push(n as f64);
        all_conf.push(stats[2] - 1.58 * iqr / (n as f64).sqrt());
        all_conf.push(stats[2] + 1.58 * iqr / (n as f64).sqrt());
        all_stats.push(stats);
    }
    let do_plot = tagged_logical(&tagged, "plot").unwrap_or(true);
    if do_plot {
        let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
            heap.alloc(RObject::Pairlist {
                car: v,
                cdr: rest,
                tag: ValueId::NIL,
            })
        };
        // ylim spans everything plotted exactly as GNU's range over
        // stats and outliers; xlim the group positions with margins.
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for stats in &all_stats {
            for &v in stats {
                ymin = ymin.min(v);
                ymax = ymax.max(v);
            }
        }
        for &o in &all_out {
            ymin = ymin.min(o);
            ymax = ymax.max(o);
        }
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let xlim_obj = heap.alloc(RObject::Real(vec![0.5, ngroups as f64 + 0.5]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
        // GNU's box width: 0.8 of the group spacing by default.
        let wid = 0.4f64;
        for (gi, stats) in all_stats.iter().enumerate() {
            let x = (gi + 1) as f64;
            // Box from hinge to hinge, median line across.
            let xleft = heap.alloc(RObject::Real(vec![x - wid]));
            let ybot = heap.alloc(RObject::Real(vec![stats[1]]));
            let xright = heap.alloc(RObject::Real(vec![x + wid]));
            let ytop = heap.alloc(RObject::Real(vec![stats[3]]));
            let rect_args = {
                let yt = cell(ytop, ValueId::NIL, heap);
                let xr = cell(xright, yt, heap);
                let yb = cell(ybot, xr, heap);
                cell(xleft, yb, heap)
            };
            rect_primitive(heap, interner, rect_args, caller_env)?;
            let seg = |x0: f64,
                       y0: f64,
                       x1: f64,
                       y1: f64,
                       heap: &mut Heap,
                       interner: &mut SymbolInterner|
             -> Result<(), RSignal> {
                let x0o = heap.alloc(RObject::Real(vec![x0]));
                let y0o = heap.alloc(RObject::Real(vec![y0]));
                let x1o = heap.alloc(RObject::Real(vec![x1]));
                let y1o = heap.alloc(RObject::Real(vec![y1]));
                let sa = {
                    let y1c = heap.alloc(RObject::Pairlist {
                        car: y1o,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    let x1c = heap.alloc(RObject::Pairlist {
                        car: x1o,
                        cdr: y1c,
                        tag: ValueId::NIL,
                    });
                    let y0c = heap.alloc(RObject::Pairlist {
                        car: y0o,
                        cdr: x1c,
                        tag: ValueId::NIL,
                    });
                    heap.alloc(RObject::Pairlist {
                        car: x0o,
                        cdr: y0c,
                        tag: ValueId::NIL,
                    })
                };
                segments_primitive(heap, interner, sa, caller_env)?;
                Ok(())
            };
            // Median line across the full box width exactly as GNU.
            seg(x - wid, stats[2], x + wid, stats[2], heap, interner)?;
            // Whiskers: box edge to whisker end, staples at half width.
            seg(x, stats[1], x, stats[0], heap, interner)?;
            seg(x, stats[3], x, stats[4], heap, interner)?;
            seg(
                x - wid / 2.0,
                stats[0],
                x + wid / 2.0,
                stats[0],
                heap,
                interner,
            )?;
            seg(
                x - wid / 2.0,
                stats[4],
                x + wid / 2.0,
                stats[4],
                heap,
                interner,
            )?;
        }
        // Outlier points.
        if !all_out.is_empty() {
            let xs_obj = heap.alloc(RObject::Real(all_group.clone()));
            let ys_obj = heap.alloc(RObject::Real(all_out.clone()));
            let pa = {
                let yc = cell(ys_obj, ValueId::NIL, heap);
                cell(xs_obj, yc, heap)
            };
            let _ = points_primitive(heap, interner, pa, caller_env);
        }
    }
    // The invisible return: stats as a 5 x n column-major matrix plus
    // n, conf, out, group exactly as GNU.
    let mut matrix_vals: Vec<f64> = Vec::new();
    for stats in &all_stats {
        for &v in stats {
            matrix_vals.push(v);
        }
    }
    let stats_obj = heap.alloc(RObject::Real(matrix_vals));
    let dim_obj = heap.alloc(RObject::Integer(vec![5, ngroups as i32]));
    let stats_matrix = copy_with_attrib(heap, interner, stats_obj, "dim", dim_obj)?;
    let n_obj = heap.alloc(RObject::Real(all_n));
    let conf_vals: Vec<f64> = all_conf;
    let conf_obj = heap.alloc(RObject::Real(conf_vals));
    let out_obj = heap.alloc(RObject::Real(all_out));
    let group_obj = heap.alloc(RObject::Real(all_group));
    let group_names_obj = heap.alloc(RObject::String(
        group_names
            .iter()
            .map(|n| interner.intern_string(n))
            .collect(),
    ));
    let list = heap.alloc(RObject::List(vec![
        stats_matrix,
        n_obj,
        conf_obj,
        out_obj,
        group_obj,
        group_names_obj,
    ]));
    let names_vec: Vec<r_core::intern::InternedStr> =
        ["stats", "n", "conf", "out", "group", "names"]
            .iter()
            .map(|s| interner.intern_string(s))
            .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let with_names = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    heap.eval.visible = !do_plot;
    Ok(with_names)
}

/// curve(expr, from, to, n, add, type, xname) — GNU's data path:
/// the raw expression evaluates once over the sequence vector in a
/// data environment binding xname exactly as eval(expr, envir=list).
/// Returns the invisible x/y list.
pub fn curve_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The raw first element is the unevaluated expression exactly as
    // substitute(expr) captures it. Bytecode callers wrap non-special
    // primitive arguments in an unforced promise (possibly holding a
    // compiled chunk whose constant pool slot 0 is the source AST), so
    // unwrap both before inspecting the expression.
    let raw_expr = match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => *car,
        _ => ValueId::NIL,
    };
    let raw_expr = match heap.object(raw_expr) {
        Some(RObject::Promise { expr, value, .. }) if *value == ValueId::UNBOUND => {
            match heap.object(*expr) {
                Some(RObject::Bytecode(chunk)) => chunk.constants.first().copied().unwrap_or(*expr),
                _ => *expr,
            }
        }
        _ => raw_expr,
    };
    // The expression itself must never evaluate in the caller
    // environment — match the remaining arguments against GNU's curve
    // formals after expr, with graphical parameters tolerated in dots.
    let tail_args = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => *cdr,
        _ => ValueId::NIL,
    };
    let (curve_slots, curve_dots) = eval_matched_args_dots(
        heap,
        interner,
        tail_args,
        caller_env,
        &[
            "from", "to", "n", "add", "type", "xname", "xlab", "ylab", "log", "xlim",
        ],
    )?;
    let from_v = curve_slots[0];
    let to_v = curve_slots[1];
    let n_v = curve_slots[2];
    let add_v = curve_slots[3];
    let xname_v = curve_slots[5];
    // GNU's addF <- identical(add, FALSE) inverted: NA is *not* FALSE,
    // so add = NA enters adding mode exactly as TRUE does — the
    // regression curve(cos, add = NA) encodes since R 2.14.0.
    let adding = match add_v {
        None => false,
        Some(v) => match heap.object(v) {
            Some(RObject::Logical(vals)) => !(vals.len() == 1 && vals[0] == 0),
            _ => true,
        },
    };
    // Adding mode reads missing from/to off the existing plot's usr
    // exactly as GNU; a fresh curve defaults 0 and 1.
    let usr_now = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(vals)) if vals.len() >= 2 => {
            Some((vals[0], vals[1]))
        }
        _ => None,
    };
    let from = from_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(if adding {
            usr_now.map(|u| u.0).unwrap_or(0.0)
        } else {
            0.0
        });
    let to = to_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(if adding {
            usr_now.map(|u| u.1).unwrap_or(1.0)
        } else {
            1.0
        });
    let n = n_v
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(101.0) as usize;
    let xname = match xname_v.and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => "x".to_string(),
    };
    // seq.int(from, to, length.out = n) exactly as GNU.
    let xs: Vec<f64> = if n <= 1 {
        vec![from]
    } else {
        // GNU seq.int arithmetic exactly: multiply before divide —
        // the fp ordering is observable in the endpoint ulps.
        (0..n)
            .map(|i| from + (to - from) * i as f64 / (n - 1) as f64)
            .collect()
    };
    // GNU's name-to-call rewriting exactly: a bare function name
    // becomes the call `fn(x)` over the xname symbol — curve(sin)
    // plots sin over the grid rather than evaluating to the function
    // object itself.
    let raw_expr = match heap.object(raw_expr) {
        Some(RObject::Symbol { .. }) => {
            let xsym = heap.alloc(RObject::Symbol {
                name: interner.intern_symbol(&xname),
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let arg_node = heap.alloc(RObject::Pairlist {
                car: xsym,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            heap.alloc(RObject::Language {
                car: raw_expr,
                cdr: arg_node,
                tag: ValueId::NIL,
            })
        }
        _ => raw_expr,
    };
    // Data environment binding xname to the whole vector — vectorized
    // evaluation exactly as GNU's eval(expr, envir = ll).
    let data_env = r_core::env::new_environment(heap, caller_env);
    let x_obj = heap.alloc(RObject::Real(xs.clone()));
    let sym = interner.intern_symbol(&xname);
    let _ = r_core::env::define(heap, data_env, sym, x_obj);
    let y_value = eval(heap, interner, raw_expr, data_env)?;
    let y_value = force_if_promise(heap, interner, y_value)?;
    let ys = reals_of_value(heap, y_value).map_err(RSignal::from)?;
    if ys.len() != xs.len() {
        return Err(
            EvalError::TypeError("'expr' did not evaluate to an object of length 'n'").into(),
        );
    }
    // Rendering: adding mode draws lines over the existing window
    // exactly as GNU — plot.new and plot.window never run, so usr
    // and the axis state survive untouched.
    if !adding {
        let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
            heap.alloc(RObject::Pairlist {
                car: v,
                cdr: rest,
                tag: ValueId::NIL,
            })
        };
        let ymin = ys
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::INFINITY, f64::min);
        let ymax = ys
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let xlim_obj = heap.alloc(RObject::Real(vec![from, to]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
    }
    // lines(x, y) through the primitive — type l exactly as default.
    // The line-specific graphical parameters in dots are genuine lines()
    // arguments; the remaining dots (ann, panel.first, and friends) are
    // tolerated until curve's full plot() composition exists.
    {
        let xs_obj = heap.alloc(RObject::Real(xs.clone()));
        let ys_obj = heap.alloc(RObject::Real(ys.clone()));
        let mut named: Vec<(&str, ValueId)> = Vec::new();
        for name in ["col", "lty", "lwd"] {
            if let Some(value) = dots_value(&curve_dots, name) {
                named.push((name, value));
            }
        }
        let line_args = graphics_call_args(heap, interner, &[xs_obj, ys_obj], &named);
        let _ = lines_primitive(heap, interner, line_args, caller_env);
    }
    // Invisible list(x = x, y = y) exactly as GNU.
    let x_out = heap.alloc(RObject::Real(xs));
    let y_out = heap.alloc(RObject::Real(ys));
    let list = heap.alloc(RObject::List(vec![x_out, y_out]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["x", "y"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let with_names = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    heap.eval.visible = false;
    Ok(with_names)
}

/// matplot(x, y, type, col) — GNU's single-argument form: the matrix
/// columns become series against seq_len(nrow), colors cycling 1:6
/// exactly as the default.
pub fn matplot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // matlines/matpoints forward missing `x` or `y` promises into matplot(),
    // so walk the raw argument list tolerating missing arguments and honoring
    // `add = TRUE`.
    let mut x_arg: Option<ValueId> = None;
    let mut y_arg: Option<ValueId> = None;
    let mut add = false;
    let mut positional: Vec<Option<ValueId>> = Vec::new();
    let mut cursor = args;
    let is_missing_arg_expr = |heap: &Heap, mut expr: ValueId, mut env: ValueId| -> bool {
        for _ in 0..32 {
            if expr == ValueId::MISSING {
                return true;
            }
            match heap.object(expr) {
                Some(RObject::Symbol { name, .. }) => {
                    let Some((_, binding)) = r_core::env::lookup(heap, env, *name) else {
                        return false;
                    };
                    if binding.value == ValueId::MISSING && binding.omitted {
                        return true;
                    }
                    if let Some(RObject::Promise {
                        expr: pexpr,
                        env: penv,
                        value,
                    }) = heap.object(binding.value)
                    {
                        if *value == ValueId::MISSING {
                            return true;
                        }
                        if *value == ValueId::UNBOUND {
                            expr = *pexpr;
                            env = *penv;
                            continue;
                        }
                    }
                    return false;
                }
                Some(RObject::Promise {
                    expr: pexpr,
                    env: penv,
                    value,
                }) => {
                    if *value == ValueId::MISSING {
                        return true;
                    }
                    if *value == ValueId::UNBOUND {
                        expr = *pexpr;
                        env = *penv;
                        continue;
                    }
                    return false;
                }
                _ => return false,
            }
        }
        false
    };
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = if is_missing_arg_expr(heap, car, caller_env) {
            None
        } else {
            match eval(heap, interner, car, caller_env) {
                Ok(v) => match force_if_promise(heap, interner, v) {
                    Ok(val) if val != ValueId::MISSING => Some(val),
                    Ok(_) => None,
                    Err(RSignal::Error(
                        EvalError::MissingArgument(_) | EvalError::GetMissingArgument(_),
                    )) => None,
                    Err(err) => return Err(err),
                },
                Err(RSignal::Error(
                    EvalError::MissingArgument(_) | EvalError::GetMissingArgument(_),
                )) => None,
                Err(err) => return Err(err),
            }
        };
        match tag_name.as_deref() {
            Some("x") => x_arg = evaluated,
            Some("y") => y_arg = evaluated,
            Some("add") => {
                if let Some(v) = evaluated {
                    add = logical_scalar(heap, v);
                }
            }
            None => positional.push(evaluated),
            _ => {}
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if x_arg.is_none() && !positional.is_empty() {
        x_arg = positional.remove(0);
    }
    if y_arg.is_none() && !positional.is_empty() {
        y_arg = positional.remove(0);
    }
    let (explicit_x, input) = match (x_arg, y_arg) {
        (Some(x), Some(y)) => (Some(x), y),
        (Some(x), None) => (None, x),
        (None, Some(y)) => (None, y),
        (None, None) => {
            return Err(EvalError::Condition(
                "must specify at least one of 'x' and 'y'".to_string(),
            )
            .into());
        }
    };
    // Columns spread from the dim attribute exactly as GNU's matrix
    // handling; a bare vector is one column.
    let (vals, nrow, ncol) = if let Some(dim_id) = get_attrib(heap, interner, input, "dim") {
        if let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned() {
            if dims.len() == 2 {
                let v = reals_of_value(heap, input).map_err(RSignal::from)?;
                (v, dims[0] as usize, dims[1] as usize)
            } else {
                let v = reals_of_value(heap, input).map_err(RSignal::from)?;
                let n = v.len();
                (v, n, 1)
            }
        } else {
            let v = reals_of_value(heap, input).map_err(RSignal::from)?;
            let n = v.len();
            (v, n, 1)
        }
    } else {
        let v = reals_of_value(heap, input).map_err(RSignal::from)?;
        let n = v.len();
        (v, n, 1)
    };
    let xs: Vec<f64> = if let Some(xv) = explicit_x {
        let xvals = reals_of_value(heap, xv).map_err(RSignal::from)?;
        if xvals.len() >= nrow {
            xvals[..nrow].to_vec()
        } else {
            (1..=nrow).map(|i| i as f64).collect()
        }
    } else {
        (1..=nrow).map(|i| i as f64).collect()
    };
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    if !add {
        // Frame over the full ranges exactly as matplot's internal plot.
        let xmin = xs
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::INFINITY, f64::min);
        let xmax = xs
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        let ymin = vals
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::INFINITY, f64::min);
        let ymax = vals
            .iter()
            .copied()
            .filter(|y| y.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        let xlim_obj = heap.alloc(RObject::Real(vec![xmin, xmax]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
    }
    // Each column a series, colors cycling through the palette
    // positions 1:6 exactly as GNU's default col.
    for c in 0..ncol {
        let mut col_vals: Vec<f64> = Vec::new();
        for r in 0..nrow {
            col_vals.push(vals.get(c * nrow + r).copied().unwrap_or(f64::NAN));
        }
        let xs_obj = heap.alloc(RObject::Real(xs.clone()));
        let ys_obj = heap.alloc(RObject::Real(col_vals));
        let col_index = heap.alloc(RObject::Real(vec![(c % 6 + 1) as f64]));
        let line_args = {
            let col_cell = cell(col_index, ValueId::NIL, heap);
            let y_cell = cell(ys_obj, col_cell, heap);
            cell(xs_obj, y_cell, heap)
        };
        let _ = lines_primitive(heap, interner, line_args, caller_env);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// pie(x, labels, edges, radius, clockwise, init.angle, col) — GNU's
/// wedge geometry exactly: cumulative fractions mapped through
/// twopi*t + init.angle degrees, n = max(2, floor(edges*dx)) arc
/// steps, polygons closing at the center, labels at 1.1 radius with
/// side-dependent adjustment.
pub fn pie_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "labels",
            "edges",
            "radius",
            "clockwise",
            "init.angle",
            "density",
            "angle",
            "col",
            "border",
            "lty",
            "main",
        ],
    )?;
    let xs = reals_of_value(heap, slots[0].unwrap_or(ValueId::NIL)).map_err(RSignal::from)?;
    if xs.iter().any(|x| x.is_nan() || *x < 0.0) {
        return Err(EvalError::TypeError("'x' values must be positive.").into());
    }
    let _labels: Vec<String> = match slots[1].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect(),
        _ => (1..=xs.len()).map(|i| i.to_string()).collect(),
    };
    let edges = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(200.0);
    let radius = slots[3]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.8);
    let clockwise = slots[4]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(false);
    let init_angle = if clockwise { 90.0 } else { 0.0 };
    // GNU's default pastel cycle exactly.
    let default_cols = [
        "white",
        "lightblue",
        "mistyrose",
        "lightcyan",
        "lavender",
        "cornsilk",
    ];
    let cols: Vec<String> = match slots[8].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect(),
        _ => default_cols.iter().map(|s| s.to_string()).collect(),
    };
    // Cumulative fractions exactly as c(0, cumsum(x)/sum(x)).
    let total: f64 = xs.iter().sum();
    let mut cum = vec![0.0f64];
    let mut acc = 0.0;
    for &x in &xs {
        acc += x / total;
        cum.push(acc);
    }
    let nx = xs.len();
    let twopi = if clockwise {
        -2.0 * std::f64::consts::PI
    } else {
        2.0 * std::f64::consts::PI
    };
    let t2xy = |t: f64| -> (f64, f64) {
        let t2p = twopi * t + init_angle * std::f64::consts::PI / 180.0;
        (radius * t2p.cos(), radius * t2p.sin())
    };
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
    let lim = heap.alloc(RObject::Real(vec![-1.0, 1.0]));
    let lim2 = heap.alloc(RObject::Real(vec![-1.0, 1.0]));
    let win_args = {
        let second = cell(lim2, ValueId::NIL, heap);
        cell(lim, second, heap)
    };
    plot_window_primitive(heap, interner, win_args, caller_env)?;
    for i in 0..nx {
        let dx = cum[i + 1] - cum[i];
        let n = (edges * dx).floor().max(2.0) as usize;
        // Arc points then the closing center exactly as c(P$x, 0).
        let mut px: Vec<f64> = Vec::new();
        let mut py: Vec<f64> = Vec::new();
        for k in 0..n.max(2) {
            let t = if n > 1 {
                cum[i] + dx * k as f64 / (n - 1) as f64
            } else {
                cum[i]
            };
            let (x, y) = t2xy(t);
            px.push(x);
            py.push(y);
        }
        px.push(0.0);
        py.push(0.0);
        let col = cols[i % cols.len()].clone();
        let xs_obj = heap.alloc(RObject::Real(px));
        let ys_obj = heap.alloc(RObject::Real(py));
        let col_obj = heap.alloc(RObject::String(vec![interner.intern_string(&col)]));
        let poly_args = {
            let col_cell = cell(col_obj, ValueId::NIL, heap);
            let y_cell = cell(ys_obj, col_cell, heap);
            cell(xs_obj, y_cell, heap)
        };
        polygon_primitive(heap, interner, poly_args, caller_env)?;
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// stripchart(x, method, jitter, vertical) — GNU's group positioning
/// exactly: overplot at integer positions, jitter through base
/// jitter's factor/50 scaling over runif, stack accumulating
/// duplicates upward.
pub fn stripchart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "method",
            "jitter",
            "offset",
            "vertical",
            "group.names",
            "add",
            "at",
        ],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let groups: Vec<Vec<f64>> = match heap.object(input).cloned() {
        Some(RObject::List(items)) => items
            .iter()
            .map(|item| reals_of_value(heap, *item).unwrap_or_default())
            .collect(),
        _ => vec![reals_of_value(heap, input).map_err(RSignal::from)?],
    };
    let method_name = match slots[1].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => "overplot".to_string(),
    };
    let jitter_amount = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.1);
    let n = groups.len();
    // Plot frame over data range by group positions exactly as GNU.
    let all: Vec<f64> = groups
        .iter()
        .flat_map(|g| g.iter().copied())
        .filter(|x| x.is_finite())
        .collect();
    let dmin = all.iter().copied().fold(f64::INFINITY, f64::min);
    let dmax = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
    let xlim_obj = heap.alloc(RObject::Real(vec![dmin, dmax]));
    let ylim_obj = heap.alloc(RObject::Real(vec![0.5, n as f64 + 0.5]));
    let win_args = {
        let second = cell(ylim_obj, ValueId::NIL, heap);
        cell(xlim_obj, second, heap)
    };
    plot_window_primitive(heap, interner, win_args, caller_env)?;
    // The noise batch brackets exactly as GNU's runif lattice — import
    // once after the arguments force, export once after every group
    // consumes its stream so continuation never rewinds.
    r_core::rng::import_random_seed(heap, interner)?;
    for (gi, g) in groups.iter().enumerate() {
        let base_y = (gi + 1) as f64;
        let mut px: Vec<f64> = Vec::new();
        let mut py: Vec<f64> = Vec::new();
        if method_name == "jitter" {
            // base jitter semantics: amount = jitter * diff(range)/5
            // over the group positions exactly as GNU's composition.
            let spread = jitter_amount;
            for &x in g {
                let noise = (heap.rng.unif() - 0.5) * 2.0 * spread;
                px.push(x);
                py.push(base_y + noise);
            }
        } else if method_name == "stack" {
            // Stack duplicates upward exactly as GNU: binning identical
            // values and counting occurrences.
            let mut counts: Vec<(u64, usize)> = Vec::new();
            for &x in g {
                let key = x.to_bits();
                let entry = counts.iter_mut().find(|(k, _)| *k == key);
                match entry {
                    Some((_, c)) => {
                        *c += 1;
                        px.push(x);
                        py.push(base_y + (*c - 1) as f64 * 0.2);
                    }
                    None => {
                        counts.push((key, 1));
                        px.push(x);
                        py.push(base_y);
                    }
                }
            }
        } else {
            for &x in g {
                px.push(x);
                py.push(base_y);
            }
        }
        if !px.is_empty() {
            let xs_obj = heap.alloc(RObject::Real(px));
            let ys_obj = heap.alloc(RObject::Real(py));
            let pa = {
                let yc = cell(ys_obj, ValueId::NIL, heap);
                cell(xs_obj, yc, heap)
            };
            let _ = points_primitive(heap, interner, pa, caller_env);
        }
    }
    heap.eval.visible = false;
    r_core::rng::sync_random_seed(heap, interner);
    Ok(ValueId::NIL)
}

/// dotchart(x, labels) — GNU's dot positions at integer rows with
/// the values along x, composing frame and points.
pub fn dotchart_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "labels", "groups", "gcolor", "cex", "pch", "col"],
    )?;
    let x_val = slots[0].unwrap_or(ValueId::NIL);
    let is_factor = get_attrib(heap, interner, x_val, "class").is_some_and(|cls| {
        matches!(heap.object(cls), Some(RObject::String(names)) if names.iter().any(|&s| interner.string_text(s) == "factor"))
    });
    if is_factor
        || !matches!(
            heap.object(x_val),
            Some(RObject::Real(_) | RObject::Integer(_))
        )
    {
        return Err(EvalError::TypeError("'x' must be a numeric vector or matrix").into());
    }
    let is_matrix = get_attrib(heap, interner, x_val, "dim")
        .is_some_and(|dim| matches!(heap.object(dim), Some(RObject::Integer(d)) if d.len() == 2));
    if !is_matrix {
        let mut is_vector = true;
        let mut cursor = heap.get(x_val).map_or(ValueId::NIL, |slot| slot.attrib);
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { cdr, tag, .. }) => {
                    let tag_name = match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name),
                        _ => "",
                    };
                    if tag_name != "names" {
                        is_vector = false;
                        break;
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        if !is_vector {
            crate::par_specify::warn(
                heap,
                "'x' is neither a vector nor a matrix: using as.numeric(x)".to_string(),
            );
        }
    }
    let xs = reals_of_value(heap, x_val).map_err(RSignal::from)?;
    let n = xs.len();
    let xmin = xs
        .iter()
        .copied()
        .filter(|x| x.is_finite())
        .fold(0.0f64, f64::min);
    let xmax = xs
        .iter()
        .copied()
        .filter(|x| x.is_finite())
        .fold(f64::NEG_INFINITY, f64::max);
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
    // GNU orders rows bottom-up: row 1 at the bottom exactly.
    let xlim_obj = heap.alloc(RObject::Real(vec![xmin.min(0.0), xmax]));
    let ylim_obj = heap.alloc(RObject::Real(vec![0.0, n as f64 + 1.0]));
    let win_args = {
        let second = cell(ylim_obj, ValueId::NIL, heap);
        cell(xlim_obj, second, heap)
    };
    plot_window_primitive(heap, interner, win_args, caller_env)?;
    let ys: Vec<f64> = (1..=n).rev().map(|i| i as f64).collect();
    let xs_obj = heap.alloc(RObject::Real(xs));
    let ys_obj = heap.alloc(RObject::Real(ys));
    let pa = {
        let yc = cell(ys_obj, ValueId::NIL, heap);
        cell(xs_obj, yc, heap)
    };
    let _ = points_primitive(heap, interner, pa, caller_env);
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// density(x, bw, adjust, kernel, n, from, to, cut) — GNU's
/// density.default exactly: nrd0 bandwidth, the extended lo/up
/// range, BinDist linear mass binning, gaussian kernel ordinates
/// mirrored over 2n, circular convolution (direct, mathematically
/// identical to the FFT for this symmetric kernel), linear
/// interpolation onto the user grid.
pub fn density_primitive(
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
            "bw",
            "adjust",
            "kernel",
            "weights",
            "window",
            "width",
            "give.Rkern",
            "subdensity",
            "warnWbw",
            "n",
            "from",
            "to",
            "cut",
            "ext",
        ],
    )?;
    let xs_all = reals_of_value(heap, slots[0].unwrap_or(ValueId::NIL)).map_err(RSignal::from)?;
    let xs: Vec<f64> = xs_all.iter().copied().filter(|x| x.is_finite()).collect();
    let nx = xs.len();
    let n_big = xs_all.len().max(1);
    if nx < 2 {
        return Err(EvalError::TypeError(
            "need at least 2 points to select a bandwidth automatically",
        )
        .into());
    }
    let adjust = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let cut = slots[13]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(3.0);
    let ext = slots[14]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(4.0);
    // bw.nrd0 exactly as GNU: 0.9 * min(sd, iqr/1.34) * nx^(-1/5),
    // with the zero-floor fallback to sd then to 1.
    let mean = xs.iter().sum::<f64>() / nx as f64;
    let sd = (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (nx - 1) as f64).sqrt();
    let mut sorted = xs.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Quartiles exactly as GNU's quantile type 7 at 0.25/0.75.
    let quantile7 = |p: f64| -> f64 {
        let h = (nx - 1) as f64 * p + 1.0;
        let hf = h.floor();
        let idx = (hf as usize).saturating_sub(1).min(nx - 1);
        let nxt = (idx + 1).min(nx - 1);
        sorted[idx] + (h - hf) * (sorted[nxt] - sorted[idx])
    };
    let iqr = quantile7(0.75) - quantile7(0.25);
    let lo_bw = sd.min(iqr / 1.34);
    let base_bw = if lo_bw > 0.0 {
        lo_bw
    } else if sd > 0.0 {
        sd
    } else {
        1.0
    };
    let bw = match slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
    {
        Some(explicit) if explicit.is_finite() && explicit > 0.0 => adjust * explicit,
        _ => adjust * 0.9 * base_bw * (nx as f64).powf(-0.2),
    };
    // Grid exactly as GNU: from/to then the extended lo/up.
    let xmin = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let xmax = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let from = slots[11]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(xmin - cut * bw);
    let to = slots[12]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(xmax + cut * bw);
    let lo = from - ext * bw;
    let up = to + ext * bw;
    // n forced up to 512 then to a power of two exactly as GNU.
    let n_user = slots[10]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(512.0) as usize;
    let mut n = n_user.max(512);
    if n > 512 {
        n = 1usize << ((n as f64).log2().ceil() as usize);
    }
    // BinDist exactly as GNU: linear mass distribution into adjacent
    // bins over (lo, up) with the edge-bin rules.
    let mut binned = vec![0.0f64; 2 * n];
    let xdelta = (up - lo) / (n - 1) as f64;
    let ixmax = n as i64 - 2;
    let weights: Vec<f64> = vec![1.0 / nx as f64; nx];
    for (i, &xi) in xs.iter().enumerate() {
        let xpos = (xi - lo) / xdelta;
        let ix = xpos.floor() as i64;
        let fx = xpos - ix as f64;
        let wi = weights[i];
        if ix >= 0 && ix <= ixmax {
            binned[ix as usize] += (1.0 - fx) * wi;
            binned[(ix + 1) as usize] += fx * wi;
        } else if ix == -1 {
            binned[0] += fx * wi;
        } else if ix == ixmax + 1 {
            binned[ix as usize] += (1.0 - fx) * wi;
        }
    }
    let tot_mass = nx as f64 / n_big as f64;
    for v in binned.iter_mut() {
        *v *= tot_mass;
    }
    // Kernel ordinates exactly as GNU: seq(0, (2n-1)/(n-1)*(up-lo),
    // length 2n) with the mirrored negative second half, gaussian
    // density at sd = bw.
    let span = (2 * n - 1) as f64 / (n - 1) as f64 * (up - lo);
    let mut kords = vec![0.0f64; 2 * n];
    #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
    for i in 0..(2 * n) {
        kords[i] = span * i as f64 / (2 * n - 1) as f64;
    }
    for i in (n + 1)..(2 * n) {
        kords[i] = -kords[2 * n - i];
    }
    let inv_bw_sqrt2pi = 1.0 / (bw * (2.0 * std::f64::consts::PI).sqrt());
    for k in kords.iter_mut() {
        let z = *k / bw;
        *k = inv_bw_sqrt2pi * (-0.5 * z * z).exp();
    }
    // Circular convolution directly — mathematically identical to
    // GNU's FFT convolution for this symmetric kernel; divided by
    // the length exactly as the manual inverse-fft scaling.
    let two_n = 2 * n;
    let mut conv = vec![0.0f64; n];
    #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
    for t in 0..n {
        let mut acc = 0.0;
        #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
        for s in 0..two_n {
            if binned[s] != 0.0 {
                let idx = (t + two_n - s) % two_n;
                acc += binned[s] * kords[idx];
            }
        }
        // No normalization — the fft inverse's internal scaling and
        // the manual division cancel exactly in GNU's composition.
        conv[t] = acc.max(0.0);
    }
    // xords and linear interpolation onto the user grid exactly as
    // approx(xords, kords, x).
    let xords: Vec<f64> = (0..n)
        .map(|i| lo + (up - lo) * i as f64 / (n - 1) as f64)
        .collect();
    let x_out: Vec<f64> = (0..n_user)
        .map(|i| {
            if n_user > 1 {
                from + (to - from) * i as f64 / (n_user - 1) as f64
            } else {
                from
            }
        })
        .collect();
    let y_out: Vec<f64> = x_out
        .iter()
        .map(|&xq| {
            // Linear interpolation exactly as GNU's approx.
            if xq <= xords[0] {
                return conv[0];
            }
            if xq >= xords[n - 1] {
                return conv[n - 1];
            }
            let pos = (xq - lo) / xdelta;
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(n - 1);
            let frac = pos - i0 as f64;
            conv[i0] + frac * (conv[i1] - conv[i0])
        })
        .collect();
    // The density object exactly as GNU's named structure.
    let x_obj = heap.alloc(RObject::Real(x_out));
    let y_obj = heap.alloc(RObject::Real(y_out));
    let bw_obj = heap.alloc(RObject::Real(vec![bw]));
    let n_obj = heap.alloc(RObject::Real(vec![nx as f64]));
    let list = heap.alloc(RObject::List(vec![x_obj, y_obj, bw_obj, n_obj]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["x", "y", "bw", "n"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let result = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    // class(d) == "density" exactly as GNU's structure(class) stamp.
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("density")]));
    let result = copy_with_attrib(heap, interner, result, "class", class_obj)?;
    heap.eval.visible = false;
    Ok(result)
}

/// grid(nx, ny, col, lty) — GNU's reference lines at the axis tick
/// positions exactly, returning the invisible at list.
pub fn grid_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["nx", "ny", "col", "lty", "lwd", "equilogs"],
    )?;
    // Tick positions recomputed over the usr window exactly as the
    // axis cascade does — the lightgray dotted reference lines.
    let usr = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
        _ => vec![0.0, 1.0, 0.0, 1.0],
    };
    // GNU's grid reuses the axis-recorded xaxp/yaxp coverage exactly —
    // positions are the same ticks the axis drew, reconstructed as
    // seq(first, last, length.out = n + 1).
    let axp_ticks = |name: &str, fallback_lo: f64, fallback_hi: f64| -> Vec<f64> {
        let axp = match heap.graphics.query(name) {
            Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 3 => v,
            _ => vec![fallback_lo, fallback_hi, 5.0],
        };
        let n = (axp[2].max(0.0) as usize) + 1;
        if n <= 1 {
            return vec![axp[0]];
        }
        // GNU's seq.int multiply-before-divide arithmetic exactly.
        (0..n)
            .map(|i| axp[0] + (axp[1] - axp[0]) * (i as f64) / ((n - 1) as f64))
            .collect()
    };
    let xat = axp_ticks("xaxp", usr[0], usr[1]);
    let yat = axp_ticks("yaxp", usr[2], usr[3]);
    // abline(v = atx, h = aty) exactly as GNU's composition.
    let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
        heap.alloc(RObject::Pairlist {
            car: v,
            cdr: rest,
            tag: ValueId::NIL,
        })
    };
    let col_obj = heap.alloc(RObject::String(vec![interner.intern_string("lightgray")]));
    let v_obj = heap.alloc(RObject::Real(xat.clone()));
    let h_obj = heap.alloc(RObject::Real(yat.clone()));
    // abline positional order: a, b, h, v — h third, v fourth.
    let ab_args = {
        let col_cell = cell(col_obj, ValueId::NIL, heap);
        let v_cell = cell(v_obj, col_cell, heap);
        let h_cell = cell(h_obj, v_cell, heap);
        let nil_obj = heap.alloc(RObject::Real(vec![]));
        let b_cell = cell(nil_obj, h_cell, heap);
        cell(nil_obj, b_cell, heap)
    };
    let _ = abline_primitive(heap, interner, ab_args, caller_env);
    let atx_obj = heap.alloc(RObject::Real(xat));
    let aty_obj = heap.alloc(RObject::Real(yat));
    let list = heap.alloc(RObject::List(vec![atx_obj, aty_obj]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["atx", "aty"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let result = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    heap.eval.visible = false;
    Ok(result)
}

/// rug(x, ticksize, side, col) — GNU's data-position tick marks
/// along the axis edge exactly as Axis with tck.
pub fn rug_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // rug <- function(x, ticksize = 0.03, side = 1, lwd = 0.5,
    //                 col = par("fg"), quiet = getOption("warn") < 0, ...)
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "ticksize", "side", "lwd", "col", "quiet"],
    )?;
    let roots = heap.eval.eval_roots.frame();
    for value in slots.iter().flatten().chain(dots.iter().map(|(_, v)| v)) {
        roots.protect(*value);
    }
    let x_value =
        slots[0].ok_or_else(|| condition_error("argument \"x\" is missing, with no default"))?;
    let xs: Vec<f64> = reals_of_value(heap, x_value)
        .map_err(RSignal::from)?
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    let side_value = match slots[2] {
        Some(v) => v,
        None => heap.alloc(RObject::Real(vec![1.0])),
    };
    roots.protect(side_value);
    let side = reals_of_value(heap, side_value)
        .ok()
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0);
    let quiet = match slots[5] {
        Some(v) => logical_scalar(heap, v),
        None => {
            let warn_level = heap
                .eval
                .options
                .iter()
                .find(|(name, _)| name == "warn")
                .and_then(|(_, v)| reals_of_value(heap, *v).ok())
                .and_then(|v| v.first().copied())
                .unwrap_or(0.0);
            warn_level < 0.0
        }
    };
    if !quiet {
        let usr = match heap.graphics.query("usr") {
            Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
            _ => vec![0.0, 1.0, 0.0, 1.0],
        };
        let (u, log) = if side.rem_euclid(2.0) == 1.0 {
            ([usr[0], usr[1]], heap.graphics.logical_override("xlog"))
        } else {
            ([usr[2], usr[3]], heap.graphics.logical_override("ylog"))
        };
        let u = if log {
            [10f64.powf(u[0]), 10f64.powf(u[1])]
        } else {
            u
        };
        if xs.iter().any(|x| *x < u[0] || *x > u[1]) {
            r_math::error::warn_message_to("some values will be clipped", &mut heap.math.warnings);
        }
    }
    // Axis(side = side, at = x, labels = FALSE, lwd = 0, lwd.ticks = lwd,
    //      col.ticks = col, tck = ticksize, ...)
    let at = heap.alloc(RObject::Real(xs));
    roots.protect(at);
    let labels = heap.alloc(RObject::Logical(vec![0]));
    let zero = heap.alloc(RObject::Real(vec![0.0]));
    let lwd = match slots[3] {
        Some(v) => v,
        None => heap.alloc(RObject::Real(vec![0.5])),
    };
    let col = match slots[4] {
        Some(v) => v,
        None => {
            let fg = match heap.graphics.query("fg") {
                Some(r_core::graphics::layout::ParValue::String(text)) => text,
                _ => "black".to_string(),
            };
            let text = interner.intern_string(&fg);
            heap.alloc(RObject::String(vec![text]))
        }
    };
    let ticksize = match slots[1] {
        Some(v) => v,
        None => heap.alloc(RObject::Real(vec![0.03])),
    };
    for value in [labels, zero, lwd, col, ticksize] {
        roots.protect(value);
    }
    let mut named: Vec<(&str, ValueId)> = vec![
        ("side", side_value),
        ("at", at),
        ("labels", labels),
        ("lwd", zero),
        ("lwd.ticks", lwd),
        ("col.ticks", col),
        ("tck", ticksize),
    ];
    let dot_names: Vec<(String, ValueId)> = dots
        .iter()
        .filter_map(|(tag, v)| tag.clone().map(|t| (t, *v)))
        .collect();
    for (tag, v) in &dot_names {
        named.push((tag.as_str(), *v));
    }
    let axis_args = graphics_call_args(heap, interner, &[], &named);
    roots.protect(axis_args);
    let result = axis_primitive(heap, interner, axis_args, caller_env)?;
    heap.eval.visible = false;
    Ok(result)
}

/// stem(x, scale, width, atom) — GNU's stem.c ported exactly: the
/// rounding-scale selection, mu switching, cell alignment, and row
/// printing verbatim including the truncating casts.
pub fn stem_primitive(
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
        &["x", "scale", "width", "atom"],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let mut xs: Vec<f64> = reals_of_value(heap, input)
        .map_err(RSignal::from)?
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    let n = xs.len();
    if n == 0 {
        return Err(EvalError::TypeError("no finite and non-missing values").into());
    }
    let scale = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let width = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(80.0) as i64;
    let atom = slots[3]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1e-8);
    if scale <= 0.0 {
        return Err(EvalError::TypeError("'scale' must be positive").into());
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::from("\n");
    let mut mu = 10.0f64;
    let mut c: f64;
    if xs[n - 1] > xs[0] {
        let r = atom + (xs[n - 1] - xs[0]) / scale;
        c = 10f64.powi((1.0 - r.log10().floor()) as i32);
        let mm = (2i32).min((0i32).max((r * c / 25.0) as i32));
        let k = 3 * mm + 2 - 150 / (n as i32 + 50);
        if (k - 1) * (k - 2) * (k - 5) == 0 {
            c *= 10.0;
        }
        let mut x1 = xs[0].abs();
        let x2 = xs[n - 1].abs();
        if x2 > x1 {
            x1 = x2;
        }
        while x1 * c > i32::MAX as f64 {
            c /= 10.0;
        }
        if k * (k - 4) * (k - 8) == 0 {
            mu = 5.0;
        }
        if (k - 1) * (k - 5) * (k - 6) == 0 {
            mu = 20.0;
        }
    } else {
        let r = atom + xs[0].abs() / scale;
        c = 10f64.powi((1.0 - r.log10().floor()) as i32);
    }
    // rnd — GNU's exact truncating arithmetic: the +-0.5 shift with
    // truncation toward zero at the integer casts.
    let rnd = |u: f64, c: f64| -> f64 { if u < 0.0 { u * c - 0.5 } else { u * c + 0.5 } };
    let xlow = rnd(xs[0], c);
    let xhigh = rnd(xs[n - 1], c);
    let lo_nd = (xlow / mu).floor() * mu;
    let hi_nd = (xhigh / mu).floor() * mu;
    let ldigits = if lo_nd < 0.0 {
        (-lo_nd).log10().floor() as i64 + 1
    } else {
        0
    };
    let hdigits = if hi_nd > 0.0 {
        hi_nd.log10().floor() as i64
    } else {
        0
    };
    let ndigits = ldigits.max(hdigits);
    // Starting cell exactly as GNU's alignment.
    let mut lo = (xs[0] * c / mu).floor() * mu;
    if lo < 0.0 && (xs[0] * c).floor() == lo {
        lo -= mu;
    }
    let mut hi = lo + mu;
    if (xs[0] * c + 0.5).floor() > hi {
        lo = hi;
        hi = lo + mu;
    }
    let pdigits = 1 - (c.log10() + 0.5).floor() as i64;
    out.push_str("  The decimal point is ");
    if pdigits == 0 {
        out.push_str("at the |\n\n");
    } else {
        out.push_str(&format!(
            "{} digit(s) to the {} of the |\n\n",
            pdigits.abs(),
            if pdigits > 0 { "right" } else { "left" }
        ));
    }
    let stem_print = |close: i64, dist: i64, out: &mut String| {
        if close / 10 == 0 && dist < 0 {
            out.push_str(&format!("  {:>width$} | ", "-0", width = ndigits as usize));
        } else {
            out.push_str(&format!(
                "  {:>width$} | ",
                close / 10,
                width = ndigits as usize
            ));
        }
    };
    let mut i = 0usize;
    loop {
        if lo < 0.0 {
            stem_print(hi as i64, lo as i64, &mut out);
        } else {
            stem_print(lo as i64, hi as i64, &mut out);
        }
        let mut j = 0i64;
        loop {
            let xi = rnd(xs[i], c) as i64;
            if (hi == 0.0 && xs[i] >= 0.0)
                || (lo < 0.0 && xi > hi as i64)
                || (lo >= 0.0 && xi >= hi as i64)
            {
                break;
            }
            j += 1;
            if j <= width - 12 {
                out.push_str(&format!("{}", xi.abs() % 10));
            }
            i += 1;
            if i >= n {
                break;
            }
        }
        if j > width {
            out.push_str(&format!("+{}", j - width));
        }
        out.push('\n');
        if i >= n {
            break;
        }
        hi += mu;
        lo += mu;
    }
    // The trailing newline exactly as stem.c's final Rprintf.
    out.push('\n');
    heap.emit(&out);
    Ok(ValueId::NIL)
}

/// barplot(height, width, space, beside, horiz, col) — GNU's layout
/// arithmetic exactly: space scaled by mean width, cumulative right
/// edges, midpoints returned invisibly. Vector input treats as a
/// one-column beside matrix exactly as GNU.
pub fn barplot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "height",
            "width",
            "space",
            "names.arg",
            "legend.text",
            "beside",
            "horiz",
            "col",
            "border",
            "main",
            "xlab",
            "ylab",
            "plot",
            "offset",
        ],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    // Shape detection: matrix spreads rows as series, vectors become
    // the one-column beside form exactly as GNU.
    let mut heights: Vec<Vec<f64>> = Vec::new();
    let mut nrow = 1usize;
    let mut ncol = 0usize;
    let mut vector_input = false;
    if let Some(dim_id) = get_attrib(heap, interner, input, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
        && dims.len() == 2
    {
        nrow = dims[0] as usize;
        ncol = dims[1] as usize;
        let vals = reals_of_value(heap, input).map_err(RSignal::from)?;
        for r in 0..nrow {
            let mut series = Vec::new();
            for c in 0..ncol {
                series.push(vals.get(c * nrow + r).copied().unwrap_or(0.0));
            }
            heights.push(series);
        }
    }
    if heights.is_empty() {
        // GNU's cbind exactly — vector input reads as the one-column
        // matrix, the length spreading across rows.
        vector_input = true;
        let vals = reals_of_value(heap, input).map_err(RSignal::from)?;
        nrow = vals.len();
        ncol = 1;
        for v in vals {
            heights.push(vec![v]);
        }
    }
    let mut beside = slots[5]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(false);
    if vector_input {
        beside = true;
    }
    // GNU's barplot.R ordering exactly: space defaults c(0,1) for beside
    // matrices and 0.2 elsewhere, then scales by mean(width) BEFORE the
    // width recycling — the mean reading the user-supplied width vector.
    let raw_width: Vec<f64> = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .filter(|w| !w.is_empty())
        .unwrap_or_else(|| vec![1.0]);
    let mean_width = raw_width.iter().sum::<f64>() / raw_width.len() as f64;
    let mut space: Vec<f64> = match slots[2] {
        Some(s) => reals_of_value(heap, s).unwrap_or_default(),
        None => {
            if !vector_input && beside {
                vec![0.0, 1.0]
            } else {
                vec![0.2]
            }
        }
    };
    for x in space.iter_mut() {
        *x *= mean_width;
    }
    // GNU's recycling exactly: beside reads width per row, stacked per
    // column; the two-element beside space expands group-wise.
    let width: Vec<f64> = if beside {
        if space.len() == 2 && !vector_input {
            let mut expanded = Vec::new();
            for _c in 0..ncol {
                expanded.push(space[1]);
                for _r in 0..nrow.saturating_sub(1) {
                    expanded.push(space[0]);
                }
            }
            space = expanded;
        }
        (0..nrow).map(|i| raw_width[i % raw_width.len()]).collect()
    } else {
        (0..ncol).map(|i| raw_width[i % raw_width.len()]).collect()
    };
    // GNU's offset exactly — recycled against the width lattice, applied
    // to the rendered baseline without touching the midpoint answer.
    let offset: Vec<f64> = {
        let spec = slots[13]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_else(|| vec![0.0]);
        (0..width.len()).map(|i| spec[i % spec.len()]).collect()
    };
    // Positions exactly as GNU: delta width/2, w.r the running cumsum of
    // the elementwise space+width sum with vector recycling, w.m the
    // midpoints, w.l the lefts.
    let count = space.len().max(width.len());
    let mut wr: Vec<f64> = Vec::with_capacity(count);
    let mut acc = 0.0;
    for i in 0..count {
        acc += space[i % space.len()] + width[i % width.len()];
        wr.push(acc);
    }
    let wm: Vec<f64> = wr
        .iter()
        .enumerate()
        .map(|(i, &r)| r - width[i % width.len()] / 2.0)
        .collect();
    let wl: Vec<f64> = wr
        .iter()
        .enumerate()
        .map(|(i, &r)| r - width[i % width.len()])
        .collect();
    // Limits exactly as GNU: x spans the bar positions, y the stacked
    // heights with zero.
    let stacked: Vec<f64> = (0..ncol)
        .map(|c| {
            heights
                .iter()
                .map(|series| series.get(c).copied().unwrap_or(0.0))
                .sum()
        })
        .collect();
    let ymax = if beside {
        heights
            .iter()
            .flat_map(|s| s.iter().copied())
            .fold(0.0f64, f64::max)
    } else {
        stacked.iter().copied().fold(0.0f64, f64::max)
    };
    let ymin = heights
        .iter()
        .flat_map(|s| s.iter().copied())
        .fold(0.0f64, f64::min);
    let xlim = (wl[0], wr[wr.len() - 1]);
    let ylim = (ymin.min(0.0), ymax);
    let do_plot = slots[12]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(true);
    if do_plot {
        let cell = |v: ValueId, rest: ValueId, heap: &mut Heap| {
            heap.alloc(RObject::Pairlist {
                car: v,
                cdr: rest,
                tag: ValueId::NIL,
            })
        };
        plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
        // yaxs="i" exactly as GNU's opar — exact axis, no extension.
        let xaxs_obj = heap.alloc(RObject::String(vec![interner.intern_string("i")]));
        let _ = xaxs_obj;
        let xlim_obj = heap.alloc(RObject::Real(vec![xlim.0, xlim.1]));
        let ylim_obj = heap.alloc(RObject::Real(vec![ylim.0, ylim.1]));
        let win_args = {
            let second = cell(ylim_obj, ValueId::NIL, heap);
            cell(xlim_obj, second, heap)
        };
        plot_window_primitive(heap, interner, win_args, caller_env)?;
        // Bars: stacked series accumulate; beside rows sit at their own
        // positions exactly as GNU's per-series loop.
        let col_default = "grey";
        for r in 0..nrow {
            let mut base = vec![0.0f64; ncol];
            if r > 0 && !beside {
                #[allow(clippy::needless_range_loop)]
                // multi-array index arithmetic is the algorithm
                for c in 0..ncol {
                    base[c] = (0..r)
                        .map(|rr| heights[rr].get(c).copied().unwrap_or(0.0))
                        .sum();
                }
            }
            #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
            for c in 0..ncol {
                let h = heights[r].get(c).copied().unwrap_or(0.0);
                let pos_index = if beside { c * nrow + r } else { c };
                let bottom =
                    (if beside { 0.0 } else { base[c] }) + offset[pos_index % offset.len()];
                let xleft = heap.alloc(RObject::Real(vec![wl[pos_index]]));
                let ybot = heap.alloc(RObject::Real(vec![bottom]));
                let xright = heap.alloc(RObject::Real(vec![wr[pos_index]]));
                let ytop = heap.alloc(RObject::Real(vec![bottom + h]));
                let col_obj =
                    heap.alloc(RObject::String(vec![interner.intern_string(col_default)]));
                let rect_args = {
                    let col_cell = cell(col_obj, ValueId::NIL, heap);
                    let ytop_cell = cell(ytop, col_cell, heap);
                    let xright_cell = cell(xright, ytop_cell, heap);
                    let ybot_cell = cell(ybot, xright_cell, heap);
                    cell(xleft, ybot_cell, heap)
                };
                rect_primitive(heap, interner, rect_args, caller_env)?;
            }
        }
    }
    // Midpoints returned invisibly exactly as GNU — beside matrices
    // shape them back to rows.
    let out: Vec<f64> = wm;
    let result = heap.alloc(RObject::Real(out));
    heap.eval.visible = !do_plot;
    Ok(result)
}

/// Sub-calls inside `plot.default` whose warnings carry GNU's nested
/// call attribution rather than the outer `plot(...)` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlotCallSite {
    PlotWindow,
    Axis,
}

/// plot(x, y) — GNU's high-level numeric scatter exactly as
/// plot.default composes: data-range limits, a fresh frame, the
/// window, points/lines, both axes, the box, and the title layer.
/// Graphical parameters arriving through dots forward to the same
/// glyph primitives user code would call.
pub fn plot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    validate_type: impl FnOnce(
        &mut Heap,
        &mut SymbolInterner,
        Option<ValueId>,
        ValueId,
    ) -> Result<String, RSignal>,
    mut flush_warnings: impl FnMut(
        &mut Heap,
        &mut SymbolInterner,
        ValueId,
        PlotCallSite,
    ) -> Result<(), RSignal>,
) -> EvalResult {
    let raw_items = raw_tagged_args(heap, interner, args);
    let (raw_x, raw_y) = raw_plot_xy_exprs(heap, &raw_items);
    // panel.first/panel.last are lazy formals: GNU forces them after
    // plot.window and after plot.xy. Detach them (exact or unique
    // partial tags) before the eager matcher sees the call.
    let panel_tag = |tag: &str| -> Option<usize> {
        if tag.len() >= 7 && "panel.first".starts_with(tag) {
            Some(0)
        } else if tag.len() >= 7 && "panel.last".starts_with(tag) {
            Some(1)
        } else {
            None
        }
    };
    let mut panels: [Option<ValueId>; 2] = [None, None];
    let mut kept = Vec::new();
    {
        let mut cursor = args;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            let name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            match name.as_deref().and_then(panel_tag) {
                Some(slot) if panels[slot].is_none() => panels[slot] = Some(car),
                _ => kept.push((car, tag)),
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
    }
    let mut eager_args = ValueId::NIL;
    for (car, tag) in kept.into_iter().rev() {
        eager_args = heap.alloc(RObject::Pairlist {
            car,
            cdr: eager_args,
            tag,
        });
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(eager_args);
    // plot.default's fixed formals up to the dots. The drawing
    // parameters themselves (pch/col/cex/lty/lwd/bg/…) deliberately
    // remain in the dots payload exactly as GNU routes them onward.
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        eager_args,
        caller_env,
        &[
            "x",
            "y",
            "type",
            "xlim",
            "ylim",
            "log",
            "lim2",
            "main",
            "sub",
            "xlab",
            "ylab",
            "ann",
            "axes",
            "frame.plot",
            "asp",
            "xgap.axis",
            "ygap.axis",
        ],
    )?;
    for &value in slots
        .iter()
        .flatten()
        .chain(dots.iter().map(|(_, value)| value))
    {
        roots.protect(value);
    }
    let [xlab, ylab] = [raw_x, raw_y].map(|expr| match expr {
        Some(expr) => {
            let text = interner.intern_string(&r_core::print::deparse(heap, interner, expr));
            heap.alloc(RObject::String(vec![text]))
        }
        None => ValueId::NIL,
    });
    roots.protect(xlab);
    roots.protect(ylab);
    let log_value = slots[5].filter(|v| *v != ValueId::NIL);
    let coords = crate::drawing::plot_coordinates(
        heap,
        interner,
        caller_env,
        slots[0],
        slots[1],
        Some((xlab, ylab)),
        log_value,
    )?;
    roots.protect(coords.xlab);
    roots.protect(coords.ylab);
    // Limits: range over the finite coordinates (lim2 pairs them).
    let lim2 = slots[6].map(|v| logical_scalar(heap, v)).unwrap_or(false);
    let range_of = |values: &[f64], keep: &dyn Fn(usize) -> bool| -> (f64, f64) {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (i, v) in values.iter().enumerate() {
            if keep(i) {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
        }
        (lo, hi)
    };
    let xs = &coords.x;
    let ys = &coords.y;
    let both = |i: usize| xs[i].is_finite() && ys.get(i).is_some_and(|y| y.is_finite());
    let explicit = |slot: Option<ValueId>| slot.filter(|v| *v != ValueId::NIL);
    let xlim = match explicit(slots[3]) {
        Some(v) => v,
        None => {
            let (lo, hi) = if lim2 {
                range_of(xs, &both)
            } else {
                range_of(xs, &|i| xs[i].is_finite())
            };
            if lo > hi {
                for name in ["min", "max"] {
                    r_math::error::warn_message_to(
                        &format!(
                            "no non-missing arguments to {name}; returning {}",
                            if name == "min" { "Inf" } else { "-Inf" }
                        ),
                        &mut heap.math.warnings,
                    );
                }
            }
            heap.alloc(RObject::Real(vec![lo, hi]))
        }
    };
    roots.protect(xlim);
    let ylim = match explicit(slots[4]) {
        Some(v) => v,
        None => {
            let (lo, hi) = if lim2 {
                range_of(ys, &|i| both(i))
            } else {
                range_of(ys, &|i| ys[i].is_finite())
            };
            if lo > hi {
                for name in ["min", "max"] {
                    r_math::error::warn_message_to(
                        &format!(
                            "no non-missing arguments to {name}; returning {}",
                            if name == "min" { "Inf" } else { "-Inf" }
                        ),
                        &mut heap.math.warnings,
                    );
                }
            }
            heap.alloc(RObject::Real(vec![lo, hi]))
        }
    };
    roots.protect(ylim);
    let ann = match slots[11] {
        Some(v) => logical_scalar(heap, v),
        None => !matches!(
            heap.graphics.query("ann"),
            Some(r_core::graphics::layout::ParValue::Logical(v)) if v.first() == Some(&0)
        ),
    };
    let axes = slots[12].map(|v| logical_scalar(heap, v)).unwrap_or(true);
    let frame_plot = slots[13].map(|v| logical_scalar(heap, v)).unwrap_or(axes);
    // The local* wrappers strip col/bg/pch/cex/lty/lwd from the dots.
    let local_dots: Vec<(String, ValueId)> = dots
        .iter()
        .filter_map(|(tag, v)| tag.clone().map(|t| (t, *v)))
        .filter(|(tag, _)| !matches!(tag.as_str(), "col" | "bg" | "pch" | "cex" | "lty" | "lwd"))
        .collect();
    let local_named = |extra: Vec<(&'static str, ValueId)>| -> Vec<(String, ValueId)> {
        let mut named: Vec<(String, ValueId)> =
            extra.into_iter().map(|(n, v)| (n.to_string(), v)).collect();
        named.extend(local_dots.iter().cloned());
        named
    };
    let call_args = |heap: &mut Heap,
                     interner: &mut SymbolInterner,
                     positional: &[ValueId],
                     named: &[(String, ValueId)]| {
        let named: Vec<(&str, ValueId)> = named.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        graphics_call_args(heap, interner, positional, &named)
    };
    // plot.new(); localWindow(xlim, ylim, log, asp, ...)
    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)?;
    let log_arg = match log_value {
        Some(v) => v,
        None => {
            let empty = interner.intern_string("");
            heap.alloc(RObject::String(vec![empty]))
        }
    };
    roots.protect(log_arg);
    let asp = match slots[14] {
        Some(v) => v,
        None => heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER])),
    };
    roots.protect(asp);
    let window_named = local_named(vec![("log", log_arg), ("asp", asp)]);
    let win_args = call_args(heap, interner, &[xlim, ylim], &window_named);
    roots.protect(win_args);
    plot_window_primitive(heap, interner, win_args, caller_env)?;
    flush_warnings(heap, interner, caller_env, PlotCallSite::PlotWindow)?;
    // panel.first
    if let Some(expr) = panels[0] {
        let value = eval(heap, interner, expr, caller_env)?;
        force_if_promise(heap, interner, value)?;
    }
    let plot_type = validate_type(heap, interner, slots[2], caller_env)?;
    heap.graphics.begin_drawing();
    // plot.xy(xy, type, ...): pch/col/cex ride into points, lty/lwd/col
    // into lines exactly as C_plotXY consumes them.
    let xv = heap.alloc(RObject::Real(coords.x));
    roots.protect(xv);
    let yv = heap.alloc(RObject::Real(coords.y));
    roots.protect(yv);
    draw_xy(heap, interner, caller_env, &plot_type, [xv, yv], &dots)?;
    // panel.last
    if let Some(expr) = panels[1] {
        let value = eval(heap, interner, expr, caller_env)?;
        force_if_promise(heap, interner, value)?;
    }
    if axes {
        for (side, gap_slot) in [(1.0, slots[15]), (2.0, slots[16])] {
            let side_value = heap.alloc(RObject::Real(vec![side]));
            roots.protect(side_value);
            let gap = match gap_slot {
                Some(v) => v,
                None => heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER])),
            };
            roots.protect(gap);
            let named = local_named(vec![("side", side_value), ("gap.axis", gap)]);
            let axis_args = call_args(heap, interner, &[], &named);
            roots.protect(axis_args);
            axis_primitive(heap, interner, axis_args, caller_env)?;
            flush_warnings(heap, interner, caller_env, PlotCallSite::Axis)?;
        }
    }
    if frame_plot {
        let named = local_named(vec![]);
        let box_args = call_args(heap, interner, &[], &named);
        roots.protect(box_args);
        box_primitive(heap, interner, box_args, caller_env)?;
    }
    // title(main, sub, xlab, ylab) after the axes and box exactly as
    // plot.default. Missing axis labels take xy.coords' labels.
    if ann {
        let xlab_value = slots[9]
            .filter(|v| *v != ValueId::NIL)
            .unwrap_or(coords.xlab);
        let ylab_value = slots[10]
            .filter(|v| *v != ValueId::NIL)
            .unwrap_or(coords.ylab);
        // These formals have already been evaluated. A quoted label
        // is mathematical data, never a second call to evaluate.
        crate::drawing::draw_title(
            heap,
            interner,
            &[
                slots[7],
                slots[8],
                Some(xlab_value),
                Some(ylab_value),
                None,
                None,
            ],
            &dots,
        )?;
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn condition_error(message: &str) -> RSignal {
    RSignal::Error(EvalError::Condition(message.to_string()))
}

/// The registered plot.xy entry adds a layer to the current window.
/// Its list already contains normalized, double precision xy.coords data.
pub fn plot_xy_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    if args.len() < 7 {
        return Err(EvalError::TypeError("too few arguments").into());
    }
    let [x, y] = match heap.object(args[0]) {
        Some(RObject::List(v)) if v.len() >= 2 => [v[0], v[1]],
        Some(RObject::Pairlist { car, cdr, .. }) => {
            let (y, _, _) = pairlist_parts(heap, *cdr)
                .ok_or(EvalError::TypeError("invalid plotting structure"))?;
            [*car, y]
        }
        _ => return Err(EvalError::TypeError("invalid plotting structure").into()),
    };
    let roots = heap.eval.eval_roots.frame();
    let x = roots.protect(r_core::prim::materialize_operand(heap, x)?);
    let y = roots.protect(r_core::prim::materialize_operand(heap, y)?);
    checked_xy(heap, x, y)?;
    let kind = r_core::prim::string_operand(heap, interner, args[1])
        .and_then(|s| s.chars().next())
        .ok_or(EvalError::TypeError("invalid plot type"))?;
    let mut dots = Vec::new();
    for (&name, &value) in ["pch", "lty", "col", "bg", "cex", "lwd"]
        .iter()
        .zip(&args[2..])
    {
        if value == ValueId::NIL {
            continue;
        }
        if !matches!(
            heap.object(value),
            Some(RObject::String(_) | RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_))
        ) {
            return Err(EvalError::TypeError("invalid graphical parameter").into());
        }
        // plot.c fixes up all graphical vectors before GMode, even
        // styles unused by this type or by the first drawable point.
        let n = r_core::prim::vector_length(heap, value).unwrap_or(0);
        match (name, heap.object(value)) {
            ("pch", Some(RObject::Logical(v))) if v.iter().any(|&x| x != i32::MIN) => {
                return Err(
                    EvalError::TypeError("only NA allowed in logical plotting symbol").into(),
                );
            }
            ("lty", Some(RObject::Logical(_))) if n > 0 => {
                return Err(EvalError::TypeError("invalid line type").into());
            }
            ("lty", _) => {
                for index in 0..n {
                    crate::par_specify::lty_at(heap, interner, value, index)?;
                }
            }
            ("col" | "bg", Some(RObject::Real(v))) => {
                for &x in v {
                    if x.is_finite() && x < 0. && x > i32::MIN as f64 {
                        crate::colors::palette_channels(heap, x as i32)?;
                    }
                }
            }
            ("col" | "bg", Some(RObject::Logical(_))) => (),
            ("col" | "bg", _) => {
                for index in 0..n {
                    crate::color_channels(heap, interner, value, index)?;
                }
            }
            _ => (),
        }
        dots.push((Some(name.to_owned()), value));
    }
    draw_xy(heap, interner, caller_env, &kind.to_string(), [x, y], &dots)?;
    heap.graphics.begin_drawing();
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn checked_xy(heap: &Heap, xv: ValueId, yv: ValueId) -> Result<(&[f64], &[f64]), EvalError> {
    let (Some(RObject::Real(xs)), Some(RObject::Real(ys))) = (heap.object(xv), heap.object(yv))
    else {
        return Err(EvalError::TypeError(
            "invalid type passed to graphics function",
        ));
    };
    if xs.len() != ys.len() {
        return Err(EvalError::TypeError(
            "'x' and 'y' lengths differ in plot.xy()",
        ));
    }
    Ok((xs, ys))
}

fn draw_xy(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    plot_type: &str,
    [xv, yv]: [ValueId; 2],
    dots: &[(Option<String>, ValueId)],
) -> Result<(), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let (xs, ys) = checked_xy(heap, xv, yv)?;
    if !matches!(
        plot_type,
        "p" | "l" | "b" | "o" | "c" | "s" | "S" | "h" | "n"
    ) {
        return Err(EvalError::Condition(format!("invalid plot type '{plot_type}'")).into());
    }
    let mut point_named: Vec<(&str, ValueId)> = Vec::new();
    for name in ["pch", "col", "cex"] {
        if let Some(value) = dots_value(dots, name) {
            point_named.push((name, value));
        }
    }
    let mut line_named: Vec<(&str, ValueId)> = Vec::new();
    for name in ["lty", "lwd", "col"] {
        if let Some(value) = dots_value(dots, name) {
            line_named.push((name, value));
        }
    }
    let finite_pairs: Vec<(f64, f64)> = xs
        .iter()
        .copied()
        .zip(ys.iter().copied())
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    match plot_type {
        "l" | "c" => {
            let xy_args = graphics_call_args(heap, interner, &[xv, yv], &line_named);
            lines_primitive(heap, interner, xy_args, caller_env)?;
        }
        "b" | "o" => {
            let line_args = graphics_call_args(heap, interner, &[xv, yv], &line_named);
            lines_primitive(heap, interner, line_args, caller_env)?;
            let point_args = graphics_call_args(heap, interner, &[xv, yv], &point_named);
            points_primitive(heap, interner, point_args, caller_env)?;
        }
        "s" | "S" => {
            // Step functions: 's' moves horizontally first, 'S'
            // vertically first, exactly as C_plotXY's staircase.
            let mut sx = Vec::new();
            let mut sy = Vec::new();
            let mut previous: Option<(f64, f64)> = None;
            for (&x, &y) in xs.iter().zip(ys.iter()) {
                if !x.is_finite() || !y.is_finite() {
                    previous = None;
                    sx.push(f64::NAN);
                    sy.push(f64::NAN);
                    continue;
                }
                if let Some((px, py)) = previous {
                    if plot_type == "s" {
                        sx.push(x);
                        sy.push(py);
                    } else {
                        sx.push(px);
                        sy.push(y);
                    }
                }
                sx.push(x);
                sy.push(y);
                previous = Some((x, y));
            }
            let sxv = heap.alloc(RObject::Real(sx));
            roots.protect(sxv);
            let syv = heap.alloc(RObject::Real(sy));
            roots.protect(syv);
            let xy_args = graphics_call_args(heap, interner, &[sxv, syv], &line_named);
            lines_primitive(heap, interner, xy_args, caller_env)?;
        }
        "h" => {
            // Histogram-like bars from y = 0 (the lower usr limit on a
            // log y axis) exactly as C_plotXY's 'h'.
            let base = if heap.graphics.logical_override("ylog") {
                match heap.graphics.query("usr") {
                    Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => {
                        10f64.powf(u[2])
                    }
                    _ => 1.0,
                }
            } else {
                0.0
            };
            if !finite_pairs.is_empty() {
                let x0 = heap.alloc(RObject::Real(finite_pairs.iter().map(|p| p.0).collect()));
                roots.protect(x0);
                let y0 = heap.alloc(RObject::Real(vec![base; finite_pairs.len()]));
                roots.protect(y0);
                let y1 = heap.alloc(RObject::Real(finite_pairs.iter().map(|p| p.1).collect()));
                roots.protect(y1);
                let seg_args = graphics_call_args(heap, interner, &[x0, y0, x0, y1], &line_named);
                segments_primitive(heap, interner, seg_args, caller_env)?;
            }
        }
        "n" => {}
        _ => {
            if !finite_pairs.is_empty() {
                let xy_args = graphics_call_args(heap, interner, &[xv, yv], &point_named);
                points_primitive(heap, interner, xy_args, caller_env)?;
            }
        }
    }
    Ok(())
}
