//! Reference grids and marginal rugs — `grid` and `rug`.

use crate::axis::axis_primitive;
use crate::drawing::abline_primitive;
use crate::par::graphics_call_args;
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    copy_with_attrib, eval_matched_args, eval_matched_args_dots, logical_scalar, reals_of_value,
};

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

fn condition_error(message: &str) -> RSignal {
    RSignal::Error(EvalError::Condition(message.to_string()))
}
