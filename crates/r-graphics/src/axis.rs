//! axis() — GNU's graphics/R/axis.R wrapper over plot.c's `C_axis`:
//! CreateAtVector tick positions, labelformat labels, inline par
//! processing (las, cex.axis, col.axis, font.axis, mgp, tck/tcl,
//! xaxt/yaxt, xpd), tick/label clipping through GetAxisLimits, the
//! gap.axis overlap rule, and the sorted `at` return value.

use crate::par::dots_value;
use crate::par_specify::{length_check, par_error, warn};
use r_core::prim::vector_length;
use r_core::support::number_parse::parse_double_str;

use crate::par_specify::{as_integer, as_real, lty_name, rgbpar_name};
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::graphics::layout::ParValue;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_INTEGER, RObject};
use r_core::prim::{eval_matched_args_dots, reals_of_value};
use r_graphics_engine::{
    Color, DrawOperation, FontFace, Path, PathCommand, PlotParameters, Point, TextAnchor,
};

fn condition(message: String) -> RSignal {
    RSignal::error(EvalError::Condition(message))
}

pub(crate) fn par_real(heap: &Heap, name: &str, fallback: f64) -> f64 {
    match heap.graphics.query(name) {
        Some(ParValue::Real(v)) if !v.is_empty() => v[0],
        Some(ParValue::Integer(v)) if !v.is_empty() && v[0] != NA_INTEGER => f64::from(v[0]),
        _ => fallback,
    }
}

pub(crate) fn par_int(heap: &Heap, name: &str, fallback: i32) -> i32 {
    match heap.graphics.query(name) {
        Some(ParValue::Integer(v) | ParValue::Logical(v)) if !v.is_empty() => v[0],
        Some(ParValue::Real(v)) if !v.is_empty() && v[0].is_finite() => v[0] as i32,
        _ => fallback,
    }
}

pub(crate) fn par_text(heap: &Heap, name: &str, fallback: &str) -> String {
    match heap.graphics.query(name) {
        Some(ParValue::String(text)) => text,
        _ => fallback.to_owned(),
    }
}

pub(crate) fn par_reals(heap: &Heap, name: &str) -> Vec<f64> {
    match heap.graphics.query(name) {
        Some(ParValue::Real(v)) => v,
        Some(ParValue::Integer(v)) => v.iter().map(|x| f64::from(*x)).collect(),
        _ => Vec::new(),
    }
}

/// A stored colour name as an engine colour.
pub(crate) fn color_of_name(name: &str) -> Color {
    match crate::colors::resolve_named_color(name) {
        Some((r, g, b, a)) => Color {
            r: r as u8,
            g: g as u8,
            b: b as u8,
            a: a as u8,
        },
        None => Color::BLACK,
    }
}

pub(crate) fn font_face(font: i32) -> FontFace {
    match font {
        2 => FontFace::Bold,
        3 => FontFace::Italic,
        4 => FontFace::BoldItalic,
        _ => FontFace::Plain,
    }
}

/// labelformat (plot.c): numbers through formatReal at 7 digits with a
/// common (d, e) and EncodeReal0 at width 0.
fn labelformat_reals(values: &[f64]) -> Vec<String> {
    let (_, d, e) = r_core::print::format_real_params_d(values, 7);
    values
        .iter()
        .map(|v| r_core::print::encode_real(*v, 0, d, e))
        .collect()
}

/// `coerceVector(labels, STRSXP)` after `as.graphicsAnnot`.
pub(crate) fn label_strings(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<Vec<Option<String>>, RSignal> {
    let levels = get_attrib(heap, interner, value, "levels")
        .map(|id| r_core::attrib::string_vec(heap, interner, id));
    let na = "\u{0}NA";
    Ok(match heap.object(value) {
        Some(RObject::String(values)) => values
            .iter()
            .map(|s| {
                let text = interner.string_text(*s);
                (text != na).then(|| text.to_owned())
            })
            .collect(),
        Some(RObject::Integer(values)) => values
            .iter()
            .map(|v| {
                if *v == NA_INTEGER {
                    None
                } else if let Some(levels) = &levels {
                    levels.get((*v - 1) as usize).cloned()
                } else {
                    Some(v.to_string())
                }
            })
            .collect(),
        Some(RObject::Logical(values)) => values
            .iter()
            .map(|v| match *v {
                NA_INTEGER => None,
                0 => Some("FALSE".to_owned()),
                _ => Some("TRUE".to_owned()),
            })
            .collect(),
        Some(RObject::Real(values)) => values
            .iter()
            .map(|v| {
                if r_core::object::is_na_real(*v) {
                    None
                } else {
                    Some(r_core::print::format_real_scalar_d(*v, 15))
                }
            })
            .collect(),
        Some(RObject::List(items)) => items
            .iter()
            .map(|item| {
                r_core::attrib::string_vec(heap, interner, *item)
                    .into_iter()
                    .next()
            })
            .collect(),
        Some(RObject::Expression(items)) => items
            .iter()
            .map(|item| Some(r_core::print::deparse(heap, interner, *item)))
            .collect(),
        Some(RObject::Language { .. } | RObject::Symbol { .. }) => {
            vec![Some(r_core::print::deparse(heap, interner, value))]
        }
        _ if value == ValueId::NIL => Vec::new(),
        _ => {
            return Err(condition("invalid type for axis labels".to_string()));
        }
    })
}

/// GetAxisLimits (plot.c).
fn get_axis_limits(left: f64, right: f64, logflag: bool) -> (f64, f64) {
    let (mut left, mut right) = (left, right);
    if logflag {
        left = left.ln();
        right = right.ln();
    }
    if left > right {
        std::mem::swap(&mut left, &mut right);
    }
    let flt_eps = f64::from(f32::EPSILON);
    let mut eps = right - left;
    if eps == 0.0 {
        eps = 0.5 * flt_eps;
    } else if eps == f64::INFINITY {
        eps = right * flt_eps;
        eps -= left * flt_eps;
    } else {
        eps *= flt_eps;
    }
    let mut low = left - eps;
    let mut high = right + eps;
    if logflag {
        low = low.exp();
        high = if high < std::f64::consts::LN_2 * 1024.0 {
            high.exp()
        } else {
            f64::MAX
        };
    } else {
        if low == f64::NEG_INFINITY {
            low = -f64::MAX;
        }
        if high == f64::INFINITY {
            high = f64::MAX;
        }
    }
    (low, high)
}

/// ComputePAdjValue (plot.c).
pub(crate) fn compute_padj(padj: f64, side: i32, las: i32) -> f64 {
    if padj.is_finite() {
        return padj;
    }
    let x_side = side == 1 || side == 3;
    match las {
        1 if x_side => 0.0,
        1 => 0.5,
        2 => 0.5,
        3 if x_side => 0.5,
        _ => 0.0,
    }
}

fn invalid_numeric(text: &str) -> bool {
    text != "\0NA" && !text.trim().is_empty() && parse_double_str(text).is_none()
}

fn axis_real(heap: &mut Heap, interner: &SymbolInterner, value: ValueId) -> f64 {
    if let Some(RObject::String(strings)) = heap.object(value)
        && let Some(&first) = strings.first()
    {
        let text = interner.string_text(first);
        let x = parse_double_str(text);
        if x.is_none() && text != "\0NA" && !text.trim().is_empty() {
            warn(heap, "NAs introduced by coercion".into());
        }
        x.unwrap_or(f64::NAN)
    } else {
        as_real(heap, interner, value)
    }
}

fn warn_character_numbers(heap: &mut Heap, interner: &SymbolInterner, value: ValueId) {
    if let Some(RObject::String(strings)) = heap.object(value)
        && strings
            .iter()
            .any(|s| invalid_numeric(interner.string_text(*s)))
    {
        warn(heap, "NAs introduced by coercion".into());
    }
}

fn axis_width(heap: &mut Heap, interner: &SymbolInterner, value: Option<ValueId>) -> f64 {
    let Some(v) = value.filter(|&v| vector_length(heap, v).unwrap_or(0) > 0) else {
        return 1.;
    };
    let w = axis_real(heap, interner, v);
    if w < 0. { f64::NAN } else { w }
}

/// axis(side, at = NULL, labels = TRUE, tick = TRUE, line = NA, pos = NA,
///      outer = FALSE, font = NA, lty = "solid", lwd = 1,
///      lwd.ticks = lwd, col = NULL, col.ticks = NULL, hadj = NA,
///      padj = NA, gap.axis = NA, ...)
pub fn axis_primitive(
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
        &[
            "side",
            "at",
            "labels",
            "tick",
            "line",
            "pos",
            "outer",
            "font",
            "lty",
            "lwd",
            "lwd.ticks",
            "col",
            "col.ticks",
            "hadj",
            "padj",
            "gap.axis",
        ],
    )?;
    let roots = heap.eval.eval_roots.frame();
    for value in slots.iter().flatten() {
        roots.protect(*value);
    }
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let side_value = slots[0]
        .ok_or_else(|| condition("argument \"side\" is missing, with no default".to_string()))?;
    let side = as_integer(heap, interner, side_value);
    if !(1..=4).contains(&side) {
        return Err(condition(format!(
            "invalid axis number {}",
            if side == NA_INTEGER {
                "NA".to_string()
            } else {
                side.to_string()
            }
        )));
    }
    let x_axis = side == 1 || side == 3;
    // labels
    let mut dolabels = true;
    let mut lab: Option<Vec<Option<String>>> = None;
    match slots[2] {
        None => {}
        Some(value) => match heap.object(value) {
            Some(RObject::Logical(v)) if !v.is_empty() => {
                if v[0] == 0 || v[0] == NA_INTEGER {
                    dolabels = false;
                }
            }
            _ => lab = Some(label_strings(heap, interner, value)?),
        },
    }
    let flag = |slot: Option<ValueId>, default: bool| -> bool {
        match slot.and_then(|v| heap.object(v)) {
            Some(RObject::Logical(v) | RObject::Integer(v)) if !v.is_empty() => {
                if v[0] == NA_INTEGER {
                    default
                } else {
                    v[0] != 0
                }
            }
            Some(RObject::Real(v)) if !v.is_empty() => {
                if v[0].is_nan() {
                    default
                } else {
                    v[0] != 0.0
                }
            }
            _ => default,
        }
    };
    let doticks = flag(slots[3], true);
    let outer = flag(slots[6], false);
    let real_slot = |heap: &mut Heap, interner: &SymbolInterner, slot: Option<ValueId>| {
        slot.map(|v| axis_real(heap, interner, v))
            .unwrap_or(f64::NAN)
    };
    let mut line = real_slot(heap, interner, slots[4]);
    let mut pos = real_slot(heap, interner, slots[5]);
    let font = match slots[7] {
        Some(v) if vector_length(heap, v).unwrap_or(0) > 0 => {
            if !matches!(
                heap.object(v),
                Some(
                    RObject::Real(_)
                        | RObject::Logical(_)
                        | RObject::Integer(_)
                        | RObject::Altrep(_)
                )
            ) {
                return Err(EvalError::TypeError("invalid font specification").into());
            }
            let n = as_integer(heap, interner, v);
            if (1..=5).contains(&n) { n } else { NA_INTEGER }
        }
        _ => NA_INTEGER,
    };
    let lty = match slots[8] {
        Some(v) if vector_length(heap, v) == Some(0) || v == ValueId::NIL => "blank".to_owned(),
        Some(v) => lty_name(heap, interner, v)?,
        None => "solid".to_string(),
    };
    let lwd = axis_width(heap, interner, slots[9]);
    let lwd_ticks = axis_width(heap, interner, slots[10].or(slots[9]));
    // R wrapper: col defaults to an inline fg before the C code.
    let col_value = slots[11]
        .filter(|v| *v != ValueId::NIL)
        .or_else(|| dots_value(&dots, "fg"));
    let fg_name = par_text(heap, "fg", "black");
    let col = match col_value {
        Some(v) => rgbpar_name(heap, interner, v, "col")?,
        None => fg_name,
    };
    let col_ticks = match slots[12].filter(|v| *v != ValueId::NIL) {
        Some(v) => rgbpar_name(heap, interner, v, "col.ticks")?,
        None => col.clone(),
    };
    if let Some(v) = slots[13]
        && r_core::prim::vector_length(heap, v).unwrap_or(0) != 1
    {
        return Err(condition("'hadj' must be of length one".to_string()));
    }
    let hadj = real_slot(heap, interner, slots[13]);
    let padj: Vec<f64> = match slots[14] {
        Some(v) => {
            warn_character_numbers(heap, interner, v);
            heap.check_allocation(vector_length(heap, v).unwrap_or(0), size_of::<f64>())?;
            crate::par_specify::reals(heap, interner, v)
        }
        None => vec![f64::NAN],
    };
    if padj.is_empty() {
        return Err(condition("zero-length 'padj' specified".to_string()));
    }
    if let Some(v) = slots[15]
        && r_core::prim::vector_length(heap, v).unwrap_or(0) != 1
    {
        return Err(condition("'gap.axis' must be of length one".to_string()));
    }
    let mut gap = real_slot(heap, interner, slots[15]);
    // ProcessInlinePars in call order. A bad inline value is an error even
    // when the labels are hidden or the option applies to the other axis.
    let mut las = par_int(heap, "las", 0);
    let cexbase = par_real(heap, "cex", 1.);
    let mut cex_axis = par_real(heap, "cex.axis", 1.);
    let mut font_axis = par_int(heap, "font.axis", 1);
    let mut col_axis = par_text(heap, "col.axis", "black");
    let mut mgp = par_reals(heap, "mgp");
    if mgp.len() != 3 {
        mgp = vec![3., 1., 0.];
    }
    let mut tck = par_real(heap, "tck", f64::NAN);
    let mut tcl = par_real(heap, "tcl", -0.5);
    let axt_name = if x_axis { "xaxt" } else { "yaxt" };
    let mut axt = par_text(heap, axt_name, "s");
    let mut xpd = par_int(heap, "xpd", 0);
    for (tag, value) in &dots {
        let value = *value;
        let Some(name) = tag.as_deref() else {
            continue;
        };
        match name {
            "las" | "font.axis" | "font.main" | "font.sub" | "font.lab" | "xpd" => {
                length_check(heap, name, value, 1)?;
                let v = axis_real(heap, interner, value);
                if !v.is_nan() && v.abs() >= 2147483648. {
                    warn(heap, "NAs introduced by coercion to integer range".into());
                }
                let n = if v.is_finite() && v.abs() < 2147483648. {
                    v as i32
                } else {
                    NA_INTEGER
                };
                match name {
                    "las" if (0..=3).contains(&n) => las = n,
                    "las" => return Err(par_error(name)),
                    "xpd" => xpd = n,
                    _ if n <= 0 => return Err(par_error(name)),
                    "font.axis" => font_axis = n,
                    _ => {}
                }
            }
            "adj" | "cex" | "cex.axis" | "cex.main" | "cex.lab" | "cex.sub" | "tck" | "tcl" => {
                if name != "cex" {
                    length_check(heap, name, value, 1)?;
                }
                let n = axis_real(heap, interner, value);
                match name {
                    "tck" => {
                        tck = n;
                        if n.is_finite() {
                            tcl = f64::NAN;
                        } else if !tcl.is_finite() {
                            tcl = -0.5;
                        }
                    }
                    "tcl" => {
                        tcl = n;
                        if n.is_finite() {
                            tck = f64::NAN;
                        } else if !tck.is_finite() {
                            tck = -0.01;
                        }
                    }
                    "adj" if (0.0..=1.0).contains(&n) => {}
                    "adj" => return Err(par_error(name)),
                    _ if !n.is_finite() || n <= 0. => return Err(par_error(name)),
                    "cex.axis" => cex_axis = n,
                    _ => {}
                }
            }
            "col.axis" | "col.lab" | "col.main" | "col.sub" | "fg" => {
                length_check(heap, name, value, 1)?;
                let color = rgbpar_name(heap, interner, value, name)?;
                if name == "col.axis" {
                    col_axis = color;
                }
            }
            "mgp" => {
                warn_character_numbers(heap, interner, value);
                length_check(heap, name, value, 3)?;
                mgp = crate::par_specify::reals(heap, interner, value);
                if mgp.len() != 3 || mgp.iter().any(|v| !v.is_finite()) {
                    return Err(par_error(name));
                }
                if mgp[0] * mgp[1] < 0. || mgp[0] * mgp[2] < 0. {
                    warn(heap, "`mgp[1:3]' are of differing sign".into());
                }
            }
            "xaxt" | "yaxt" => {
                let setting = crate::par_specify::axis_char(
                    heap,
                    interner,
                    value,
                    name,
                    &['s', 'l', 't', 'n'],
                )?;
                if name == axt_name
                    && let ParValue::String(style) = setting
                {
                    axt = style;
                }
            }
            _ if crate::par_specify::par_code(name) == -1 => {
                warn(heap, format!("\"{name}\" is not a graphical parameter"))
            }
            _ => {}
        }
    }
    let xpd = if xpd == NA_INTEGER {
        2
    } else {
        i32::from(xpd != 0)
    };
    let perpendicular = if x_axis {
        las == 2 || las == 3
    } else {
        las == 1 || las == 2
    };
    if gap.is_nan() {
        gap = if perpendicular { 0.25 } else { 1.0 };
    } else if !gap.is_finite() {
        return Err(condition(
            "'gap.axis' must be NA or a finite number".to_string(),
        ));
    }
    // par values
    let axp: Vec<f64> = par_reals(heap, if x_axis { "xaxp" } else { "yaxp" });
    let usr_pres = par_reals(heap, "usr");
    let logflag = heap
        .graphics
        .logical_override(if x_axis { "xlog" } else { "ylog" });
    let (u0, u1) = if x_axis {
        (usr_pres[0], usr_pres[1])
    } else {
        (usr_pres[2], usr_pres[3])
    };
    // dpptr->usr is in data units: 10^logusr on log axes.
    let usr = if logflag {
        [10f64.powf(u0), 10f64.powf(u1)]
    } else {
        [u0, u1]
    };
    let lab_par = par_reals(heap, "lab");
    let nint = if x_axis {
        lab_par.first().copied().unwrap_or(5.0)
    } else {
        lab_par.get(1).copied().unwrap_or(5.0)
    } as i32;
    let lineoff = if line.is_finite() {
        0.0
    } else {
        line = mgp[2];
        line
    };
    let lineoff = if pos.is_finite() {
        0.0
    } else {
        pos = f64::NAN;
        lineoff
    };
    let at_value = slots[1].filter(|v| *v != ValueId::NIL);
    let create_at = at_value.is_none();
    let mut at: Vec<f64> = match at_value {
        None => {
            let mut warnings = Vec::new();
            let ticks = r_core::graphics::axis_scales::create_at_vector(
                [axp[0], axp[1], axp[2]],
                usr,
                nint,
                logflag,
                &mut warnings,
            )
            .map_err(condition)?;
            for message in warnings {
                warn(heap, message);
            }
            ticks
        }
        Some(v) => match heap.object(v) {
            Some(RObject::String(values)) => values
                .iter()
                .map(|s| {
                    interner
                        .string_text(*s)
                        .trim()
                        .parse::<f64>()
                        .unwrap_or(f64::NAN)
                })
                .collect(),
            _ => reals_of_value(heap, v)
                .map_err(|_| condition("invalid type for axis labels".to_string()))?,
        },
    };
    let mut labels: Vec<Option<String>> = Vec::new();
    if dolabels {
        labels = match lab {
            Some(lab) if !lab.is_empty() => {
                if create_at {
                    return Err(condition("'labels' is supplied and not 'at'".to_string()));
                }
                lab
            }
            _ => labelformat_reals(&at).into_iter().map(Some).collect(),
        };
        if at.len() != labels.len() {
            return Err(condition(format!(
                "'at' and 'labels' lengths differ, {} != {}",
                at.len(),
                labels.len()
            )));
        }
    }
    // rsort_with_index: NaNs last, the label index carried along.
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (at[a], at[b]);
        match (x.is_nan(), y.is_nan()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        }
    });
    at = order.iter().map(|&i| at[i]).collect();
    let n_all = at.len();
    let mut n = 0;
    for (i, x) in at.iter().enumerate() {
        if x.is_finite() {
            n = i + 1;
        }
    }
    if n_all > 0 && n == 0 {
        return Err(condition("no locations are finite".to_string()));
    }
    heap.eval.visible = false;
    if n == 0 || axt == "n" {
        return Ok(ValueId::NIL);
    }
    heap.graphics.begin_drawing();
    let result = heap.alloc(RObject::Real(at.clone()));
    // coerceVector/duplicate keep the supplied at's attributes; the
    // in-place sort leaves them unpermuted.
    if let Some(source) = at_value
        && let Some(attrib) = heap.get(source).map(|cell| cell.attrib)
        && attrib != ValueId::NIL
        && let Some(cell) = heap.get_mut(result)
    {
        cell.attrib = attrib;
    }
    roots.protect(result);

    // ---- drawing, in device (y-down raster) units ----
    let regions = heap.graphics.layout.regions();
    let plot = regions.plot;
    let ps = par_real(heap, "ps", heap.graphics.device_pointsize());
    let mex = par_real(heap, "mex", 1.0);
    let line_h = mex * cexbase * 1.2 * heap.graphics.device_pointsize();
    let pin = par_reals(heap, "pin");
    let to_dev = |heap: &Heap, v: f64| -> f64 {
        let (dx, dy) = if x_axis {
            heap.graphics.user_to_device(v, 1.0)
        } else {
            heap.graphics.user_to_device(1.0, v)
        };
        if x_axis { f64::from(dx) } else { f64::from(dy) }
    };
    // Clip limits (getxlimits/getylimits) in user units.
    let limits = match xpd {
        0 => usr,
        region => {
            let rect = if region == 1 {
                regions.figure
            } else {
                regions.device
            };
            let (lo_dev, hi_dev) = if x_axis {
                (rect[0], rect[2])
            } else {
                (rect[3], rect[1])
            };
            let (p_lo, p_hi) = if x_axis {
                (plot[0], plot[2])
            } else {
                (plot[3], plot[1])
            };
            let (l0, l1) = if logflag { (u0, u1) } else { (usr[0], usr[1]) };
            let map = |d: f64| {
                let v = l0 + (d - p_lo) / (p_hi - p_lo) * (l1 - l0);
                if logflag { 10f64.powf(v) } else { v }
            };
            [map(lo_dev), map(hi_dev)]
        }
    };
    let (low, high) = get_axis_limits(limits[0], limits[1], logflag);
    let clamp = |v: f64| high.min(low.max(v));
    let axis_low = to_dev(heap, clamp(at[0]));
    let axis_high = to_dev(heap, clamp(at[n - 1]));
    // Outward is +y (down) for side 1, -y for 3, -x for 2, +x for 4.
    let outward = if side == 1 || side == 4 { 1.0 } else { -1.0 };
    let edge = match side {
        1 => {
            if outer {
                regions.inner[3]
            } else {
                plot[3]
            }
        }
        3 => {
            if outer {
                regions.inner[1]
            } else {
                plot[1]
            }
        }
        2 => {
            if outer {
                regions.inner[0]
            } else {
                plot[0]
            }
        }
        _ => {
            if outer {
                regions.inner[2]
            } else {
                plot[2]
            }
        }
    };
    let axis_base = if pos.is_finite() {
        if x_axis {
            f64::from(heap.graphics.user_to_device(1.0, pos).1)
        } else {
            f64::from(heap.graphics.user_to_device(pos, 1.0).0)
        }
    } else {
        edge + outward * line * line_h
    };
    // Tick offset, inward positive exactly as GNU's NFC tck_offset.
    let tick_inward = if tck.is_finite() {
        let plot_extent = if x_axis {
            plot[3] - plot[1]
        } else {
            plot[2] - plot[0]
        };
        if tck > 0.5 {
            tck * plot_extent
        } else {
            let xu = tck * pin.first().copied().unwrap_or(1.0);
            let yu = tck * pin.get(1).copied().unwrap_or(1.0);
            (if xu.abs() < yu.abs() { xu } else { yu }) * 72.0
        }
    } else {
        tcl * line_h
    };
    let axis_tick = axis_base - outward * tick_inward;
    let stroke_for = |heap: &Heap, color: &str, width: f64| {
        crate::drawing::stroke_with_line_style(
            heap,
            color_of_name(color),
            Some(width),
            Some(lty.clone()),
        )
    };
    let point = |along: f64, across: f64| -> (f32, f32) {
        if x_axis {
            (along as f32, across as f32)
        } else {
            (across as f32, along as f32)
        }
    };
    let mut operations = Vec::new();
    if doticks {
        if lwd == f64::INFINITY || lwd_ticks == f64::INFINITY {
            return Err(EvalError::TypeError("'lwd' must be non-negative and finite").into());
        }
        if lwd > 0.0 {
            let (x0, y0) = point(axis_low, axis_base);
            let (x1, y1) = point(axis_high, axis_base);
            let stroke = stroke_for(heap, &col, lwd);
            operations.push(DrawOperation::Path(Path {
                commands: vec![PathCommand::MoveTo(x0, y0), PathCommand::LineTo(x1, y1)],
                stroke,
                anti_alias: true,
                ..Default::default()
            }));
        }
        if lwd_ticks > 0.0 {
            let mut commands = Vec::new();
            for &v in &at[..n] {
                if low <= v && v <= high {
                    let d = to_dev(heap, v);
                    let (x0, y0) = point(d, axis_base);
                    let (x1, y1) = point(d, axis_tick);
                    commands.push(PathCommand::MoveTo(x0, y0));
                    commands.push(PathCommand::LineTo(x1, y1));
                }
            }
            if !commands.is_empty() {
                let stroke = stroke_for(heap, &col_ticks, lwd_ticks);
                operations.push(DrawOperation::Path(Path {
                    commands,
                    stroke,
                    anti_alias: true,
                    ..Default::default()
                }));
            }
        }
    }
    if dolabels {
        let font_used = if font == NA_INTEGER { font_axis } else { font };
        let face = font_face(font_used);
        let size = (ps * cexbase * cex_axis) as f32;
        let book = r_graphics_engine::default_font_book();
        let m_metrics = book.measure_text("m", size, face);
        let gap_dev = gap
            * if perpendicular {
                f64::from(m_metrics.ascent + m_metrics.descent)
            } else {
                f64::from(m_metrics.width)
            };
        let adj = if hadj.is_finite() {
            hadj
        } else if perpendicular {
            if side == 1 || side == 2 { 1.0 } else { 0.0 }
        } else {
            0.5
        };
        // Distance of the label line from the plot edge, in lines.
        let base_lines = (axis_base - edge) * outward / line_h;
        let axis_lab = base_lines + mgp[1] - lineoff;
        let color = color_of_name(&col_axis);
        let reversed = usr[0] > usr[1];
        let indices: Vec<usize> = if reversed {
            (0..n).rev().collect()
        } else {
            (0..n).collect()
        };
        let ylbias = par_real(heap, "ylbias", 0.2);
        let mut tlast = f64::NEG_INFINITY;
        for i in indices {
            let v = at[i];
            if !v.is_finite() || !(low < v && v < high) {
                continue;
            }
            let Some(text) = labels.get(order[i]).cloned().flatten() else {
                continue;
            };
            let padjval = compute_padj(padj[i % padj.len()], side, las);
            let metrics = book.measure_text(&text, size, face);
            let along = to_dev(heap, v);
            let labw = if perpendicular {
                f64::from(metrics.ascent + metrics.descent)
            } else {
                f64::from(metrics.width)
            };
            // Overlap test along increasing device coordinate.
            let temp = if x_axis { along } else { -along };
            let tnew = temp - 0.5 * labw;
            if tnew - tlast < gap_dev {
                continue;
            }
            tlast = temp + 0.5 * labw;
            let height = f64::from(metrics.ascent);
            // GMtext: the label's baseline sits on margin line
            // axis_lab + ylbias, padj moving it along the text's up axis.
            let across = edge + outward * (axis_lab + ylbias) * line_h;
            let shift = padjval * height;
            let (angle, position) = match (x_axis, perpendicular) {
                (true, false) => (0.0, point(along, across + shift)),
                (true, true) => (90.0, point(along + shift, across)),
                (false, false) => (90.0, point(along, across + shift)),
                (false, true) => (0.0, point(along + shift, across)),
            };
            let anchor = TextAnchor::Adjust(adj as f32);
            operations.push(DrawOperation::Text {
                text,
                position: Point {
                    x: position.0,
                    y: position.1,
                },
                params: PlotParameters {
                    font_face: face,
                    font_size: size,
                    text_color: color,
                    dpi: 72.0,
                    text_anchor: anchor,
                    text_angle: angle,
                    ..Default::default()
                },
            });
        }
    }
    crate::draw_in_margins(heap, operations);
    heap.eval.visible = false;
    Ok(result)
}
