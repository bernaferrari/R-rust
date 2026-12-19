//! High-level `plot` composition and the registered `plot.xy` layer entry.

use crate::axis::axis_primitive;
use crate::drawing::{box_primitive, lines_primitive, points_primitive, segments_primitive};
use crate::par::{
    dots_value, graphics_call_args, plot_new_primitive, plot_window_primitive, raw_plot_xy_exprs,
    raw_tagged_args,
};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_matched_args_dots, logical_scalar, pairlist_parts};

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
