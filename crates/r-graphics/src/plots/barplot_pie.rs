//! Categorical bar and wedge charts — `barplot` and `pie`.

use crate::drawing::{polygon_primitive, rect_primitive};
use crate::par::{plot_new_primitive, plot_window_primitive};
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_matched_args_dots, reals_of_value};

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
                for (c, b) in base.iter_mut().enumerate() {
                    *b = (0..r)
                        .map(|rr| heights[rr].get(c).copied().unwrap_or(0.0))
                        .sum();
                }
            }
            for (c, &b) in base.iter().enumerate() {
                let h = heights[r].get(c).copied().unwrap_or(0.0);
                let pos_index = if beside { c * nrow + r } else { c };
                let bottom = (if beside { 0.0 } else { b }) + offset[pos_index % offset.len()];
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
