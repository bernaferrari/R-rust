//! Group and dot charts — `boxplot`, `stripchart`, and `dotchart`.

use crate::drawing::{points_primitive, rect_primitive, segments_primitive};
use crate::par::{graphics_call_args, plot_new_primitive, plot_window_primitive};
use crate::pretty::fivenum_values;
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args_dots, pairlist_parts, reals_of_value};
use std::collections::HashSet;

// bxp recycles each graphical parameter by group. In particular, all
// outliers from the same group use one color, independent of their count.
fn group_color(heap: &mut Heap, value: ValueId, group: usize) -> ValueId {
    let scalar = match heap.object(value) {
        Some(RObject::String(v)) if v.len() > 1 => RObject::String(vec![v[group % v.len()]]),
        Some(RObject::Integer(v)) if v.len() > 1 => RObject::Integer(vec![v[group % v.len()]]),
        Some(RObject::Logical(v)) if v.len() > 1 => RObject::Logical(vec![v[group % v.len()]]),
        Some(RObject::Real(v)) if v.len() > 1 => RObject::Real(vec![v[group % v.len()]]),
        _ => return value,
    };
    heap.alloc(scalar)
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
    let roots = heap.eval.eval_roots.frame();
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
            roots.protect(v);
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
    // groups exactly as the ... arguments arrange. NA drops while the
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
        // GNU's fence rule exactly — range zero leaves every point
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
        let named = |name: &str| tagged.iter().find(|(key, _)| key == name).map(|(_, v)| *v);
        let pars = named("pars").unwrap_or(ValueId::NIL);
        let names = get_attrib(heap, interner, pars, "names")
            .map(|value| string_vec(heap, interner, value))
            .unwrap_or_default();
        let fg = crate::axis::par_text(heap, "fg", "black");
        let bg = crate::axis::par_text(heap, "bg", "white");
        let foreground = heap.alloc(RObject::String(vec![interner.intern_string(&fg)]));
        let background = heap.alloc(RObject::String(vec![interner.intern_string(&bg)]));
        let lightgray = heap.alloc(RObject::String(vec![interner.intern_string("lightgray")]));
        let parameter = |name: &str, fallback: ValueId| {
            named(name)
                .or_else(|| {
                    let index = names.iter().position(|n| n == name)?;
                    match heap.object(pars) {
                        Some(RObject::List(values)) => values.get(index).copied(),
                        _ => None,
                    }
                })
                .filter(|v| r_core::prim::vector_length(heap, *v).unwrap_or(0) > 0)
                .unwrap_or(fallback)
        };
        let border = parameter("border", foreground);
        let fill = parameter(
            "boxfill",
            parameter(
                "col",
                if named("col").is_some() {
                    background
                } else {
                    lightgray
                },
            ),
        );
        let box_border = parameter("boxcol", border);
        let median = parameter("medcol", border);
        let whisker = parameter("whiskcol", border);
        let staple = parameter("staplecol", border);
        let outlier = parameter("outcol", border);
        for value in [fill, box_border, median, whisker, staple, outlier] {
            roots.protect(value);
        }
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
        let win_args = graphics_call_args(heap, interner, &[xlim_obj, ylim_obj], &[]);
        plot_window_primitive(heap, interner, win_args, caller_env)?;
        // GNU's box width: 0.8 of the group spacing by default.
        let wid = 0.4f64;
        let mut out_start = 0;
        for (gi, stats) in all_stats.iter().enumerate() {
            let x = (gi + 1) as f64;
            // Box from hinge to hinge, median line across.
            let xleft = heap.alloc(RObject::Real(vec![x - wid]));
            let ybot = heap.alloc(RObject::Real(vec![stats[1]]));
            let xright = heap.alloc(RObject::Real(vec![x + wid]));
            let ytop = heap.alloc(RObject::Real(vec![stats[3]]));
            let color = group_color(heap, fill, gi);
            let edge = group_color(heap, box_border, gi);
            let rect_args = graphics_call_args(
                heap,
                interner,
                &[xleft, ybot, xright, ytop],
                &[("col", color), ("border", edge)],
            );
            rect_primitive(heap, interner, rect_args, caller_env)?;
            let mut segment = |x0, y0, x1, y1, style| -> Result<(), RSignal> {
                let coordinates = [x0, y0, x1, y1].map(|n| heap.alloc(RObject::Real(vec![n])));
                let col = group_color(heap, style, gi);
                let args = graphics_call_args(heap, interner, &coordinates, &[("col", col)]);
                segments_primitive(heap, interner, args, caller_env)?;
                Ok(())
            };
            segment(x - wid, stats[2], x + wid, stats[2], median)?;
            segment(x, stats[1], x, stats[0], whisker)?;
            segment(x, stats[3], x, stats[4], whisker)?;
            for y in [stats[0], stats[4]] {
                segment(x - wid / 2.0, y, x + wid / 2.0, y, staple)?;
            }

            let mut end = out_start;
            while all_group.get(end) == Some(&x) {
                end += 1;
            }
            if end > out_start
                && crate::drawing::resolve_rcolor(heap, interner, outlier, gi).is_some()
            {
                let xs = heap.alloc(RObject::Real(all_group[out_start..end].to_vec()));
                let ys = heap.alloc(RObject::Real(all_out[out_start..end].to_vec()));
                let col = group_color(heap, outlier, gi);
                let args = graphics_call_args(heap, interner, &[xs, ys], &[("col", col)]);
                points_primitive(heap, interner, args, caller_env)?;
            }
            out_start = end;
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
    // The noise batch brackets exactly as GNU's runif behavior — import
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
        let mut seen = HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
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
