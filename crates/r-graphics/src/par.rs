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
    PAR_NAMES, PAR_READONLY, copy_with_attrib, eval_args, eval_matched_args_dots, logical_scalar,
    pairlist_parts, parvalue_of, raw_args, reals_of_value,
};

pub fn par_default(name: &str) -> Vec<f64> {
    match name {
        "mar" => vec![5.1, 4.1, 4.1, 2.1],
        "mai" => vec![1.02, 0.82, 0.82, 0.42],
        "las" | "adj" | "ann" | "ask" | "err" | "font" | "lty" | "new" | "pty" | "smo" | "xlog"
        | "ylog" | "xpd" => vec![0.0],
        "cex" | "cex.axis" | "cex.lab" | "cex.main" | "cex.sub" | "crt" | "lheight" | "ljoin"
        | "mkh" | "tck" => vec![1.0],
        "ps" => vec![12.0],
        "mex" | "font.axis" | "font.lab" | "font.main" | "font.sub" | "lwd" | "pch" => vec![1.0],
        "mfrow" | "mfcol" => vec![1.0, 1.0],
        "mfg" => vec![1.0, 1.0, 1.0, 1.0],
        "mgp" => vec![3.0, 1.0, 0.0],
        "oma" | "omd" | "omi" => vec![0.0, 0.0, 0.0, 0.0],
        "lab" => vec![5.0, 5.0, 7.0],
        "srt" | "ylbias" => vec![0.0],
        "tcl" => vec![-0.5],
        "lmitre" => vec![10.0],
        _ => vec![0.0],
    }
}

pub fn par_get(heap: &Heap, name: &str) -> Vec<f64> {
    // The dumb-parameter reading exactly as the naive machine's: the
    // cascade answers region-coupled names, everything else falls to
    // GNU's defaults — typing is reconstructed at object construction.
    match heap.graphics.query(name) {
        Some(r_core::graphics::layout::ParValue::Real(values)) => values,
        Some(r_core::graphics::layout::ParValue::Integer(values))
        | Some(r_core::graphics::layout::ParValue::Logical(values)) => {
            values.iter().map(|v| f64::from(*v)).collect()
        }
        _ => par_default(name),
    }
}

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
        None => real_obj(heap, par_default(name)),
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
    let raw = raw_args(heap, args);
    // Empty form: the full parameter list.
    if raw.is_empty() {
        let mut entries: Vec<(&str, ValueId)> = Vec::new();
        for name in PAR_NAMES {
            let values = par_get(heap, name);
            let obj = real_obj(heap, values);
            entries.push((name, obj));
        }
        let entries_owned: Vec<(String, ValueId)> = entries
            .into_iter()
            .map(|(n, v)| (n.to_string(), v))
            .collect();
        return named_list_owned(heap, interner, entries_owned);
    }
    // Tagged no.readonly form.
    if raw.len() == 1 {
        if let Some(RObject::Pairlist { .. }) = heap.object(args) {}
        let is_no_readonly = match heap.object(args) {
            Some(RObject::Pairlist { tag, .. }) => {
                matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "no.readonly")
            }
            _ => false,
        };
        if is_no_readonly {
            let v = eval(heap, interner, raw[0], caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            let drop_ro = logical_scalar(heap, v);
            let mut entries_owned: Vec<(String, ValueId)> = Vec::new();
            for name in PAR_NAMES {
                if drop_ro && PAR_READONLY.contains(name) {
                    continue;
                }
                let values = par_get(heap, name);
                let obj = real_obj(heap, values);
                entries_owned.push((name.to_string(), obj));
            }
            return named_list_owned(heap, interner, entries_owned);
        }
    }
    // Named setters: mar = c(...) forms — every argument tagged.
    let mut setters: Vec<(String, ValueId)> = Vec::new();
    let mut positional: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match tname {
            Some(n) if !n.is_empty() => setters.push((n, v)),
            _ => positional.push(v),
        }
        cursor = next;
    }
    if !setters.is_empty() {
        let mut prior: Vec<(String, ValueId)> = Vec::new();
        for (name, v) in &setters {
            if PAR_READONLY.contains(&name.as_str()) {
                return Err(RSignal::Error(EvalError::TypeError(
                    "read-only graphical parameter",
                )));
            }
            let old_obj = par_query_obj(heap, interner, name);
            prior.push((name.clone(), old_obj));
            let value = parvalue_of(heap, interner, *v)
                .ok_or(RSignal::Error(EvalError::TypeError("invalid par value")))?;
            heap.graphics
                .apply(name, &value)
                .map_err(|message| RSignal::Error(EvalError::Condition(message)))?;
        }
        heap.eval.visible = false;
        return named_list_owned(heap, interner, prior);
    }
    // Named list restore: par(oldpar) applies every non-readonly entry
    // and returns the prior values invisibly, matching GNU.
    if let Some(&first) = positional.first()
        && let Some(RObject::List(items)) = heap.object(first).cloned()
    {
        let list_names = get_attrib(heap, interner, first, "names")
            .map(|id| string_vec(heap, interner, id))
            .unwrap_or_default();
        let mut prior: Vec<(String, ValueId)> = Vec::new();
        for (name, v) in list_names.into_iter().zip(items) {
            if name.is_empty() || PAR_READONLY.contains(&name.as_str()) {
                continue;
            }
            let old_obj = par_query_obj(heap, interner, &name);
            prior.push((name.clone(), old_obj));
            if let Some(value) = parvalue_of(heap, interner, v) {
                let _ = heap.graphics.apply(&name, &value);
            }
        }
        heap.eval.visible = false;
        return named_list_owned(heap, interner, prior);
    }
    // Character vector reads: one string or several.
    if let Some(first) = positional.first() {
        let names = string_vec(heap, interner, *first);
        if names.len() == 1 {
            return Ok(par_query_obj(heap, interner, &names[0]));
        }
        if !names.is_empty() {
            let mut entries_owned: Vec<(String, ValueId)> = Vec::new();
            for name in &names {
                let obj = par_query_obj(heap, interner, name);
                entries_owned.push((name.clone(), obj));
            }
            return named_list_owned(heap, interner, entries_owned);
        }
    }
    Ok(ValueId::NIL)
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
    _caller_env: ValueId,
) -> EvalResult {
    // GNU's GEcurrentDevice lattice exactly as devices.c arranges — a
    // plot frame with no open device evaluates the device option first,
    // erroring when the option cannot produce one.
    crate::devices::ensure_device(heap, interner)?;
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

/// plot.window(xlim, ylim) — install the user coordinate system exactly
/// as GNU: usr takes the limits with the xaxs/yaxs 4% extension.
pub fn plot_window_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["xlim", "ylim", "log", "asp"],
    )?;
    let limits = |i: usize| {
        slots[i]
            .and_then(|value| reals_of_value(heap, value).ok())
            .unwrap_or_default()
    };
    let xlim = limits(0);
    let ylim = limits(1);
    if xlim.len() < 2 || ylim.len() < 2 {
        return Err(RSignal::Error(EvalError::TypeError(
            "plot.window requires two-element limits",
        )));
    }
    // xaxs/yaxs exactly as GNU: "r" extends each side 4%, "i" keeps
    // the exact limits. The style reads through the par cascade.
    let style = |name: &str| -> String {
        if let Some(value) = dots_value(&dots, name)
            && let Some(RObject::String(values)) = heap.object(value)
            && let Some(&text) = values.first()
        {
            return interner.string_text(text).to_owned();
        }
        match heap.graphics.query(name) {
            Some(r_core::graphics::layout::ParValue::String(text)) => text,
            _ => "r".to_string(),
        }
    };
    // GNU's GPlotWindow zero-range arrangement: a degenerate limit is
    // first opened to a finite interval — unit width around zero and
    // ±0.4*|x| otherwise — and the regular xaxs/yaxs extension then
    // applies. Thus plot(1, 1)'s default "r" window is 1 ± 0.432 exactly.
    let nonzero = |lo: f64, hi: f64| {
        if lo == hi {
            if lo == 0.0 {
                (lo - 1.0, hi + 1.0)
            } else {
                (lo - 0.4 * lo.abs(), hi + 0.4 * hi.abs())
            }
        } else {
            (lo, hi)
        }
    };
    let extend = |lo: f64, hi: f64, style: &str| {
        let (lo, hi) = nonzero(lo, hi);
        if style == "i" {
            (lo, hi)
        } else {
            let span = hi - lo;
            (lo - 0.04 * span, hi + 0.04 * span)
        }
    };
    let (x0, x1) = extend(xlim[0], xlim[1], &style("xaxs"));
    let (y0, y1) = extend(ylim[0], ylim[1], &style("yaxs"));
    heap.graphics
        .apply(
            "usr",
            &r_core::graphics::layout::ParValue::Real(vec![x0, x1, y0, y1]),
        )
        .map_err(|message| RSignal::Error(EvalError::Condition(message)))?;
    Ok(ValueId::NIL)
}
