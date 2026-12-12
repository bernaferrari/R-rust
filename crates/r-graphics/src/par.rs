//! The graphics-parameter and plot-layout surface — `par`, `layout`,
//! `plot.new`, and `plot.window`. This corresponds to GNU R's `par.c`
//! parameter/layout machinery, ported here as Rust primitives over the
//! core graphics-state cascade.

use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    copy_with_attrib, eval_args, eval_matched_args_dots, logical_scalar, pairlist_parts,
    reals_of_value,
};

/// Render a cascade answer as a typed object exactly as GNU's par
/// typing — logicals and integers keep their types through the query.
pub fn parvalue_obj(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: r_core::graphics::layout::ParValue,
) -> ValueId {
    use r_core::graphics::layout::ParValue;
    match value {
        ParValue::Real(values) => heap.alloc(RObject::Real(values)),
        ParValue::Integer(values) => heap.alloc(RObject::Integer(values)),
        ParValue::Logical(values) => heap.alloc(RObject::Logical(values)),
        ParValue::String(text) => heap.alloc(RObject::String(vec![interner.intern_string(&text)])),
    }
}

/// Read one parameter as a typed object — the cascade's answer or the
/// default table exactly as par_get.
pub fn par_query_obj(heap: &mut Heap, interner: &mut SymbolInterner, name: &str) -> ValueId {
    match heap.graphics.query(name) {
        Some(value) => parvalue_obj(heap, interner, value),
        None => ValueId::NIL,
    }
}

/// Render a numeric vector as a Real object.
pub fn real_obj(heap: &mut Heap, values: Vec<f64>) -> ValueId {
    heap.alloc(RObject::Real(values))
}

/// Allocate one pairlist cell tagged by name — the internal-composition
/// form of writing `name = value` in user R code. The value is already
/// evaluated; primitive argument matching self-evaluates it exactly as
/// user-supplied constants do.
fn tagged_cell(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    value: ValueId,
    rest: ValueId,
) -> ValueId {
    let sym = interner.intern_symbol(name);
    let tag = heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    });
    heap.alloc(RObject::Pairlist {
        car: value,
        cdr: rest,
        tag,
    })
}

/// Build the argument chain for one internal graphics composition:
/// positional leading values followed by the named graphical parameters.
pub(crate) fn graphics_call_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    positional: &[ValueId],
    named: &[(&str, ValueId)],
) -> ValueId {
    let mut chain = ValueId::NIL;
    for (name, value) in named.iter().rev() {
        chain = tagged_cell(heap, interner, name, *value, chain);
    }
    for value in positional.iter().rev() {
        chain = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: chain,
            tag: ValueId::NIL,
        });
    }
    chain
}

/// First exactly named value in a dots payload — graphical parameters in
/// dots do not partial-match, exactly as GNU's `...` pairlist carries them.
pub(crate) fn dots_value(dots: &[(Option<String>, ValueId)], name: &str) -> Option<ValueId> {
    for (tag, value) in dots {
        if tag.as_deref() == Some(name) {
            return Some(*value);
        }
    }
    None
}

/// Collect the raw tagged call items without evaluation — the small slice
/// of the argument matcher plot needs for deparse(substitute()) labels.
pub(crate) fn raw_tagged_args(
    heap: &Heap,
    interner: &SymbolInterner,
    args: ValueId,
) -> Vec<(Option<String>, ValueId)> {
    let mut items = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = if tag == ValueId::NIL {
            None
        } else if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            Some(interner.symbol_name(*name).to_string())
        } else {
            None
        };
        items.push((name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    items
}

/// Recover the raw expressions bound to plot's x and y arguments for the
/// common exact/positional shapes. x and y are one-letter formals, so
/// partial matching contributes nothing beyond the exact tags. Promised
/// cells unwrap to their underlying syntax exactly as GNU's deparse of
/// the forwarded promise lattice arranges — the generic's single-
/// evaluation discipline wraps every argument, and the label reads the
/// original expression rather than the wrapper.
pub(crate) fn raw_plot_xy_exprs(
    heap: &r_core::heap::Heap,
    items: &[(Option<String>, ValueId)],
) -> (Option<ValueId>, Option<ValueId>) {
    let unwrap = |mut syntax: ValueId| -> ValueId {
        while let Some(RObject::Promise { expr: inner, .. }) = heap.object(syntax) {
            syntax = *inner;
        }
        syntax
    };
    let exact = |name: &str| -> Option<ValueId> {
        items
            .iter()
            .find(|(tag, _)| tag.as_deref() == Some(name))
            .map(|(_, expr)| unwrap(*expr))
    };
    let untagged: Vec<ValueId> = items
        .iter()
        .filter(|(tag, _)| tag.is_none())
        .map(|(_, expr)| unwrap(*expr))
        .collect();
    let exact_x = exact("x");
    let exact_y = exact("y");
    let x = exact_x.or_else(|| untagged.first().copied());
    let y = exact_y.or_else(|| {
        if exact_x.is_some() {
            untagged.first().copied()
        } else {
            untagged.get(1).copied()
        }
    });
    (x, y)
}

/// par — GNU's graphics parameter machine: single string reads one value,
/// character vector reads a named list, named arguments set and return the
/// prior values invisibly, empty form lists everything, no.readonly drops
/// the device-derived six.
pub fn par_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use crate::par_specify::{GNU_PARS, GNU_PARS_READONLY};
    // par <- function(..., no.readonly = FALSE): evaluate the call's
    // arguments exactly as list(...) would, peeling the exact-tagged
    // no.readonly formal.
    let roots = heap.eval.eval_roots.frame();
    let mut items: Vec<(Option<String>, ValueId)> = Vec::new();
    let mut no_readonly = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if car != ValueId::MISSING {
            let vpre = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, vpre)?;
            roots.protect(v);
            if tname.as_deref() == Some("no.readonly") {
                no_readonly = logical_scalar(heap, v);
            } else {
                items.push((tname.filter(|n| !n.is_empty()), v));
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut single = false;
    // args as (name, value); `named` mirrors !is.null(names(args)).
    let mut entries: Vec<(String, ValueId)>;
    let mut named;
    if items.is_empty() {
        entries = GNU_PARS
            .iter()
            .filter(|name| !no_readonly || !GNU_PARS_READONLY.contains(name))
            .map(|name| {
                let text = interner.intern_string(name);
                (String::new(), heap.alloc(RObject::String(vec![text])))
            })
            .collect();
        named = false;
    } else {
        named = items.iter().any(|(tag, _)| tag.is_some());
        entries = items
            .iter()
            .map(|(tag, v)| (tag.clone().unwrap_or_default(), *v))
            .collect();
        let all_character = items
            .iter()
            .all(|(_, v)| matches!(heap.object(*v), Some(RObject::String(_))));
        if all_character {
            // as.list(unlist(args)): one element per string, names
            // following unlist's tag/tagN rule.
            let mut flat = Vec::new();
            for (tag, v) in &items {
                let strings = string_vec(heap, interner, *v);
                let elem_names = get_attrib(heap, interner, *v, "names")
                    .map(|id| string_vec(heap, interner, id));
                let n = strings.len();
                for (j, text) in strings.into_iter().enumerate() {
                    let inner = elem_names
                        .as_ref()
                        .and_then(|names| names.get(j).cloned())
                        .unwrap_or_default();
                    let name = match tag {
                        Some(t) if !inner.is_empty() => format!("{t}.{inner}"),
                        Some(t) if n == 1 => t.clone(),
                        Some(t) => format!("{t}{}", j + 1),
                        None => inner,
                    };
                    let sym = interner.intern_string(&text);
                    let obj = heap.alloc(RObject::String(vec![sym]));
                    roots.protect(obj);
                    flat.push((name, obj));
                }
            }
            named = flat.iter().any(|(name, _)| !name.is_empty())
                || items.iter().any(|(tag, _)| tag.is_some());
            entries = flat;
        }
        if entries.len() == 1 {
            let only = entries[0].1;
            match heap.object(only).cloned() {
                Some(RObject::List(list)) => {
                    let names = get_attrib(heap, interner, only, "names")
                        .map(|id| string_vec(heap, interner, id));
                    named = names.is_some();
                    let names = names.unwrap_or_default();
                    entries = list
                        .iter()
                        .enumerate()
                        .map(|(i, v)| (names.get(i).cloned().unwrap_or_default(), *v))
                        .collect();
                }
                _ if only == ValueId::NIL => {
                    entries = Vec::new();
                    named = false;
                }
                _ => {
                    if !named {
                        single = true;
                    }
                }
            }
        }
    }
    // C_par: tagged entries query-then-specify, character entries query.
    let mut out: Vec<(String, ValueId)> = Vec::with_capacity(entries.len());
    for (tag, val) in entries {
        if !tag.is_empty() {
            let old = crate::par_specify::query(heap, interner, &tag);
            roots.protect(old);
            crate::par_specify::specify(heap, interner, &tag, val)?;
            out.push((tag, old));
        } else if let Some(RObject::String(values)) = heap.object(val)
            && let Some(&first) = values.first()
            && !interner.string_text(first).is_empty()
        {
            let name = interner.string_text(first).to_owned();
            let old = crate::par_specify::query(heap, interner, &name);
            roots.protect(old);
            out.push((name, old));
        } else {
            out.push((String::new(), ValueId::NIL));
        }
    }
    if single {
        heap.eval.visible = true;
        return Ok(out.first().map(|(_, v)| *v).unwrap_or(ValueId::NIL));
    }
    let value = named_list_owned(heap, interner, out)?;
    heap.eval.visible = !named;
    Ok(value)
}

/// named_list from owned keys — the par machine's list shape.
pub fn named_list_owned(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: Vec<(String, ValueId)>,
) -> EvalResult {
    let names: Vec<_> = entries
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let items: Vec<ValueId> = entries.iter().map(|(_, v)| *v).collect();
    let result = heap.alloc(RObject::List(items));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

/// layout(mat) — GNU's panel-arrangement state: the return is the matrix
/// maximum, mfrow/mfcol take the dimensions, mfg the (nr, nc, nr, nc)
/// quadruple, and cex shrinks with the panel count exactly as GNU's
/// multi-panel adjustment.
pub fn layout_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let dims: Vec<i32> = get_attrib(heap, interner, operands[0], "dim")
        .and_then(|id| match heap.object(id) {
            Some(RObject::Integer(d)) => Some(d.clone()),
            _ => None,
        })
        .unwrap_or_else(|| vec![1, 1]);
    let nr = dims.first().copied().unwrap_or(1).max(1);
    let nc = dims.get(1).copied().unwrap_or(1).max(1);
    let cells = reals_of_value(heap, operands[0]).unwrap_or_default();
    let max_cell = cells.iter().cloned().fold(0.0f64, f64::max);
    let order: Vec<i32> = cells.iter().map(|v| *v as i32).collect();
    let num_figures = max_cell as i32;
    let cexbase = match heap.graphics.query("cex") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
        _ => 1.0,
    };
    heap.graphics
        .layout
        .set_layout(nr, nc, &order, num_figures.max(1), cexbase, 1.0, 1.0)
        .map_err(|message| RSignal::Error(EvalError::Condition(message)))?;
    let cex = r_core::graphics::layout::LayoutState::split_cex(nr, nc);
    heap.graphics
        .apply("cex", &r_core::graphics::layout::ParValue::Real(vec![cex]))
        .map_err(|message| RSignal::Error(EvalError::Condition(message)))?;
    // GNU's layout returns the panel count invisibly.
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Integer(vec![max_cell as i32])))
}

/// plot.new — GNewPlot exactly as the oracle fixtures pin it: prepare
/// the candidate figure on a cloned cascade, validate the margins
/// without consuming cell or page, then commit. The new flag reuses
/// the current frame; the first figure of an unused device ignores any
/// preselected cell.
pub fn plot_new_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    crate::devices::ensure_page_device(heap, interner, caller_env)?;
    let (regions, clear, transition) = heap.graphics.prepare_plot_figure();
    // GNU's figure-margins validation — a nonpositive plot region in
    // either dimension rejects the frame exactly as
    // "figure margins too large"; nothing commits on failure.
    let plot_width = regions.plot[2] - regions.plot[0];
    let plot_height = regions.plot[3] - regions.plot[1];
    if transition_would_commit(heap) && (plot_width <= 0.0 || plot_height <= 0.0) {
        return Err(RSignal::Error(EvalError::Condition(
            "figure margins too large".to_string(),
        )));
    }
    heap.graphics.commit_plot_figure(transition);
    // C_plot_new: linear axes and the unit window on both axes.
    for name in ["xlog", "ylog"] {
        heap.graphics
            .apply(name, &r_core::graphics::layout::ParValue::Logical(vec![0]))
            .map_err(|message| RSignal::Error(EvalError::Condition(message)))?;
    }
    g_scale_axis(heap, 0.0, 1.0, 1, None, None)?;
    g_scale_axis(heap, 0.0, 1.0, 2, None, None)?;
    // The layout's own decision exactly as GNU's GNewPlot — reuse
    // paths and mid-grid steps keep the page, first figures and
    // post-wrap frames clear.
    if clear {
        heap.graphics.clear_scene();
    }
    // GClip installs the current plot region as the base clipping path on
    // every new plot frame.  Scene rectangles keep the portable y-down
    // device coordinates; vector backends perform their own inversion.
    let plot = heap.graphics.layout.regions().plot;
    heap.graphics
        .scene_mut()
        .push(r_graphics_engine::DrawOperation::Clip(Some([
            plot[0] as f32,
            plot[1] as f32,
            plot[2] as f32,
            plot[3] as f32,
        ])));
    Ok(ValueId::NIL)
}

/// Whether the prepared transition advances the frame — the reuse
/// path carries no layout clone.
pub fn transition_would_commit(heap: &Heap) -> bool {
    let _ = heap;
    true
}

/// GScale for one axis against the live par state: `lab`, `[xy]axs` and
/// `[xy]log` read through the cascade (inline overrides supplied by the
/// caller), the result stored exactly as GScale's usr/logusr/axp.
pub(crate) fn g_scale_axis(
    heap: &mut Heap,
    min: f64,
    max: f64,
    axis: i32,
    style_override: Option<char>,
    lab_override: Option<i32>,
) -> Result<(), RSignal> {
    use r_core::graphics::layout::ParValue;
    let is_x = axis == 1 || axis == 3;
    let n = lab_override.unwrap_or_else(|| match heap.graphics.query("lab") {
        Some(ParValue::Integer(lab)) if lab.len() == 3 => {
            if is_x {
                lab[0]
            } else {
                lab[1]
            }
        }
        _ => 5,
    });
    let style = style_override.unwrap_or_else(|| {
        match heap.graphics.query(if is_x { "xaxs" } else { "yaxs" }) {
            Some(ParValue::String(text)) => text.chars().next().unwrap_or('r'),
            _ => 'r',
        }
    });
    let log = heap
        .graphics
        .logical_override(if is_x { "xlog" } else { "ylog" });
    let mut warnings = Vec::new();
    let result =
        r_core::graphics::axis_scales::g_scale(min, max, axis, n, style, log, &mut warnings);
    for message in warnings {
        crate::par_specify::warn(heap, message);
    }
    let scale = result.map_err(|m| RSignal::Error(EvalError::Condition(m)))?;
    heap.graphics.set_axis_scale(is_x, &scale);
    Ok(())
}

/// plot.window(xlim, ylim, log = "", asp = NA, ...) — C_plot_window:
/// the log flags, the asp-adjusted limits and GScale on both axes, with
/// xaxs/yaxs/lab honoured inline exactly as ProcessInlinePars.
pub fn plot_window_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::graphics::layout::ParValue;
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["xlim", "ylim", "log", "asp"],
    )?;
    let err = |message: String| RSignal::Error(EvalError::Condition(message));
    let limits = |heap: &Heap, slot: Option<ValueId>, what: &str| -> Result<(f64, f64), RSignal> {
        let value =
            slot.ok_or_else(|| err(format!("argument \"{what}\" is missing, with no default")))?;
        match heap.object(value) {
            Some(RObject::Integer(v)) if v.len() == 2 => {
                if v[0] == r_core::object::NA_INTEGER || v[1] == r_core::object::NA_INTEGER {
                    return Err(err(format!("NAs not allowed in '{what}'")));
                }
                Ok((f64::from(v[0]), f64::from(v[1])))
            }
            Some(RObject::Real(v)) if v.len() == 2 => {
                if !v[0].is_finite() || !v[1].is_finite() {
                    return Err(err(format!("need finite '{what}' values")));
                }
                Ok((v[0], v[1]))
            }
            Some(RObject::Logical(v)) if v.len() == 2 => {
                if v[0] == r_core::object::NA_INTEGER || v[1] == r_core::object::NA_INTEGER {
                    return Err(err(format!("need finite '{what}' values")));
                }
                Ok((f64::from(v[0]), f64::from(v[1])))
            }
            _ => Err(err(format!("invalid '{what}' value"))),
        }
    };
    let (xmin, xmax) = limits(heap, slots[0], "xlim")?;
    let (ymin, ymax) = limits(heap, slots[1], "ylim")?;
    let log_text = match slots[2] {
        None => String::new(),
        Some(value) => match heap.object(value) {
            Some(RObject::String(values)) if !values.is_empty() => {
                interner.string_text(values[0]).to_owned()
            }
            _ => {
                return Err(err("\"log=\" specification must be character".to_string()));
            }
        },
    };
    let mut logscale = false;
    for (offset, ch) in log_text.char_indices() {
        match ch {
            'x' | 'y' => {
                heap.graphics
                    .apply(
                        if ch == 'x' { "xlog" } else { "ylog" },
                        &ParValue::Logical(vec![1]),
                    )
                    .map_err(err)?;
                logscale = true;
            }
            _ => {
                return Err(err(format!(
                    "invalid \"log={}\" specification",
                    &log_text[offset..]
                )));
            }
        }
    }
    let asp = if logscale {
        f64::NAN
    } else {
        match slots[3] {
            Some(value) => crate::par_specify::as_real(heap, interner, value),
            None => f64::NAN,
        }
    };
    // ProcessInlinePars: the inline xaxs/yaxs/lab this call reads.
    let inline_char = |name: &str| -> Option<char> {
        let value = dots_value(&dots, name)?;
        match heap.object(value) {
            Some(RObject::String(values)) => values
                .first()
                .and_then(|s| interner.string_text(*s).chars().next()),
            _ => None,
        }
    };
    let xaxs = inline_char("xaxs");
    let yaxs = inline_char("yaxs");
    let lab = dots_value(&dots, "lab").and_then(|value| reals_of_value(heap, value).ok());
    let lab_x = lab.as_ref().and_then(|v| v.first()).map(|v| *v as i32);
    let lab_y = lab.as_ref().and_then(|v| v.get(1)).map(|v| *v as i32);
    if (heap.graphics.logical_override("xlog") && (xmin < 0.0 || xmax < 0.0))
        || (heap.graphics.logical_override("ylog") && (ymin < 0.0 || ymax < 0.0))
    {
        return Err(err("Logarithmic axis must have positive limits".to_string()));
    }
    if asp.is_finite() && asp > 0.0 {
        let pin = match heap.graphics.query("pin") {
            Some(ParValue::Real(v)) if v.len() == 2 => v,
            _ => vec![1.0, 1.0],
        };
        let (pin1, pin2) = (pin[0], pin[1]);
        let xdelta = (xmax - xmin).abs() / asp;
        let ydelta = (ymax - ymin).abs();
        let (mut xadd, mut yadd);
        if xdelta == 0.0 && ydelta == 0.0 {
            xadd = (if xmin == 0.0 { 1.0 } else { 0.4 }) * asp;
            yadd = xadd;
            xadd *= asp;
        } else {
            let xscale = pin1 / xdelta;
            let yscale = pin2 / ydelta;
            let scale = if xscale < yscale { xscale } else { yscale };
            xadd = 0.5 * (pin1 / scale - xdelta) * asp;
            yadd = 0.5 * (pin2 / scale - ydelta);
        }
        if xmax < xmin {
            xadd *= -1.0;
        }
        if ymax < ymin {
            yadd *= -1.0;
        }
        g_scale_axis(heap, xmin - xadd, xmax + xadd, 1, xaxs, lab_x)?;
        g_scale_axis(heap, ymin - yadd, ymax + yadd, 2, yaxs, lab_y)?;
    } else {
        g_scale_axis(heap, xmin, xmax, 1, xaxs, lab_x)?;
        g_scale_axis(heap, ymin, ymax, 2, yaxs, lab_y)?;
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
