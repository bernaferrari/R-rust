//! Low-level drawing primitives — lines, rectangles, points, text, axes,
//! plot boxes, titles, marginal text, segments, reference lines, polygons,
//! and arrows. This is the Rust primitive counterpart of GNU R's `plot.c`
//! and `engine.c` drawing machinery.

mod contour;
mod margin;
mod title;
pub use margin::draw_margin_text;
pub use title::draw_title;
mod plotmath;
pub use contour::ContourGrid;

use crate::colors::resolve_named_color;
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_matched_args_dots, reals_of_value, string_operand};

/// Coordinates and optional axis labels produced by grDevices::xy.coords.
pub(crate) struct PlotCoordinates {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub xlab: ValueId,
    pub ylab: ValueId,
}

pub(crate) fn plot_coordinates(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    x: Option<ValueId>,
    y: Option<ValueId>,
    labels: Option<(ValueId, ValueId)>,
    log: Option<ValueId>,
) -> Result<PlotCoordinates, RSignal> {
    let x = x.ok_or(EvalError::Condition(
        "argument \"x\" is missing, with no default".into(),
    ))?;
    let y = y.unwrap_or(ValueId::NIL);
    // plot() forwards normalized doubles to its glyph primitives.
    if labels.is_none()
        && log.is_none()
        && let (Some(RObject::Real(xs)), Some(RObject::Real(ys))) = (heap.object(x), heap.object(y))
        && xs.len() == ys.len()
        && heap.get(x).is_some_and(|cell| cell.attrib == ValueId::NIL)
        && heap.get(y).is_some_and(|cell| cell.attrib == ValueId::NIL)
    {
        return Ok(PlotCoordinates {
            x: xs.clone(),
            y: ys.clone(),
            xlab: ValueId::NIL,
            ylab: ValueId::NIL,
        });
    }
    let symbol = interner.intern_symbol("xy.coords");
    let binding = heap
        .packages
        .package_registry
        .get("grDevices")
        .and_then(|ns| r_core::env::lookup_in_frame(heap, *ns, symbol))
        .ok_or(EvalError::TypeError("grDevices::xy.coords is unavailable"))?;
    let fun = r_core::eval::force_if_promise(heap, interner, binding.value)?;
    // The matcher has already evaluated the inputs, including any language
    // objects supplied as data. Preserve them when the R closure forces x/y.
    let [x, y] = [x, y].map(|value| {
        heap.alloc(RObject::Promise {
            expr: value,
            env: ValueId::NIL,
            value,
        })
    });
    let set_lab = heap.alloc(RObject::Logical(vec![i32::from(labels.is_some())]));
    let (xlab, ylab) = labels.unwrap_or((ValueId::NIL, ValueId::NIL));
    let mut named = vec![("setLab", set_lab)];
    if let Some(log) = log {
        named.push(("log", log));
    }
    let args = crate::par::graphics_call_args(heap, interner, &[x, y, xlab, ylab], &named);
    let call = heap.alloc(RObject::Language {
        car: fun,
        cdr: args,
        tag: ValueId::NIL,
    });
    let result = r_core::eval::eval(heap, interner, call, caller_env)?;
    let Some(RObject::List(items)) = heap.object(result) else {
        return Err(EvalError::TypeError("invalid xy.coords result").into());
    };
    let [x, y, xlab, ylab] = items.as_slice() else {
        return Err(EvalError::TypeError("invalid xy.coords result").into());
    };
    Ok(PlotCoordinates {
        x: reals_of_value(heap, *x)?,
        y: reals_of_value(heap, *y)?,
        xlab: *xlab,
        ylab: *ylab,
    })
}

/// Draw a polyline. Non-finite coordinates start a new subpath.
pub fn lines_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{DrawOperation, Path, PathCommand};
    if !heap.graphics.frame_started() {
        return Err(RSignal::error(EvalError::Condition(
            "plot.new has not been called yet".to_string(),
        )));
    }
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "y", "col", "lty", "lwd"],
    )?;
    let roots = heap.eval.eval_roots.frame();
    for &value in slots.iter().flatten() {
        roots.protect(value);
    }
    let coords = plot_coordinates(heap, interner, caller_env, slots[0], slots[1], None, None)?;
    let styles = LineStyles::new(heap, interner, slots[3], slots[4])?;
    heap.graphics.begin_drawing();
    if coords.x.is_empty() {
        return Ok(ValueId::NIL);
    }
    let color = line_color(heap, interner, slots[2], 0);
    let mut commands = Vec::new();
    let mut pen_up = true;
    for (x, y) in coords.x.into_iter().zip(coords.y) {
        if !x.is_finite() || !y.is_finite() {
            pen_up = true;
            continue;
        }
        let (dx, dy) = heap.graphics.user_to_device(x, y);
        if pen_up {
            commands.push(PathCommand::MoveTo(dx, dy));
            pen_up = false;
        } else {
            commands.push(PathCommand::LineTo(dx, dy));
        }
    }
    if !commands.is_empty() {
        let path = Path {
            commands,
            stroke: stroke_with_line_style(
                heap,
                color,
                styles.width(0).filter(|w| w.is_finite()),
                styles.line_type(0),
            ),
            anti_alias: true,
            ..Default::default()
        };
        heap.graphics.scene_mut().push(DrawOperation::Path(path));
    }
    Ok(ValueId::NIL)
}

// GNU plot.c FixupLty validates the entire vector before GMode, while
// FixupLwd maps negative widths to NA. Recycle by input position, including
// positions skipped because a coordinate or color was missing.
struct LineStyles {
    types: Vec<String>,
    widths: Vec<f64>,
}

impl LineStyles {
    fn new(
        heap: &mut Heap,
        interner: &SymbolInterner,
        lty: Option<ValueId>,
        lwd: Option<ValueId>,
    ) -> Result<Self, RSignal> {
        let mut types = Vec::new();
        if let Some(value) = lty {
            let n = r_core::prim::vector_length(heap, value).unwrap_or(0);
            if n > 0 && matches!(heap.object(value), Some(RObject::Logical(_))) {
                return Err(EvalError::Condition("invalid line type".into()).into());
            }
            for index in 0..n {
                types.push(crate::par_specify::lty_at(heap, interner, value, index)?);
            }
        }
        let mut widths = match lwd {
            None | Some(ValueId::NIL) => Vec::new(),
            Some(value) => match heap.object(value) {
                Some(RObject::String(values)) => {
                    let mut warn = false;
                    let widths = values
                        .iter()
                        .map(|s| {
                            let text = interner.string_text(*s).trim();
                            text.parse::<f64>().unwrap_or_else(|_| {
                                warn |= !matches!(text, "" | "\0NA");
                                f64::NAN
                            })
                        })
                        .collect();
                    if warn {
                        r_math::error::warn_message_to(
                            "NAs introduced by coercion",
                            &mut heap.math.warnings,
                        );
                    }
                    widths
                }
                _ => reals_of_value(heap, value)?,
            },
        };
        for width in &mut widths {
            if *width < 0.0 {
                *width = f64::NAN;
            }
        }
        Ok(Self { types, widths })
    }

    fn width(&self, index: usize) -> Option<f64> {
        self.widths.get(index % self.widths.len().max(1)).copied()
    }

    fn line_type(&self, index: usize) -> Option<String> {
        self.types.get(index % self.types.len().max(1)).cloned()
    }

    fn stroke(
        &self,
        heap: &Heap,
        color: r_graphics_engine::Color,
        index: usize,
    ) -> Result<r_graphics_engine::Stroke, RSignal> {
        let width = self.width(index);
        if width == Some(f64::INFINITY) {
            return Err(
                EvalError::Condition("'lwd' must be non-negative and finite".into()).into(),
            );
        }
        let color = if width.is_some_and(f64::is_nan) {
            Default::default()
        } else {
            color
        };
        Ok(stroke_with_line_style(
            heap,
            color,
            width,
            self.line_type(index),
        ))
    }
}

fn line_color(
    heap: &Heap,
    interner: &SymbolInterner,
    col: Option<ValueId>,
    index: usize,
) -> r_graphics_engine::Color {
    match col {
        None | Some(ValueId::NIL) => r_graphics_engine::Color::BLACK,
        Some(value) => resolve_rcolor(heap, interner, value, index).unwrap_or_default(),
    }
}

fn canonical_lty(index: i32) -> &'static str {
    match index {
        0 => "blank",
        2 => "dashed",
        3 => "dotted",
        4 => "dotdash",
        5 => "longdash",
        6 => "twodash",
        _ => "solid",
    }
}

/// Build a stroke with optional call-specific lwd/lty overriding the par
/// cascade. The engine's Stroke is the render-state path for both width
/// and dash pattern, so these are genuine rendering parameters rather
/// than tolerated placeholders.
pub(crate) fn stroke_with_line_style(
    heap: &Heap,
    color: r_graphics_engine::Color,
    lwd_override: Option<f64>,
    lty_override: Option<String>,
) -> r_graphics_engine::Stroke {
    use r_graphics_engine::{Color, DashPattern, Stroke};
    const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let lwd = lwd_override.unwrap_or_else(|| match heap.graphics.query("lwd") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
        Some(r_core::graphics::layout::ParValue::Integer(v)) if v.len() == 1 => v[0] as f64,
        _ => 1.0,
    });
    let lwd = if lwd.is_nan() { 1.0 } else { lwd };
    let width = lwd.clamp(0.5, f64::from(f32::MAX) / 16.0) as f32;
    let lty_name = lty_override.unwrap_or_else(|| match heap.graphics.query("lty") {
        Some(r_core::graphics::layout::ParValue::String(text)) => text,
        Some(r_core::graphics::layout::ParValue::Integer(v)) if !v.is_empty() => {
            canonical_lty(v[0]).to_string()
        }
        Some(r_core::graphics::layout::ParValue::Real(v)) if !v.is_empty() => {
            canonical_lty(v[0] as i32).to_string()
        }
        _ => "solid".to_string(),
    });
    let intervals: Option<Vec<f32>> = match lty_name.as_str() {
        "dashed" => Some(vec![4.0 * width, 4.0 * width]),
        "dotted" => Some(vec![width, 3.0 * width]),
        "dotdash" => Some(vec![width, 3.0 * width, 4.0 * width, 4.0 * width]),
        "longdash" => Some(vec![7.0 * width, 3.0 * width]),
        "twodash" => Some(vec![2.0 * width, 2.0 * width, 6.0 * width, 2.0 * width]),
        "blank" | "solid" => None,
        pattern => pattern
            .chars()
            .map(|ch| ch.to_digit(16).map(|v| v as f32 * width))
            .collect(),
    };
    let color = if lty_name == "blank" {
        TRANSPARENT
    } else {
        color
    };
    let mut stroke = Stroke::new(width, color);
    // GNU's initial line style is round/round with mitre limit ten.
    // The portable engine's generic constructor uses the PDF/SVG-conventional
    // butt/miter/four values, so the R primitive layer installs the graphics
    // context values explicitly.
    stroke.cap = r_graphics_engine::LineCap::Round;
    stroke.join = r_graphics_engine::LineJoin::Round;
    stroke.miter_limit = 10.0;
    if lty_name != "solid"
        && lty_name != "blank"
        && let Some(iv) = intervals
    {
        stroke.dash_pattern = Some(DashPattern {
            intervals: iv,
            offset: 0.0,
        });
    }
    stroke
}

/// Apply the line type supplied by the registered graphics path entry.
pub fn path_stroke(
    heap: &Heap,
    interner: &SymbolInterner,
    color: r_graphics_engine::Color,
    lty: ValueId,
) -> Result<r_graphics_engine::Stroke, RSignal> {
    if lty == ValueId::NIL
        || matches!(heap.object(lty),Some(RObject::Integer(v)|RObject::Logical(v)) if v.first()==Some(&i32::MIN))
    {
        return Ok(par_stroke(heap, color));
    }
    let style = crate::par_specify::lty_name(heap, interner, lty)?;
    Ok(stroke_with_line_style(heap, color, None, Some(style)))
}

/// Build the stroke GNU's lwd/lty cascade specifies exactly: lwd
/// scales the base width, lty maps both its numeric and string forms
/// onto GNU's dash intervals in units of the width — dashed 4,4,
/// dotted 1,3, dotdash 1,3,4,4, longdash 7,3, twodash 2,2,6,2,
/// blank suppressing stroke through transparency.
pub fn par_stroke(heap: &Heap, color: r_graphics_engine::Color) -> r_graphics_engine::Stroke {
    stroke_with_line_style(heap, color, None, None)
}

pub fn resolve_rcolor(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    index: usize,
) -> Option<r_graphics_engine::Color> {
    use r_graphics_engine::Color;
    // The R 4.x default palette exactly as the pinned oracle — black,
    /// the six hues, then gray62.
    const PALETTE: [Color; 8] = [
        Color::BLACK,
        Color {
            r: 0xDF,
            g: 0x53,
            b: 0x6B,
            a: 255,
        },
        Color {
            r: 0x61,
            g: 0xD0,
            b: 0x4F,
            a: 255,
        },
        Color {
            r: 0x22,
            g: 0x97,
            b: 0xE6,
            a: 255,
        },
        Color {
            r: 0x28,
            g: 0xE2,
            b: 0xE5,
            a: 255,
        },
        Color {
            r: 0xCD,
            g: 0x0B,
            b: 0xBC,
            a: 255,
        },
        Color {
            r: 0xF5,
            g: 0xC7,
            b: 0x10,
            a: 255,
        },
        Color {
            r: 0x9E,
            g: 0x9E,
            b: 0x9E,
            a: 255,
        },
    ];
    match heap.object(value) {
        Some(RObject::String(values)) => {
            let text = interner.string_text(*values.get(index % values.len().max(1))?);
            Some(match text {
                "black" => Color::BLACK,
                "white" => Color::WHITE,
                "red" => Color::RED,
                "blue" => Color::BLUE,
                "green" => Color {
                    r: 0,
                    g: 255,
                    b: 0,
                    a: 255,
                },
                "yellow" => Color {
                    r: 255,
                    g: 255,
                    b: 0,
                    a: 255,
                },
                "cyan" => Color {
                    r: 0,
                    g: 255,
                    b: 255,
                    a: 255,
                },
                "magenta" => Color {
                    r: 255,
                    g: 0,
                    b: 255,
                    a: 255,
                },
                "gray" | "grey" => Color {
                    r: 190,
                    g: 190,
                    b: 190,
                    a: 255,
                },
                "orange" => Color {
                    r: 255,
                    g: 165,
                    b: 0,
                    a: 255,
                },
                "purple" => Color {
                    r: 160,
                    g: 32,
                    b: 240,
                    a: 255,
                },
                "brown" => Color {
                    r: 165,
                    g: 42,
                    b: 42,
                    a: 255,
                },
                "pink" => Color {
                    r: 255,
                    g: 192,
                    b: 203,
                    a: 255,
                },
                "transparent" | "NA" => return None,
                other => {
                    // The full 657-entry database with hex parsing
                    // exactly as col2rgb — every GNU color name
                    // resolves in drawing primitives.
                    if let Some((r, g, b, a)) = resolve_named_color(other) {
                        return Some(Color {
                            r: r as u8,
                            g: g as u8,
                            b: b as u8,
                            a: a as u8,
                        });
                    }
                    return None;
                }
            })
        }
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let idx = *values.get(index % values.len().max(1))?;
            if idx == i32::MIN || idx < 1 {
                None
            } else {
                Some(PALETTE[((idx - 1) as usize) % PALETTE.len()])
            }
        }
        Some(RObject::Real(values)) => {
            let idx = *values.get(index % values.len().max(1))? as i32;
            if idx < 1 {
                None
            } else {
                Some(PALETTE[((idx - 1) as usize) % PALETTE.len()])
            }
        }
        _ => None,
    }
}

// GNU plot.c treats four empty vectors as a no-op. Mixed lengths
// cannot be recycled and must fail before entering drawing mode.
fn coordinate_count(lengths: [usize; 4]) -> Result<usize, EvalError> {
    let n = lengths.into_iter().max().unwrap_or(0);
    if n > 0 && lengths.contains(&0) {
        return Err(EvalError::Condition(
            "cannot mix zero-length and non-zero-length coordinates".into(),
        ));
    }
    Ok(n)
}

/// rect(xleft, ybottom, xright, ytop) — GNU's recycled quads exactly:
/// fill with col (transparent when NA), stroke with border. The four
/// coordinates recycle against each other in lockstep.
pub fn rect_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if !heap.graphics.frame_started() {
        return Err(RSignal::error(EvalError::Condition(
            "plot.new has not been called yet".to_string(),
        )));
    }
    use r_graphics_engine::{Color, DrawOperation, Path};
    // Positional order covers GNU's first four exactly; col/border are
    // effectively always named in practice — the density/angle/lty
    // slots of GNU's full signature remain unwired. GNU's lazy evaluation
    // never forces density/angle outside the shading branch — legend's
    // rect2 forwards a missing angle through exactly this path — so
    // they drop out of the argument list unevaluated rather than
    // surfacing a missing-argument error GNU never raises.
    let mut filtered = ValueId::NIL;
    {
        let mut cursor = args;
        let mut cells: Vec<(ValueId, ValueId)> = Vec::new();
        while let Some((car, cdr, tag)) = r_core::prim::pairlist_parts(heap, cursor) {
            let tag_name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            if !matches!(tag_name.as_deref(), Some("density") | Some("angle")) {
                cells.push((car, tag));
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        for (car, tag) in cells.into_iter().rev() {
            filtered = heap.alloc(RObject::Pairlist {
                car,
                cdr: filtered,
                tag,
            });
        }
    }
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        filtered,
        caller_env,
        &[
            "xleft", "ybottom", "xright", "ytop", "col", "border", "lty", "lwd",
        ],
    )?;
    let coord = |slot: usize| -> Vec<f64> {
        slots[slot]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default()
    };
    let xl = coord(0);
    let yb = coord(1);
    let xr = coord(2);
    let yt = coord(3);
    let count = coordinate_count([xl.len(), yb.len(), xr.len(), yt.len()])?;
    if count == 0 {
        return Ok(ValueId::NIL);
    }
    let styles = LineStyles::new(heap, interner, slots[6], slots[7])?;
    heap.graphics.begin_drawing();
    for i in 0..count {
        let x0 = xl[i % xl.len()];
        let y0 = yb[i % yb.len()];
        let x1 = xr[i % xr.len()];
        let y1 = yt[i % yt.len()];
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            continue;
        }
        let (dx0, dy1) = heap.graphics.user_to_device(x0, y0);
        let (dx1, dy0) = heap.graphics.user_to_device(x1, y1);
        let x = dx0.min(dx1);
        let y = dy0.min(dy1);
        let w = (dx1 - dx0).abs();
        let h = (dy1 - dy0).abs();
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let fill = slots[4]
            .and_then(|v| resolve_rcolor(heap, interner, v, i))
            .unwrap_or(Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            });
        let border = match slots[5] {
            Some(v) => resolve_rcolor(heap, interner, v, i).unwrap_or(Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            }),
            None => Color::BLACK,
        };
        let path = Path {
            fill,
            stroke: styles.stroke(heap, border, i)?,
            anti_alias: true,
            ..Path::rect(x, y, w, h)
        };
        heap.graphics.scene_mut().push(DrawOperation::Path(path));
    }
    Ok(ValueId::NIL)
}

/// points(x, y, pch, col) — GNU's scatter exactly as far as the core
/// symbols reach: pch 1 open circle, 16 filled, 3 plus, sized by
/// cex-scaled half character exactly as GSymbol's ipr-scaled radius.
/// Other pch values fall to the open circle pending the symbol atlas.
pub fn points_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "y", "pch", "col", "cex"],
    )?;
    let roots = heap.eval.eval_roots.frame();
    for &value in slots.iter().flatten() {
        roots.protect(value);
    }
    let coords = plot_coordinates(heap, interner, caller_env, slots[0], slots[1], None, None)?;
    heap.graphics.begin_drawing();
    if coords.x.is_empty() {
        return Ok(ValueId::NIL);
    }
    // pch resolves per-point with GNU's recycling exactly as col —
    // precomputed so the emission loop holds no borrow across the
    // scene mutation.
    let pch_values: Vec<i32> = match slots[2].and_then(|value| heap.object(value)) {
        Some(RObject::Real(values)) if !values.is_empty() => {
            values.iter().map(|x| *x as i32).collect()
        }
        Some(RObject::Integer(values)) if !values.is_empty() => values.clone(),
        _ => vec![1],
    };
    let cex = slots[4]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or_else(|| match heap.graphics.query("cex") {
            Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
            _ => 1.0,
        });
    // GNU sizes symbols at half the character width scaled by cex —
    // the raster character cell is the cra cascade answer.
    let cra = match heap.graphics.query("cra") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 2 => v,
        _ => vec![10.8, 14.4],
    };
    // GSymbol uses half the character height as symbol size, then takes
    // RADIUS=.375 for circles: .375 * .5 * 14.4 = 2.70pt at ps=12.
    let radius = (0.375 * 0.5 * cex * cra[1]) as f32;
    for (i, (x, y)) in coords.x.into_iter().zip(coords.y).enumerate() {
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let (dx, dy) = heap.graphics.user_to_device(x, y);
        let color = match slots[3] {
            Some(v) => resolve_rcolor(heap, interner, v, i).unwrap_or(Color::BLACK),
            None => Color::BLACK,
        };
        let pch = pch_values[i % pch_values.len()];
        let path = match pch {
            3 => {
                // plus: two strokes through the center
                let r = radius;
                Path {
                    commands: vec![
                        PathCommand::MoveTo(dx - r, dy),
                        PathCommand::LineTo(dx + r, dy),
                        PathCommand::MoveTo(dx, dy - r),
                        PathCommand::LineTo(dx, dy + r),
                    ],
                    stroke: par_stroke(heap, color),
                    anti_alias: true,
                    ..Default::default()
                }
            }
            16 | 19 => Path::circle(dx, dy, radius).with_fill(color),
            _ => {
                // 1 and the fallback: open circle — transparent fill,
                // stroked rim exactly as GNU's default symbol.
                let mut circle = Path::circle(dx, dy, radius);
                circle.fill = Color {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 0,
                };
                circle.stroke =
                    stroke_with_line_style(heap, color, None, Some("solid".to_string()));
                circle
            }
        };
        heap.graphics.scene_mut().push(DrawOperation::Path(path));
    }
    Ok(ValueId::NIL)
}

// Keep interned strings shared while recycling. Repeated large labels
// must not multiply the input's string storage before scene admission.
enum Labels {
    Interned(Vec<r_core::intern::InternedStr>),
    Strings(Vec<Option<String>>),
    Math(Vec<ValueId>),
}
impl Labels {
    fn new(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Result<Self, RSignal> {
        Ok(match heap.object(value) {
            Some(RObject::String(v)) => Self::Interned(v.clone()),
            Some(RObject::Expression(v)) => Self::Math(v.clone()),
            Some(RObject::Language { .. } | RObject::Symbol { .. }) => Self::Math(vec![value]),
            _ => Self::Strings(crate::axis::label_strings(heap, interner, value)?),
        })
    }
    fn len(&self) -> usize {
        match self {
            Self::Interned(v) => v.len(),
            Self::Strings(v) => v.len(),
            Self::Math(v) => v.len(),
        }
    }
    fn text<'a>(&'a self, interner: &'a SymbolInterner, i: usize) -> Option<&'a str> {
        match self {
            Self::Interned(v) => {
                let text = interner.string_text(v[i % v.len()]);
                (text != "\0NA").then_some(text)
            }
            Self::Strings(v) => v[i % v.len()].as_deref(),
            Self::Math(_) => None,
        }
    }
    fn emit(
        &self,
        heap: &mut Heap,
        interner: &SymbolInterner,
        i: usize,
        position: r_graphics_engine::Point,
        params: r_graphics_engine::PlotParameters,
    ) -> Result<(), RSignal> {
        match self {
            Self::Interned(_) | Self::Strings(_) => {
                if let Some(text) = self.text(interner, i)
                    && !text.is_empty()
                {
                    heap.graphics
                        .scene_mut()
                        .push(r_graphics_engine::DrawOperation::Text {
                            text: text.to_owned(),
                            position,
                            params,
                        });
                }
            }
            Self::Math(v) => {
                let label = plotmath::label(heap, interner, v[i % v.len()])?;
                let layout = label.layout(heap.graphics.scene(), &params);
                layout.draw(heap.graphics.scene_mut(), position, &params);
            }
        }
        Ok(())
    }
}

/// text(x, y, labels) — GNU's C_text adjustment rules: continuous
/// two-dimensional adj, pos/offset placement, multi-line leading, cex/font
/// recycling, and rotated exact-centering corrections.  Horizontal
/// adjustment remains backend-side through PostScript's `t` operator
/// (canHAdj == 2); vertical adjustment is part of the baseline coordinate.
pub fn text_primitive(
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
            "x", "y", "labels", "adj", "pos", "offset", "vfont", "cex", "col", "font",
        ],
    )?;
    draw_text(heap, interner, &slots, &dots)
}

pub fn draw_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    slots: &[Option<ValueId>],
    dots: &[(Option<String>, ValueId)],
) -> EvalResult {
    if slots.len() != 10 {
        return Err(EvalError::TypeError("invalid text arguments").into());
    }
    use r_graphics_engine::{Color, DrawOperation, FontFace, PlotParameters, Point, TextAnchor};
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let ys = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let labels = Labels::new(heap, interner, slots[2].unwrap_or(ValueId::NIL))?;
    let count = xs.len().max(ys.len()).max(labels.len());
    if count == 0 || xs.is_empty() || ys.is_empty() || labels.len() == 0 {
        return Ok(ValueId::NIL);
    }

    let par_real = |name: &str, fallback: f64| match heap.graphics.query(name) {
        Some(r_core::graphics::layout::ParValue::Real(values)) if values.len() == 1 => values[0],
        Some(r_core::graphics::layout::ParValue::Integer(values)) if values.len() == 1 => {
            f64::from(values[0])
        }
        _ => fallback,
    };
    let par_int = |name: &str, fallback: i32| match heap.graphics.query(name) {
        Some(r_core::graphics::layout::ParValue::Integer(values)) if values.len() == 1 => values[0],
        Some(r_core::graphics::layout::ParValue::Real(values)) if values.len() == 1 => {
            values[0] as i32
        }
        _ => fallback,
    };

    // C_text distinguishes a missing/NULL/zero-length adj from an explicit
    // scalar: both vertical missingness and horizontal NA are significant
    // because GEText's exact-centering branch keys on non-finite yc.
    let (xc0, yc0) = match slots[3] {
        None | Some(ValueId::NIL) => (par_real("adj", 0.5), f64::NAN),
        Some(value) => {
            let values = reals_of_value(heap, value)
                .map_err(|_| EvalError::TypeError("invalid 'adj' value"))?;
            if values.is_empty() {
                (par_real("adj", 0.5), f64::NAN)
            } else if values.len() == 1 {
                (values[0], f64::NAN)
            } else {
                (values[0], values[1])
            }
        }
    };

    let pos_values: Vec<i32> = match slots[4] {
        None | Some(ValueId::NIL) => Vec::new(),
        Some(value) => reals_of_value(heap, value)
            .map_err(|_| EvalError::TypeError("invalid 'pos' value"))?
            .into_iter()
            .map(|value| value as i32)
            .collect(),
    };
    if pos_values.iter().any(|value| !(1..=4).contains(value)) {
        return Err(EvalError::TypeError("invalid 'pos' value").into());
    }
    let offset_chars = slots[5]
        .and_then(|value| reals_of_value(heap, value).ok())
        .and_then(|values| values.first().copied())
        .unwrap_or(0.5);
    let cex_values = slots[7]
        .and_then(|value| reals_of_value(heap, value).ok())
        .unwrap_or_default();
    let font_values = slots[9]
        .and_then(|value| reals_of_value(heap, value).ok())
        .unwrap_or_default();
    let cexbase = par_real("cex", 1.0);
    let pointsize = par_real("ps", 12.0);
    let lineheight = par_real("lheight", 1.0);
    let rotation = crate::par::dots_value(dots, "srt")
        .and_then(|value| reals_of_value(heap, value).ok())
        .and_then(|values| values.first().copied())
        .unwrap_or_else(|| par_real("srt", 0.0));
    let par_font = par_int("font", 1);
    let family_request = crate::par::dots_value(dots, "family")
        .and_then(|value| string_operand(heap, interner, value))
        .or_else(|| match heap.graphics.query("family") {
            Some(r_core::graphics::layout::ParValue::String(value)) => Some(value),
            _ => None,
        })
        .unwrap_or_default();
    use r_core::graphics::state::DeviceKind;
    use r_graphics_engine::afm::{
        PostScriptFamily, measure_postscript_text, measure_symbol_text, postscript_vertical_extents,
    };
    let device_family = match &heap.graphics.device_kind {
        DeviceKind::PostScript { family, .. } => *family,
        DeviceKind::Pdf { family, .. } => {
            PostScriptFamily::parse(family).unwrap_or(PostScriptFamily::Helvetica)
        }
        _ => PostScriptFamily::Helvetica,
    };
    let pdf = matches!(heap.graphics.device_kind, DeviceKind::Pdf { .. });
    let cid = matches!(&heap.graphics.device_kind, DeviceKind::Pdf { family, .. } if family == "Japan1")
        && matches!(family_request.as_str(), "" | "Japan1");
    let text_family = if family_request.is_empty() || cid {
        None
    } else {
        let set_text_default_call = |heap: &mut Heap, interner: &mut SymbolInterner| {
            if let Some(RObject::Language { car, .. }) = heap.object(heap.eval.primitive_call)
                && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
                && interner.symbol_name(*name) == "text"
            {
                let call = r_core::eval::rewrite_call_head(
                    heap,
                    interner,
                    heap.eval.primitive_call,
                    "text.default",
                );
                r_core::eval::set_error_call(heap, interner, call);
            }
        };
        let Some(resolved) = PostScriptFamily::parse(&family_request) else {
            set_text_default_call(heap, interner);
            return Err(EvalError::Condition(format!(
                "family '{family_request}' not included in postscript() device"
            ))
            .into());
        };
        if let DeviceKind::PostScript { family_names, .. } = &heap.graphics.device_kind
            && !family_names.contains(&family_request)
        {
            set_text_default_call(heap, interner);
            return Err(EvalError::Condition(format!(
                "family '{family_request}' not included in postscript() device"
            ))
            .into());
        }
        Some(resolved)
    };
    // CHARS conversion happens before ProcessInlinePars and before the
    // per-label cex override.  On the square-pixel portable device one char
    // is cex * 1.2 * pointsize device units in both dimensions.
    let offset = offset_chars * cexbase * 1.2 * pointsize;

    heap.graphics.begin_drawing();
    for i in 0..count {
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        if heap.graphics.scene().overflowed() {
            return Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
        }
        let x = xs[i % xs.len()];
        let y = ys[i % ys.len()];
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let color = match slots[8] {
            Some(v) => resolve_rcolor(heap, interner, v, i).unwrap_or(Color::BLACK),
            None => Color::BLACK,
        };
        let cex = cex_values
            .get(i % cex_values.len().max(1))
            .copied()
            .filter(|value| value.is_finite())
            .map(|value| cexbase * value)
            .unwrap_or(cexbase);
        let font_size = (pointsize * cex) as f32;
        let font_number = font_values
            .get(i % font_values.len().max(1))
            .copied()
            .filter(|value| value.is_finite())
            .map(|value| value as i32)
            .unwrap_or(par_font);
        let font_face = match font_number {
            2 => FontFace::Bold,
            3 => FontFace::Italic,
            4 => FontFace::BoldItalic,
            _ => FontFace::Plain,
        };
        // pos= selects both the offset direction and GNU's two-dimensional
        // justification replacement (yCharOffset is 1/3 on this device).
        let (mut xc_label, mut yc_label) = (xc0, yc0);
        if !pos_values.is_empty() {
            match pos_values[i % pos_values.len()] {
                1 => {
                    xc_label = 0.5;
                    yc_label = 1.0 - (0.5 - 0.3333);
                }
                2 => {
                    xc_label = 1.0;
                    yc_label = 0.3333;
                }
                3 => {
                    xc_label = 0.5;
                    yc_label = 0.0;
                }
                4 => {
                    xc_label = 0.0;
                    yc_label = 0.3333;
                }
                _ => unreachable!(),
            }
        }
        let (mut dx, mut dy) = heap.graphics.user_to_device(x, y);

        // pos= is an inch displacement in GNU before user-coordinate
        // conversion.  Because the portable mapping is linear at 72 points
        // per inch it is equivalent to this device-unit displacement after
        // conversion; y is opposite in the portable y-down scene.
        if !pos_values.is_empty() {
            match pos_values[i % pos_values.len()] {
                1 => dy += offset as f32,
                2 => dx -= offset as f32,
                3 => dy -= offset as f32,
                4 => dx += offset as f32,
                _ => unreachable!(),
            }
        }

        if !dx.is_finite() || !dy.is_finite() {
            continue;
        }
        if matches!(&labels, Labels::Math(_)) {
            labels.emit(
                heap,
                interner,
                i,
                Point { x: dx, y: dy },
                PlotParameters {
                    font_face,
                    font_size,
                    text_color: color,
                    dpi: 72.,
                    text_anchor: TextAnchor::Adjust(xc_label as f32),
                    text_angle: rotation as f32,
                    font_family: text_family,
                },
            )?;
            continue;
        };
        let Some(text) = labels.text(interner, i) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let base_family = text_family.unwrap_or(device_family);
        let metric_family = if font_number == 5 {
            PostScriptFamily::Symbol
        } else {
            base_family
        };
        let rounded_size = (font_size + 0.5).floor();
        let angle = rotation.to_radians();
        let (sin_rot, cos_rot) = angle.sin_cos();
        let lines: Vec<&str> = text.split('\n').collect();
        let line_count = lines.len();
        let line_step = lineheight * cex * 1.2 * pointsize;
        let mut xc_lines = xc_label;
        let mut yc_lines = yc_label;
        if line_count > 1 {
            if !xc_lines.is_finite() {
                xc_lines = 0.5;
            }
            if !yc_lines.is_finite() {
                yc_lines = 0.5;
            }
        }
        for (line_index, line) in lines.into_iter().enumerate() {
            let mut xc = xc_lines;
            let yc = yc_lines;
            let leading = if line_count > 1 {
                ((1.0 - yc) * (line_count - 1) as f64 - line_index as f64) * line_step
            } else {
                0.0
            };
            let mut hadj = 0.0;
            let mut vertical = 0.0;
            // In C NaN != 0, so scalar adj=0 with missing vertical adjacency
            // still enters GEText's exact-vertical-centering branch.
            if xc != 0.0 || yc != 0.0 {
                if !xc.is_finite() {
                    xc = 0.5;
                }
                let (height, yc_used) = if cid && font_number != 5 {
                    // Japan1 design metrics: ascent .880, descent -.120.
                    let em = f64::from(rounded_size);
                    if !yc.is_finite() && line_count == 1 {
                        (em, 0.5)
                    } else {
                        (0.88 * em, if yc.is_finite() { yc } else { 0.3333 })
                    }
                } else if !yc.is_finite() {
                    if line_count == 1 {
                        let (ascent, depth) = postscript_vertical_extents(
                            line,
                            metric_family,
                            font_face,
                            rounded_size,
                        );
                        (f64::from(ascent - depth), 0.5)
                    } else {
                        let metrics = if font_number == 5 {
                            measure_symbol_text(line, rounded_size)
                        } else {
                            measure_postscript_text(
                                line,
                                metric_family,
                                font_face,
                                rounded_size,
                                true,
                            )
                        };
                        (f64::from(metrics.ascent), 0.3333)
                    }
                } else {
                    let metrics = if font_number == 5 {
                        measure_symbol_text(line, rounded_size)
                    } else {
                        measure_postscript_text(line, metric_family, font_face, rounded_size, true)
                    };
                    (f64::from(metrics.ascent), yc)
                };
                vertical = yc_used * height;
                hadj = xc;
            }
            let line_dx = dx as f64 - leading * sin_rot + vertical * sin_rot;
            let line_dy = dy as f64 - leading * cos_rot + vertical * cos_rot;
            if line.is_empty() {
                continue;
            }
            heap.graphics.scene_mut().push(DrawOperation::Text {
                text: line.to_string(),
                position: Point {
                    x: line_dx as f32,
                    y: line_dy as f32,
                },
                params: PlotParameters {
                    font_face,
                    font_size,
                    text_color: color,
                    dpi: 72.0,
                    text_anchor: TextAnchor::Adjust(hadj as f32),
                    text_angle: rotation as f32,
                    font_family: if pdf && font_number == 5 {
                        Some(PostScriptFamily::Symbol)
                    } else {
                        text_family
                    },
                },
            });
        }
    }
    Ok(ValueId::NIL)
}

/// Measure text with the font metrics selected for the active vector device.
///
/// GNU's PostScript/PDF devices use their AFM tables rather than the raster
/// renderer's bundled DejaVu faces.  The portable runtime follows that split:
/// scene rendering still has one deterministic drawing font, while string
/// measurement admits the standard PostScript families through the embedded
/// AFM metrics.
pub fn text_extent(
    heap: &mut Heap,
    interner: &SymbolInterner,
    operands: &[ValueId],
    horizontal: bool,
) -> EvalResult {
    text_extent_with_family(heap, interner, operands, None, horizontal)
}

pub fn text_extent_with_family(
    heap: &mut Heap,
    interner: &SymbolInterner,
    operands: &[ValueId],
    family_override: Option<ValueId>,
    horizontal: bool,
) -> EvalResult {
    use r_core::graphics::layout::ParValue;
    use r_core::graphics::state::DeviceKind;
    use r_graphics_engine::FontFace;
    use r_graphics_engine::afm::{PostScriptFamily, postscript_dimensions};

    let [labels, units, cex, font, vfont, ..] = operands else {
        return Err(EvalError::TypeError("invalid text measurement arguments").into());
    };
    if *labels == ValueId::NIL {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if *vfont != ValueId::NIL {
        return Err(EvalError::TypeError(
            "Hershey font metrics are not supported by the portable device",
        )
        .into());
    }
    let labels = heap
        .object(*labels)
        .ok_or(EvalError::TypeError("invalid text measurement labels"))?;
    let count = match labels {
        RObject::String(text) => text.len(),
        RObject::Expression(values) => values.len(),
        RObject::Language { .. } | RObject::Symbol { .. } => 1,
        _ => return Err(EvalError::TypeError("invalid text measurement labels").into()),
    };
    heap.check_allocation(count, size_of::<f64>())?;
    let first = |value| {
        reals_of_value(heap, value)
            .ok()
            .and_then(|values| values.first().copied())
    };
    let dimension = |name: &str| match heap.graphics.query(name) {
        Some(ParValue::Real(values)) => values.first().copied(),
        Some(ParValue::Integer(values)) => values.first().map(|value| f64::from(*value)),
        _ => None,
    };
    if first(*units) == Some(1.0) && !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let base_cex = dimension("cex").unwrap_or(1.0);
    let cex = if *cex == ValueId::NIL {
        base_cex
    } else {
        let scale = first(*cex)
            .filter(|value| value.is_finite() && *value > 0.0)
            .ok_or(EvalError::TypeError("invalid 'cex' value"))?;
        base_cex * scale
    };
    let pointsize = dimension("ps").unwrap_or(12.0);
    let size = (pointsize * cex + 0.5).floor();
    let font_number = first(*font)
        .filter(|n| n.is_finite())
        .unwrap_or_else(|| dimension("font").unwrap_or(1.0)) as i32;
    if !(1..=5).contains(&font_number) {
        return Err(EvalError::TypeError("unsupported font for portable string metrics").into());
    }
    let face = match font_number {
        2 => FontFace::Bold,
        3 => FontFace::Italic,
        4 => FontFace::BoldItalic,
        _ => FontFace::Plain,
    };
    let requested = family_override
        .filter(|value| *value != ValueId::NIL)
        .and_then(|value| string_operand(heap, interner, value))
        .or_else(|| match heap.graphics.query("family") {
            Some(ParValue::String(text)) => Some(text),
            _ => None,
        })
        .unwrap_or_default();
    // devPS uses the device's default for an empty family. PDF may load
    // another family on demand; PostScript must have declared it at open.
    let (default, use_kerning) = match &heap.graphics.device_kind {
        DeviceKind::Pdf {
            family,
            use_kerning,
            ..
        } => (family.as_str(), *use_kerning),
        DeviceKind::PostScript {
            family_names,
            use_kerning,
            ..
        } => {
            if !requested.is_empty() && requested != "Japan1" && !family_names.contains(&requested)
            {
                return Err(EvalError::Condition(format!(
                    "family '{requested}' not included in postscript() device"
                ))
                .into());
            }
            (
                family_names.first().map_or("Helvetica", String::as_str),
                *use_kerning,
            )
        }
        _ => ("Helvetica", true),
    };
    let name = if requested.is_empty() {
        default
    } else {
        requested.as_str()
    };
    let family = if font_number == 5 {
        Some(PostScriptFamily::Symbol)
    } else if name == "Japan1" {
        None
    } else {
        Some(PostScriptFamily::parse(name).ok_or(EvalError::TypeError(
            "unsupported font family for portable string metrics",
        ))?)
    };
    let axis = usize::from(!horizontal);
    let regions = heap.graphics.layout.regions();
    let unit_scale = match first(*units).map(|units| units as i32) {
        Some(1) => {
            let limits = match heap.graphics.query("usr") {
                Some(ParValue::Real(values)) if values.len() == 4 => {
                    [values[0], values[1], values[2], values[3]]
                }
                _ => [0.0, 1.0, 0.0, 1.0],
            };
            let span = limits[axis * 2 + 1] - limits[axis * 2];
            span.abs() / (regions.plot[axis + 2] - regions.plot[axis])
        }
        Some(2) => 1.0 / (regions.figure[axis + 2] - regions.figure[axis]),
        Some(3) => 1.0 / 72.0,
        _ => return Err(EvalError::TypeError("invalid units").into()),
    };
    let RObject::String(labels) = labels else {
        // Expression metrics must use the same placement and portable glyphs
        // as Labels::emit. Plotmath starts in plain face, with explicit styles
        // scoped inside the expression. Do not record any drawing operations.
        let params = r_graphics_engine::PlotParameters {
            font_size: size as f32,
            dpi: 72.,
            font_family: family,
            ..Default::default()
        };
        let expressions = match labels {
            RObject::Expression(values) => values.as_slice(),
            _ => std::slice::from_ref(&operands[0]),
        };
        let mut measures = Vec::with_capacity(expressions.len());
        for &value in expressions {
            let label = plotmath::label(heap, interner, value)?;
            let layout = label.layout(heap.graphics.scene(), &params);
            let points = if horizontal {
                layout.width
            } else {
                layout.ascent + layout.descent
            };
            measures.push(f64::from(points) * unit_scale);
        }
        return Ok(heap.alloc(RObject::Real(measures)));
    };
    let lineheight = dimension("lheight").unwrap_or(1.0);
    let extra_line = lineheight * pointsize * cex * 1.2;
    let measures = labels
        .iter()
        .map(|&label| {
            let label = interner.utf8_text(label);
            if label == "\0NA" {
                return 0.0;
            }
            let (width, ascent) = if let Some(family) = family {
                postscript_dimensions(&label, family, face, size, use_kerning && font_number != 5)
            } else {
                // PostScriptCIDMetricInfo uses half an em per display column.
                let columns = label
                    .split('\n')
                    .map(r_core::unicode_width::display_width)
                    .max()
                    .unwrap_or(0);
                (size * 0.5 * columns as f64, size * 0.880)
            };
            let points = if horizontal {
                width
            } else {
                let lines = label.bytes().filter(|byte| *byte == b'\n').count() as f64;
                ascent + lines * extra_line
            };
            points * unit_scale
        })
        .collect();
    Ok(heap.alloc(RObject::Real(measures)))
}

/// box() — GNU's plot-region frame exactly: the four plot edges as
/// one closed path in the foreground.
pub fn box_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{Color, DrawOperation, Path};
    let (_slots, _dots) = eval_matched_args_dots(heap, interner, args, caller_env, &["which"])?;
    heap.graphics.begin_drawing();
    let plot = heap.graphics.layout.regions().plot;
    let x = plot[0] as f32;
    let y = plot[1] as f32;
    let w = (plot[2] - plot[0]) as f32;
    let h = (plot[3] - plot[1]) as f32;
    let parstroke_3 = par_stroke(heap, Color::BLACK);
    heap.graphics.scene_mut().push(DrawOperation::Path(Path {
        stroke: parstroke_3,
        anti_alias: true,
        ..Path::rect(x, y, w, h)
    }));
    Ok(ValueId::NIL)
}

/// title() supplies the first six positional arguments of C_title.
pub fn title_primitive(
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
        &["main", "sub", "xlab", "ylab", "line", "outer"],
    )?;
    let result = draw_title(heap, interner, &slots, &dots)?;
    heap.eval.visible = false;
    Ok(result)
}

/// mtext(text, side, line) — margin text exactly as GNU's placement:
/// side 1 bottom, 2 left, 3 top, 4 right, positioned line lines out
/// from the plot edge and centered along it exactly as the adj=0.5
/// default.
pub fn mtext_primitive(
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
            "text", "side", "line", "outer", "at", "adj", "padj", "cex", "col", "font",
        ],
    )?;
    let result = draw_margin_text(heap, interner, &slots, &dots)?;
    heap.eval.visible = false;
    Ok(result)
}

/// arrows(x0, y0, x1, y1, length, angle, code) — GNU's segments plus
/// arrowheads: the head lines rotate +/-angle off the shaft at the
/// endpoints code selects, length in inches scaled at 72dpi exactly
/// as GArrow.
pub fn arrows_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (mut slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x0", "y0", "x1", "y1", "length", "angle", "code", "col", "lty", "lwd",
        ],
    )?;
    if slots[2].is_none() && slots[3].is_none() {
        return Err(EvalError::Condition("one of 'x1' and 'y1' must be given".into()).into());
    }
    slots[2] = slots[2].or(slots[0]);
    slots[3] = slots[3].or(slots[1]);
    draw_arrows(heap, interner, &slots)
}

pub fn draw_arrows(
    heap: &mut Heap,
    interner: &SymbolInterner,
    slots: &[Option<ValueId>],
) -> EvalResult {
    if slots.len() != 10 {
        return Err(EvalError::TypeError("invalid arrow arguments").into());
    }
    use r_graphics_engine::{DrawOperation, PathCommand};
    let reals_at = |index: usize| -> Vec<f64> {
        slots[index]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default()
    };
    let x0s = reals_at(0);
    let y0s = reals_at(1);
    let x1s = reals_at(2);
    let y1s = reals_at(3);
    let n = coordinate_count([x0s.len(), y0s.len(), x1s.len(), y1s.len()])?;
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    let real = |i: usize, default| {
        slots[i]
            .map(|v| crate::par_specify::as_real(heap, interner, v))
            .unwrap_or(default)
    };
    let length = real(4, 0.25);
    if !length.is_finite() || length < 0. {
        return Err(EvalError::TypeError("invalid arrow head length").into());
    }
    let angle = real(5, 30.);
    if !angle.is_finite() {
        return Err(EvalError::TypeError("invalid arrow head angle").into());
    }
    let code = slots[6]
        .map(|v| crate::par_specify::as_integer(heap, interner, v))
        .unwrap_or(2);
    if !(0..=3).contains(&code) {
        return Err(EvalError::TypeError("invalid arrow head specification").into());
    }
    let styles = LineStyles::new(heap, interner, slots[8], slots[9])?;
    heap.graphics.begin_drawing();
    let length = length * 72.;
    let angle = angle.to_radians();
    for i in 0..n {
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        let (x0, y0) = heap
            .graphics
            .user_to_device(x0s[i % x0s.len()], y0s[i % y0s.len()]);
        let (x1, y1) = heap
            .graphics
            .user_to_device(x1s[i % x1s.len()], y1s[i % y1s.len()]);
        if ![x0, y0, x1, y1].into_iter().all(f32::is_finite) {
            continue;
        }
        let col = line_color(heap, interner, slots[7], i);
        if col.a == 0 {
            continue;
        }
        let stroke = styles.stroke(heap, col, i)?;
        if stroke.color.a == 0 {
            continue;
        }
        // GArrow measures both direction and head length in inches.
        // The retained device has square raster units and a downward y axis.
        let mut commands = vec![PathCommand::MoveTo(x0, y0), PathCommand::LineTo(x1, y1)];
        if code != 0 && length != 0. {
            let dx = f64::from(x1) - f64::from(x0);
            let dy = f64::from(y1) - f64::from(y0);
            if dx.hypot(dy) < 0.001 * 72. {
                crate::par_specify::warn(
                    heap,
                    "zero-length arrow is of indeterminate angle and so skipped".into(),
                );
            } else {
                for (bit, x, y, rotation) in
                    [(1, x0, y0, dy.atan2(dx)), (2, x1, y1, (-dy).atan2(-dx))]
                {
                    if code & bit == 0 {
                        continue;
                    }
                    let endpoint = |a: f64| {
                        (
                            (f64::from(x) + length * a.cos()) as f32,
                            (f64::from(y) + length * a.sin()) as f32,
                        )
                    };
                    let (a, b) = endpoint(rotation - angle);
                    let (c, d) = endpoint(rotation + angle);
                    if ![a, b, c, d].into_iter().all(f32::is_finite) {
                        return Err(EvalError::TypeError("invalid arrow head length").into());
                    }
                    commands.extend([
                        PathCommand::MoveTo(a, b),
                        PathCommand::LineTo(x, y),
                        PathCommand::LineTo(c, d),
                    ]);
                }
            }
        }
        heap.graphics
            .scene_mut()
            .push(DrawOperation::Path(r_graphics_engine::Path {
                commands,
                stroke,
                anti_alias: true,
                ..Default::default()
            }));
        if heap.graphics.scene().overflowed() {
            return Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
        }
    }
    Ok(ValueId::NIL)
}

/// segments(x0, y0, x1, y1) — GNU's lockstep-recycled segment paths
/// with per-segment color resolution exactly as lines carries col.
pub fn segments_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{DrawOperation, Path, PathCommand};
    let (mut slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x0", "y0", "x1", "y1", "col", "lty", "lwd"],
    )?;
    if slots[2].is_none() && slots[3].is_none() {
        return Err(EvalError::Condition("one of 'x1' and 'y1' must be given".into()).into());
    }
    slots[2] = slots[2].or(slots[0]);
    slots[3] = slots[3].or(slots[1]);
    let x0 = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let y0 = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let x1 = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let y1 = slots[3]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let n = coordinate_count([x0.len(), y0.len(), x1.len(), y1.len()])?;
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    let styles = LineStyles::new(heap, interner, slots[5], slots[6])?;
    heap.graphics.begin_drawing();
    for i in 0..n {
        let (xa, ya, xb, yb) = (
            x0[i % x0.len()],
            y0[i % y0.len()],
            x1[i % x1.len()],
            y1[i % y1.len()],
        );
        if !(xa.is_finite() && ya.is_finite() && xb.is_finite() && yb.is_finite()) {
            continue;
        }
        let (dx0, dy0) = heap.graphics.user_to_device(xa, ya);
        let (dx1, dy1) = heap.graphics.user_to_device(xb, yb);
        let col = line_color(heap, interner, slots[4], i);
        if col.a == 0 {
            continue;
        }
        let stroke = styles.stroke(heap, col, i)?;
        if stroke.color.a == 0 {
            continue;
        }
        heap.graphics.scene_mut().push(DrawOperation::Path(Path {
            commands: vec![PathCommand::MoveTo(dx0, dy0), PathCommand::LineTo(dx1, dy1)],
            stroke,
            anti_alias: true,
            ..Default::default()
        }));
    }
    Ok(ValueId::NIL)
}

// Dispatch the stats generic on the already evaluated model, including
// user-defined coef methods. A forced promise avoids re-evaluating calls.
fn model_component(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    model: ValueId,
    generic: &str,
) -> EvalResult {
    let symbol = interner.intern_symbol(generic);
    let binding = heap
        .packages
        .package_registry
        .get("stats")
        .and_then(|ns| r_core::env::lookup_in_frame(heap, *ns, symbol))
        .ok_or_else(|| EvalError::Condition(format!("stats::{generic} is unavailable")))?;
    let function = r_core::eval::force_if_promise(heap, interner, binding.value)?;
    let argument = heap.alloc(RObject::Promise {
        expr: model,
        env: ValueId::NIL,
        value: model,
    });
    let args = crate::par::graphics_call_args(heap, interner, &[argument], &[]);
    let call = heap.alloc(RObject::Language {
        car: function,
        cdr: args,
        tag: ValueId::NIL,
    });
    r_core::eval::eval(heap, interner, call, caller_env)
}

fn regression_line(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    model: ValueId,
    classes: &[String],
) -> Result<(f64, f64), RSignal> {
    let coef = model_component(heap, interner, caller_env, model, "coef")?;
    let coefficients = reals_of_value(heap, coef)?;
    if coefficients.len() > 2 {
        crate::par_specify::warn(
            heap,
            format!(
                "only using the first two of {} regression coefficients",
                coefficients.len()
            ),
        );
    }
    // A one-coefficient lm can be either horizontal or through the origin.
    // For other models GNU R infers the latter from the coefficient count.
    let no_intercept = if classes.iter().any(|class| class == "lm") {
        let terms = model_component(heap, interner, caller_env, model, "terms")?;
        r_core::attrib::get_attrib(heap, interner, terms, "intercept")
            .is_some_and(|v| r_core::prim::numeric_vector(heap, v).first() == Some(&0.0))
    } else {
        coefficients.len() == 1
    };
    let first = coefficients.first().copied().unwrap_or(f64::NAN);
    Ok(if no_intercept {
        (0.0, first)
    } else {
        (first, coefficients.get(1).copied().unwrap_or(0.0))
    })
}

/// abline(a, b, h, v) — GNU's reference lines spanning the plot
/// region exactly: intercept/slope pairs, horizontal levels, or
/// vertical positions clipped to the usr window.
pub fn abline_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{DrawOperation, Path, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "a", "b", "h", "v", "reg", "coef", "untf", "col", "lty", "lwd",
        ],
    )?;
    // graphics.c checks the device after evaluating the call but
    // before validating the intercept and slope, even for empty lines.
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let usr = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
        _ => vec![0.0, 1.0, 0.0, 1.0],
    };
    let mut spans: Vec<(f64, f64, f64, f64)> = Vec::new();
    let roots = heap.eval.eval_roots.frame();
    for &value in slots.iter().flatten() {
        roots.protect(value);
    }
    let styles = LineStyles::new(heap, interner, slots[8], slots[9])?;
    let supplied = |index: usize| slots[index].filter(|&v| v != ValueId::NIL);
    let mut a = supplied(0);
    if let Some(reg) = supplied(4) {
        if a.is_some() {
            crate::par_specify::warn(heap, "'a' is overridden by 'reg'".into());
        }
        a = Some(reg);
    }
    let coef = supplied(5);
    if let Some(value) = coef.or(a) {
        let classes = r_core::attrib::get_attrib(heap, interner, value, "class")
            .map(|id| r_core::attrib::string_vec(heap, interner, id))
            .unwrap_or_default();
        let (intercept, slope) = if coef.is_some() {
            if a.is_some() {
                crate::par_specify::warn(heap, "'a' and 'b' are overridden by 'coef'".into());
            }
            let values = reals_of_value(heap, value)?;
            (
                values.first().copied().unwrap_or(f64::NAN),
                values.get(1).copied().unwrap_or(f64::NAN),
            )
        } else if !classes.is_empty() || matches!(heap.object(value), Some(RObject::List(_))) {
            regression_line(heap, interner, caller_env, value, &classes)?
        } else {
            let aa = reals_of_value(heap, value)?;
            if let Some(b) = supplied(1) {
                let bb = reals_of_value(heap, b)?;
                (
                    aa.first().copied().unwrap_or(f64::NAN),
                    bb.first().copied().unwrap_or(f64::NAN),
                )
            } else if let [a, b] = aa.as_slice() {
                (*a, *b)
            } else {
                return Err(EvalError::Condition("invalid a=, b= specification".into()).into());
            }
        };
        if !intercept.is_finite() || !slope.is_finite() {
            return Err(EvalError::Condition("'a' and 'b' must be finite".into()).into());
        }
        spans.push((
            usr[0],
            intercept + slope * usr[0],
            usr[1],
            intercept + slope * usr[1],
        ));
    }
    // Preserve the style index even for non-finite reference lines.
    if let Some(hs) = slots[2].and_then(|v| reals_of_value(heap, v).ok()) {
        spans.extend(hs.into_iter().map(|h| (usr[0], h, usr[1], h)));
    }
    if let Some(vs) = slots[3].and_then(|v| reals_of_value(heap, v).ok()) {
        spans.extend(vs.into_iter().map(|v| (v, usr[2], v, usr[3])));
    }
    // C_abline enters GMode even for empty, non-NULL h or v.
    if [coef.or(a), slots[2], slots[3]]
        .into_iter()
        .flatten()
        .any(|v| v != ValueId::NIL)
    {
        heap.graphics.begin_drawing();
    }
    for (i, (xa, ya, xb, yb)) in spans.iter().enumerate() {
        let (dx0, dy0) = heap.graphics.user_to_device(*xa, *ya);
        let (dx1, dy1) = heap.graphics.user_to_device(*xb, *yb);
        if !(xa.is_finite() && ya.is_finite() && xb.is_finite() && yb.is_finite())
            || styles.width(i).is_some_and(|w| !w.is_finite())
        {
            continue;
        }
        let col = line_color(heap, interner, slots[7], i);
        let stroke = styles.stroke(heap, col, i)?;
        if stroke.color.a == 0 {
            continue;
        }
        heap.graphics.scene_mut().push(DrawOperation::Path(Path {
            commands: vec![PathCommand::MoveTo(dx0, dy0), PathCommand::LineTo(dx1, dy1)],
            stroke,
            anti_alias: true,
            ..Default::default()
        }));
    }
    Ok(ValueId::NIL)
}

/// polygon(x, y) — GNU's closed filled path exactly as rect carries
/// col and border: NA coordinates split the polygon into separate
/// subpaths, each closed.
pub fn polygon_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "y", "col", "border", "lty", "lwd"],
    )?;
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let ys = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let n = xs.len().min(ys.len());
    let styles = LineStyles::new(heap, interner, slots[4], slots[5])?;
    // C_polygon takes lwd through ProcessInlinePars, once for the call.
    let width = styles.width(0);
    if width.is_some_and(|w| !w.is_finite() || w <= 0.0) {
        return Err(EvalError::Condition(
            "invalid value specified for graphical parameter \"lwd\"".into(),
        )
        .into());
    }
    heap.graphics.begin_drawing();
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let mut polygon = 0;
    // Split at NA exactly as lines does, closing each run.
    let mut run: Vec<(f32, f32)> = Vec::new();
    let mut emit_run = |heap: &mut Heap, run: &mut Vec<(f32, f32)>| {
        if run.len() >= 2 {
            let mut commands = vec![PathCommand::MoveTo(run[0].0, run[0].1)];
            for &(x, y) in &run[1..] {
                commands.push(PathCommand::LineTo(x, y));
            }
            commands.push(PathCommand::Close);
            let fill = slots[2]
                .and_then(|v| resolve_rcolor(heap, interner, v, polygon))
                .unwrap_or(TRANSPARENT);
            let border = line_color(heap, interner, slots[3], polygon);
            let stroke = stroke_with_line_style(heap, border, width, styles.line_type(polygon));
            polygon += 1;
            heap.graphics.scene_mut().push(DrawOperation::Path(Path {
                commands,
                fill,
                stroke,
                anti_alias: true,
            }));
        }
        run.clear();
    };
    for i in 0..n {
        let (x, y) = (xs[i], ys[i]);
        if x.is_finite() && y.is_finite() {
            let (dx, dy) = heap.graphics.user_to_device(x, y);
            run.push((dx, dy));
        } else {
            emit_run(heap, &mut run);
        }
    }
    emit_run(heap, &mut run);
    Ok(ValueId::NIL)
}
