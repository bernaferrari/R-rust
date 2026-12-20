//! axis() — GNU's graphics/R/axis.R wrapper over plot.c's `C_axis`:
//! CreateAtVector tick positions, labelformat labels, inline par
//! processing (las, cex.axis, col.axis, font.axis, mgp, tck/tcl,
//! xaxt/yaxt, xpd), tick/label clipping through GetAxisLimits, the
//! gap.axis overlap rule, and the sorted `at` return value.

mod drawing;
mod options;
use options::{AxisOptions, Labels};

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
use r_core::object::{NA_INTEGER, NA_REAL_BITS, RObject};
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
        Some(RObject::Raw(values)) => values.iter().map(|v| Some(format!("{v:02x}"))).collect(),
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|&z| (!z.is_na()).then(|| r_core::print::format_complex_scalar_d(z, 15)))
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

fn parse_real(text: &str, invalid: &mut bool) -> f64 {
    parse_double_str(text).unwrap_or_else(|| {
        *invalid |= text != "\0NA" && !text.trim().is_empty();
        f64::from_bits(NA_REAL_BITS)
    })
}

fn complex_real(z: r_core::object::RComplex, imaginary: &mut bool) -> f64 {
    if z.r.is_nan() || z.i.is_nan() {
        return f64::from_bits(NA_REAL_BITS);
    }
    *imaginary |= z.i != 0.;
    z.r
}

fn axis_real(heap: &mut Heap, interner: &SymbolInterner, value: ValueId) -> f64 {
    let mut warned = false;
    let (number, message) = match heap.object(value) {
        Some(RObject::String(strings)) if !strings.is_empty() => (
            parse_real(interner.string_text(strings[0]), &mut warned),
            "NAs introduced by coercion",
        ),
        Some(RObject::Complex(values)) if !values.is_empty() => (
            complex_real(values[0], &mut warned),
            "imaginary parts discarded in coercion",
        ),
        _ => return as_real(heap, interner, value),
    };
    if warned {
        warn(heap, message.into());
    }
    number
}

fn axis_integer(heap: &mut Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    let x = axis_real(heap, interner, value);
    if x.is_nan() {
        NA_INTEGER
    } else if x.abs() >= 2147483648. {
        warn(heap, "NAs introduced by coercion to integer range".into());
        NA_INTEGER
    } else {
        x as i32
    }
}

/// coerceVector(..., REALSXP) warns once per atomic vector. Failed parses
/// produce NA_real_, which stays distinct from NaN in the returned ticks.
fn axis_reals(
    heap: &mut Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<Vec<f64>, RSignal> {
    heap.check_allocation(vector_length(heap, value).unwrap_or(0), size_of::<f64>())?;
    let mut warned = false;
    let (numbers, message) = match heap.object(value) {
        _ if value == ValueId::NIL => return Ok(Vec::new()),
        Some(RObject::String(values)) => (
            values
                .iter()
                .map(|&s| parse_real(interner.string_text(s), &mut warned))
                .collect(),
            "NAs introduced by coercion",
        ),
        Some(RObject::Complex(values)) => (
            values
                .iter()
                .map(|&z| complex_real(z, &mut warned))
                .collect(),
            "imaginary parts discarded in coercion",
        ),
        Some(RObject::Raw(values)) => return Ok(values.iter().map(|&v| f64::from(v)).collect()),
        Some(RObject::List(items)) => {
            if !items.iter().all(|&id| {
                matches!(
                    heap.object(id).and_then(r_core::altrep::vector_len),
                    Some(0 | 1)
                )
            }) {
                return Err(condition(
                    "'list' object cannot be coerced to type 'double'".into(),
                ));
            }
            let items = items.clone();
            return items
                .into_iter()
                .map(|id| {
                    if let Some(RObject::Raw(v)) = heap.object(id)
                        && !v.is_empty()
                    {
                        return Err(
                            EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into(),
                        );
                    }
                    Ok(axis_real(heap, interner, id))
                })
                .collect();
        }
        _ => {
            return reals_of_value(heap, value).map_err(|_| {
                let name = r_core::prim::type_name(heap, value);
                condition(match name {
                    "environment" => "environments cannot be coerced to other types".into(),
                    "expression" => "'list' object cannot be coerced to type 'double'".into(),
                    "language" | "symbol" | "pairlist" => {
                        format!("'{name}' object cannot be coerced to type 'double'")
                    }
                    _ => format!("cannot coerce type '{name}' to vector of type 'double'"),
                })
            });
        }
    };
    if warned {
        warn(heap, message.into());
    }
    Ok(numbers)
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

    for (_, value) in &dots {
        roots.protect(*value);
    }
    let (options, labels) = AxisOptions::parse(heap, interner, &slots, &dots)?;
    let scale = AxisScale::from_par(heap, &options);
    let source = slots[1].filter(|v| *v != ValueId::NIL);
    let ticks = Ticks::prepare(heap, interner, source, &scale, labels)?;
    heap.eval.visible = false;
    if ticks.positions.is_empty() || options.hidden {
        return Ok(ValueId::NIL);
    }
    heap.graphics.begin_drawing();
    let operations = drawing::operations(heap, &options, &scale, &ticks)?;
    let result = roots.protect(heap.alloc(RObject::Real(ticks.positions)));
    // coerceVector/duplicate keep the supplied at's attributes; the
    // in-place sort leaves them unpermuted.
    if let Some(source) = source
        && let Some(attrib) = heap.get(source).map(|cell| cell.attrib)
        && attrib != ValueId::NIL
        && let Some(cell) = heap.get_mut(result)
    {
        cell.attrib = attrib;
    }
    crate::draw_in_margins(heap, operations);
    heap.eval.visible = false;
    Ok(result)
}

/// On log axes par("usr") stores exponents, but tick positions and
/// clipping limits are in the original data units.
struct AxisScale {
    horizontal: bool,
    axp: Option<[f64; 3]>,
    log: bool,
    limits: [f64; 2],
    data: [f64; 2],
}

impl AxisScale {
    fn from_par(heap: &Heap, options: &AxisOptions) -> Self {
        let horizontal = options.horizontal();
        let usr = par_reals(heap, "usr");
        let limits = if horizontal {
            [usr[0], usr[1]]
        } else {
            [usr[2], usr[3]]
        };
        let log = heap
            .graphics
            .logical_override(if horizontal { "xlog" } else { "ylog" });
        let data = if log {
            limits.map(|v| 10f64.powf(v))
        } else {
            limits
        };
        Self {
            horizontal,
            axp: options.style.axp,
            log,
            limits,
            data,
        }
    }

    fn default_ticks(&self, heap: &mut Heap) -> Result<Vec<f64>, RSignal> {
        let axp = self.axp.unwrap_or_else(|| {
            let values = par_reals(heap, if self.horizontal { "xaxp" } else { "yaxp" });
            [values[0], values[1], values[2]]
        });
        if !self.log || axp[2] < 0. {
            // CreateAtVector allocates n + 1 ticks using a signed int.
            let count = (axp[2].abs() as i32)
                .checked_add(1)
                .ok_or(EvalError::TypeError(
                    "negative length vectors are not allowed",
                ))?;
            heap.check_allocation(count as usize, size_of::<f64>())?;
        }
        let lab = par_reals(heap, "lab");
        let nint = lab
            .get(usize::from(!self.horizontal))
            .copied()
            .unwrap_or(5.) as i32;
        let mut warnings = Vec::new();
        let ticks = r_core::graphics::axis_scales::create_at_vector(
            axp,
            self.data,
            nint,
            self.log,
            &mut warnings,
        )
        .map_err(condition)?;
        for message in warnings {
            warn(heap, message);
        }

        Ok(ticks)
    }
}

struct Ticks {
    positions: Vec<f64>,
    labels: Vec<Option<String>>,
}

impl Ticks {
    fn prepare(
        heap: &mut Heap,
        interner: &SymbolInterner,
        source: Option<ValueId>,
        scale: &AxisScale,
        labels: Option<Labels>,
    ) -> Result<Self, RSignal> {
        let at = match source {
            None => scale.default_ticks(heap)?,
            Some(v) => axis_reals(heap, interner, v)?,
        };

        let labels = match labels {
            None => Vec::new(),
            Some(Labels::Automatic) => labelformat_reals(&at).into_iter().map(Some).collect(),
            Some(Labels::Explicit(_)) if source.is_none() => {
                return Err(condition("'labels' is supplied and not 'at'".to_string()));
            }
            Some(Labels::Explicit(lab)) if lab.len() != at.len() => {
                return Err(condition(format!(
                    "'at' and 'labels' lengths differ, {} != {}",
                    at.len(),
                    lab.len()
                )));
            }
            Some(Labels::Explicit(lab)) => lab,
        };
        Self::sorted(at, labels)
    }

    fn sorted(at: Vec<f64>, mut labels: Vec<Option<String>>) -> Result<Self, RSignal> {
        if !at.is_empty() && !at.iter().any(|v| v.is_finite()) {
            return Err(condition("no locations are finite".to_string()));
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

        let positions = order.iter().map(|&i| at[i]).collect();
        if !labels.is_empty() {
            labels = order.into_iter().map(|i| labels[i].take()).collect();
        }
        Ok(Self { positions, labels })
    }
}
