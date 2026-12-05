//! Low-level drawing primitives — lines, rectangles, points, text, axes,
//! plot boxes, titles, marginal text, segments, reference lines, polygons,
//! and arrows. This is the Rust primitive counterpart of GNU R's `plot.c`
//! and `engine.c` drawing machinery.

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
) -> Result<PlotCoordinates, RSignal> {
    let x = x.ok_or(EvalError::Condition(
        "argument \"x\" is missing, with no default".into(),
    ))?;
    let y = y.unwrap_or(ValueId::NIL);
    // plot() forwards normalized doubles to its glyph primitives.
    if labels.is_none()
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
    let args =
        crate::par::graphics_call_args(heap, interner, &[x, y, xlab, ylab], &[("setLab", set_lab)]);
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
    use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
    if !heap.graphics.frame_started() {
        return Err(RSignal::Error(EvalError::Condition(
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
    let coords = plot_coordinates(heap, interner, caller_env, slots[0], slots[1], None)?;
    if coords.x.is_empty() {
        return Ok(ValueId::NIL);
    }
    let color = match slots[2] {
        Some(v) => resolve_rcolor(heap, interner, v, 0).unwrap_or(Color::BLACK),
        None => Color::BLACK,
    };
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
        let lwd = slots[4].and_then(|v| first_numeric(heap, v));
        let lty = slots[3].and_then(|v| lty_of_value(heap, interner, v));
        let path = Path {
            commands,
            stroke: stroke_with_line_style(heap, color, lwd, lty),
            anti_alias: true,
            ..Default::default()
        };
        heap.graphics.scene_mut().push(DrawOperation::Path(path));
    }
    Ok(ValueId::NIL)
}

/// Resolve one R color exactly as GNU's portable reach: palette
/// indices (1-based), the common names, hex literals, transparent.
/// NA and unknown colors yield None exactly as col2rgb's NA.
fn first_numeric(heap: &Heap, value: ValueId) -> Option<f64> {
    reals_of_value(heap, value).ok()?.first().copied()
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

/// Read a call-specific lty exactly as GNU's numeric/string surface:
/// numbers select the six standard types, strings carry the type names
/// (with numeric strings accepted for the same small lattice).
fn lty_of_value(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    if let Some(RObject::String(values)) = heap.object(value)
        && let Some(first) = values.first()
    {
        let text = interner.string_text(*first).to_string();
        return Some(match text.as_str() {
            "0" => "blank".to_string(),
            "1" => "solid".to_string(),
            "2" => "dashed".to_string(),
            "3" => "dotted".to_string(),
            "4" => "dotdash".to_string(),
            "5" => "longdash".to_string(),
            "6" => "twodash".to_string(),
            _ => text,
        });
    }
    first_numeric(heap, value).map(|v| canonical_lty(v as i32).to_string())
}

/// Build a stroke with optional call-specific lwd/lty overriding the par
/// cascade. The engine's Stroke is the render-state path for both width
/// and dash pattern, so these are genuine rendering parameters rather
/// than tolerated placeholders.
fn stroke_with_line_style(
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
    let width = (lwd.max(0.0)) as f32;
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
        "blank" => None,
        _ => None,
    };
    let color = if lty_name == "blank" {
        TRANSPARENT
    } else {
        color
    };
    let mut stroke = Stroke::new(width.max(0.5), color);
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
        return Err(RSignal::Error(EvalError::Condition(
            "plot.new has not been called yet".to_string(),
        )));
    }
    use r_graphics_engine::{Color, DrawOperation, Path};
    // Positional order covers GNU's first four exactly; col/border are
    // effectively always named in practice — the density/angle/lty
    // slots of GNU's full signature remain unwired. GNU's lazy lattice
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
    if xl.is_empty() || yb.is_empty() || xr.is_empty() || yt.is_empty() {
        return Ok(ValueId::NIL);
    }
    let count = xl.len().max(yb.len()).max(xr.len()).max(yt.len());
    let lwd = slots[7].and_then(|v| first_numeric(heap, v));
    let lty = slots[6].and_then(|v| lty_of_value(heap, interner, v));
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
            stroke: stroke_with_line_style(heap, border, lwd, lty.clone()),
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
    let coords = plot_coordinates(heap, interner, caller_env, slots[0], slots[1], None)?;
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

/// text(x, y, labels) — GNU's C_text adjustment lattice: continuous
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
    use r_graphics_engine::{Color, DrawOperation, FontFace, PlotParameters, Point, TextAnchor};
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x", "y", "labels", "adj", "pos", "offset", "vfont", "cex", "col", "font",
        ],
    )?;
    let xs = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let ys = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    let labels: Vec<String> = match slots[2].and_then(|v| match heap.object(v) {
        Some(RObject::String(values)) => Some(
            values
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect(),
        ),
        _ => None,
    }) {
        Some(values) => values,
        None => return Ok(ValueId::NIL),
    };
    let count = xs.len().max(ys.len()).max(labels.len());
    if count == 0 || xs.is_empty() || ys.is_empty() || labels.is_empty() {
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
    let rotation = crate::par::dots_value(&dots, "srt")
        .and_then(|value| reals_of_value(heap, value).ok())
        .and_then(|values| values.first().copied())
        .unwrap_or_else(|| par_real("srt", 0.0));
    let par_font = par_int("font", 1);
    let family_request = crate::par::dots_value(&dots, "family")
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
    let (device_family, admitted_fonts): (PostScriptFamily, Vec<PostScriptFamily>) =
        match &heap.graphics.device_kind {
            DeviceKind::PostScript { family, fonts, .. } => (*family, fonts.clone()),
            _ => (PostScriptFamily::Helvetica, Vec::new()),
        };
    let text_family = if family_request.is_empty() {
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
        let admitted = resolved == device_family || admitted_fonts.contains(&resolved);
        if matches!(heap.graphics.device_kind, DeviceKind::PostScript { .. }) && !admitted {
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

    for i in 0..count {
        let x = xs[i % xs.len()];
        let y = ys[i % ys.len()];
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let text = labels[i % labels.len()].clone();
        if text.is_empty() {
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
                let (height, yc_used) = if !yc.is_finite() {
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
                    font_family: text_family,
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
    use r_graphics_engine::FontFace;
    use r_graphics_engine::afm::{PostScriptFamily, measure_postscript_text, measure_symbol_text};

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
    let Some(RObject::String(labels)) = heap.object(*labels) else {
        return Err(EvalError::TypeError("invalid text measurement labels").into());
    };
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
    let cex = first(*cex)
        .filter(|value| value.is_finite() && *value > 0.0)
        .or_else(|| dimension("cex"))
        .unwrap_or(1.0);
    let pointsize = dimension("ps").unwrap_or(12.0);
    let size = (pointsize * cex) as f32;
    let font_number = first(*font).unwrap_or_else(|| dimension("font").unwrap_or(1.0)) as i32;
    if !(1..=5).contains(&font_number) {
        return Err(EvalError::TypeError("unsupported font for portable string metrics").into());
    }
    let face = match font_number {
        2 => FontFace::Bold,
        3 => FontFace::Italic,
        4 => FontFace::BoldItalic,
        _ => FontFace::Plain,
    };
    let family_name = family_override
        .filter(|value| *value != ValueId::NIL)
        .and_then(|value| string_operand(heap, interner, value))
        .or_else(|| match heap.graphics.query("family") {
            Some(ParValue::String(text)) => Some(text),
            _ => None,
        })
        .unwrap_or_else(|| "Helvetica".to_string());
    let family = if font_number == 5 {
        PostScriptFamily::Symbol
    } else {
        let normalized = if family_name.is_empty() {
            "Helvetica"
        } else {
            family_name.as_str()
        };
        PostScriptFamily::parse(normalized).ok_or(EvalError::TypeError(
            "unsupported font family for portable string metrics",
        ))?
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
    let lineheight = dimension("lheight").unwrap_or(1.0);
    let extra_line = lineheight * pointsize * cex * 1.2;
    let measures = labels
        .iter()
        .map(|&label| {
            let label = interner.utf8_text(label);
            if label.is_empty() || label == " NA" {
                return 0.0;
            }
            let metrics = if font_number == 5 {
                measure_symbol_text(&label, size)
            } else {
                measure_postscript_text(&label, family, face, size, true)
            };
            let points = if horizontal {
                f64::from(metrics.width)
            } else {
                let lines = label.bytes().filter(|byte| *byte == b'\n').count() as f64;
                f64::from(metrics.ascent) + lines * extra_line
            };
            points * unit_scale
        })
        .collect();
    Ok(heap.alloc(RObject::Real(measures)))
}

/// Format one tick label exactly as GNU's plain numeric reach: integral
/// values print without the fraction, others trim trailing zeros.
pub fn axis_label(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        // GNU labels ticks with the printer's significant-digit logic —
        // fp noise in computed positions collapses exactly as 2.5 does,
        // never shortest-roundtrip noise.
        r_core::print::format_real(value)
    }
}

/// axis(side, at, labels) — GNU's axis composition: pretty-computed
/// tick positions when absent, the axis line along the plot edge,
/// tick marks perpendicular at tcl lines (negative outward exactly
/// as GNU's default), and labels beyond the tick ends. Side 1 bottom,
/// 2 left, 3 top, 4 right exactly as GAxis.
pub fn axis_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{
        Color, DrawOperation, Path, PathCommand, PlotParameters, Point, TextAnchor,
    };
    let (slots, _dots) =
        eval_matched_args_dots(heap, interner, args, caller_env, &["side", "at", "labels"])?;
    let side = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0) as i32;
    if !(1..=4).contains(&side) {
        return Err(RSignal::Error(EvalError::Condition(
            "invalid axis number".to_string(),
        )));
    }
    let horizontal = side == 1 || side == 3;
    // Tick positions: explicit at= or pretty over the usr range exactly
    // as axp computation feeds GAxis.
    let usr = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
        _ => vec![0.0, 1.0, 0.0, 1.0],
    };
    let at: Vec<f64> = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(values) if !values.is_empty() => values,
        _ => {
            let (lo, hi) = if horizontal {
                (usr[0], usr[1])
            } else {
                (usr[2], usr[3])
            };
            let result = r_core::graphics::pretty::r_pretty(
                lo,
                hi,
                5,
                5_i32.div_euclid(3),
                0.75,
                1.5,
                0.5 + 1.5 * 1.5,
                2f64.powi(-20),
                0,
            );
            let (start, end, ndiv) = (result.lo, result.up, result.ndiv.max(1));
            (0..=ndiv as usize)
                .map(|i| {
                    if i == 0 {
                        start
                    } else if i == ndiv as usize {
                        end
                    } else {
                        let t = i as f64 / ndiv as f64;
                        start * (1.0 - t) + end * t
                    }
                })
                .collect()
        }
    };
    // GAxis clips ticks to the usr window exactly — the 4% extension
    // means pretty positions can fall outside and never draw.
    let (win_lo, win_hi) = if horizontal {
        (usr[0].min(usr[1]), usr[0].max(usr[1]))
    } else {
        (usr[2].min(usr[3]), usr[2].max(usr[3]))
    };
    let at: Vec<f64> = at
        .into_iter()
        .filter(|v| *v >= win_lo && *v <= win_hi)
        .collect();
    if at.is_empty() {
        return Ok(ValueId::NIL);
    }
    // GNU's GAxis records tick coverage into xaxp/yaxp exactly — grid
    // and axTicks reconstruct positions from first/last/count-1.
    heap.graphics
        .set_axp(horizontal, [at[0], at[at.len() - 1], (at.len() - 1) as f64]);
    let _plot = heap.graphics.layout.regions().plot;
    // One margin line in raster units exactly as the 0.2in portable
    // contract; tcl -0.5 is GNU's outward default.
    let line = 14.4f32;
    let tcl = -0.5f32;
    let tick_len = tcl.abs() * line;
    // The axis edge in y-down raster and the outward direction.
    let mut commands = Vec::new();
    let mut label_positions = Vec::new();
    for value in &at {
        if horizontal {
            let u = *value;
            let v = if side == 1 { usr[2] } else { usr[3] };
            let (dx, dy) = heap.graphics.user_to_device(u, v);
            commands.push(PathCommand::MoveTo(dx, dy));
            // y-down: bottom outward is positive raster y, top negative.
            let outward = if side == 1 { tick_len } else { -tick_len };
            commands.push(PathCommand::LineTo(dx, dy + outward));
            label_positions.push((dx, dy + outward + 0.5 * line, TextAnchor::Middle, *value));
        } else {
            let u = if side == 2 { usr[0] } else { usr[1] };
            let (dx, dy) = heap.graphics.user_to_device(u, *value);
            commands.push(PathCommand::MoveTo(dx, dy));
            let outward = if side == 2 { -tick_len } else { tick_len };
            commands.push(PathCommand::LineTo(dx + outward, dy));
            label_positions.push((dx + outward - 0.35 * line, dy, TextAnchor::End, *value));
        }
    }
    // The axis line itself spans the plot edge exactly as GAxis draws.
    let (ax0, ay0, ax1, ay1) = if horizontal {
        let v = if side == 1 { usr[2] } else { usr[3] };
        let (x0, y0) = heap.graphics.user_to_device(usr[0], v);
        let (x1, y1) = heap.graphics.user_to_device(usr[1], v);
        (x0, y0, x1, y1)
    } else {
        let u = if side == 2 { usr[0] } else { usr[1] };
        let (x0, y0) = heap.graphics.user_to_device(u, usr[2]);
        let (x1, y1) = heap.graphics.user_to_device(u, usr[3]);
        (x0, y0, x1, y1)
    };
    let mut line_commands = vec![PathCommand::MoveTo(ax0, ay0), PathCommand::LineTo(ax1, ay1)];
    line_commands.extend(commands);
    let parstroke_4 = par_stroke(heap, Color::BLACK);
    heap.graphics.scene_mut().push(DrawOperation::Path(Path {
        commands: line_commands,
        stroke: parstroke_4,
        anti_alias: true,
        ..Default::default()
    }));
    let cex = match heap.graphics.query("cex") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
        _ => 1.0,
    };
    for (x, y, anchor, value) in label_positions {
        heap.graphics.scene_mut().push(DrawOperation::Text {
            text: axis_label(value),
            position: Point { x, y },
            params: PlotParameters {
                font_size: (12.0 * cex) as f32,
                text_color: Color::BLACK,
                dpi: 72.0,
                text_anchor: anchor,
                ..Default::default()
            },
        });
    }
    Ok(ValueId::NIL)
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

/// title(main, sub, xlab, ylab) — GNU's margin text exactly as far as
/// the core reach: axis titles center along their edge at the margin
/// line, the main title centers over the plot in the top margin.
pub fn title_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::{Color, DrawOperation, PlotParameters, Point, TextAnchor};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["main", "sub", "xlab", "ylab"],
    )?;
    // Extract every label upfront exactly as the other primitives
    // precompute — the emission loop holds no borrow across scene
    // mutation.
    let texts: Vec<Option<String>> = (0..4)
        .map(|slot| {
            slots[slot].and_then(|v| match heap.object(v) {
                Some(RObject::String(values)) => {
                    values.first().map(|s| interner.string_text(*s).to_string())
                }
                _ => None,
            })
        })
        .collect();
    let text_of = |slot: usize| -> Option<String> { texts[slot].clone() };
    let plot = heap.graphics.layout.regions().plot;
    let center_x = (plot[0] + plot[2]) as f32 / 2.0;
    let center_y = (plot[1] + plot[3]) as f32 / 2.0;
    let line = 14.4f32;
    let cex = match heap.graphics.query("cex") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
        _ => 1.0,
    };
    let font = (12.0 * cex) as f32;
    let emit = |heap: &mut Heap, text: String, x: f32, y: f32, angle: f32| {
        heap.graphics.scene_mut().push(DrawOperation::Text {
            text,
            position: Point { x, y },
            params: PlotParameters {
                font_size: font,
                text_color: Color::BLACK,
                dpi: 72.0,
                text_anchor: TextAnchor::Middle,
                text_angle: angle,
                ..Default::default()
            },
        });
    };
    // xlab centers below the bottom margin at two lines out exactly
    // as mgp's axis-title line approximates; ylab mirrors beside the
    // left margin; main sits in the top margin.
    if let Some(xlab) = text_of(2)
        && !xlab.is_empty()
    {
        emit(heap, xlab, center_x, plot[3] as f32 + 2.5 * line, 0.0);
    }
    if let Some(ylab) = text_of(3)
        && !ylab.is_empty()
    {
        emit(heap, ylab, plot[0] as f32 - 2.5 * line, center_y, 90.0);
    }
    if let Some(main) = text_of(0)
        && !main.is_empty()
    {
        emit(heap, main, center_x, plot[1] as f32 - 1.0 * line, 0.0);
    }
    if let Some(sub) = text_of(1)
        && !sub.is_empty()
    {
        emit(heap, sub, center_x, plot[3] as f32 + 3.5 * line, 0.0);
    }
    Ok(ValueId::NIL)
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
    use r_graphics_engine::{Color, DrawOperation, PlotParameters, Point, TextAnchor};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "text", "side", "line", "at", "adj", "padj", "cex", "col", "font",
        ],
    )?;
    let text = slots[0].and_then(|v| match heap.object(v) {
        Some(RObject::String(values)) => {
            values.first().map(|s| interner.string_text(*s).to_string())
        }
        _ => None,
    });
    let text = match text {
        Some(t) if !t.is_empty() => t,
        _ => {
            heap.eval.visible = false;
            return Ok(ValueId::NIL);
        }
    };
    let side = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(3.0) as i32;
    let line = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as f32;
    let cex = slots[6]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let base_cex = match heap.graphics.query("cex") {
        Some(r_core::graphics::layout::ParValue::Real(v)) if v.len() == 1 => v[0],
        _ => 1.0,
    };
    let font = (12.0 * base_cex * cex) as f32;
    let col = slots[7].and_then(|v| resolve_rcolor(heap, interner, v, 0));
    let line_height = 14.4f32;
    let plot = heap.graphics.layout.regions().plot;
    let center_x = (plot[0] + plot[2]) as f32 / 2.0;
    let center_y = (plot[1] + plot[3]) as f32 / 2.0;
    // Each side anchors its line outward from the plot edge exactly as
    // GNU's margin-line addressing — line 0 butting the edge.
    let (x, y) = match side {
        1 => (center_x, plot[3] as f32 + (line + 0.8) * line_height),
        2 => (plot[0] as f32 - (line + 0.8) * line_height, center_y),
        4 => (plot[2] as f32 + (line + 0.8) * line_height, center_y),
        _ => (center_x, plot[1] as f32 - (line + 0.4) * line_height),
    };
    let color = col.unwrap_or(Color::BLACK);
    heap.graphics.scene_mut().push(DrawOperation::Text {
        text,
        position: Point { x, y },
        params: PlotParameters {
            font_size: font,
            text_color: color,
            dpi: 72.0,
            text_anchor: TextAnchor::Middle,
            ..Default::default()
        },
    });
    heap.eval.visible = false;
    Ok(ValueId::NIL)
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
    use r_graphics_engine::{DrawOperation, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x0", "y0", "x1", "y1", "length", "angle", "code", "col", "lty", "lwd",
        ],
    )?;
    let reals_at = |index: usize| -> Vec<f64> {
        slots[index]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default()
    };
    let x0s = reals_at(0);
    let y0s = reals_at(1);
    let x1s = reals_at(2);
    let y1s = reals_at(3);
    let n = x0s.len().max(y0s.len()).max(x1s.len()).max(y1s.len());
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    let length_in = reals_at(4).first().copied().unwrap_or(0.25);
    let angle_deg = reals_at(5).first().copied().unwrap_or(30.0);
    let code = reals_at(6).first().copied().unwrap_or(2.0) as i32;
    // Precompute geometry before emission exactly as the other
    // primitives — no borrows across scene mutation.
    let mut segments: Vec<(f64, f64, f64, f64)> = Vec::new();
    let head_len = length_in * 72.0;
    let half_angle = angle_deg.to_radians();
    for i in 0..n {
        let x0 = x0s[i % x0s.len().max(1)];
        let y0 = y0s[i % y0s.len().max(1)];
        let x1 = x1s[i % x1s.len().max(1)];
        let y1 = y1s[i % y1s.len().max(1)];
        segments.push((x0, y0, x1, y1));
        // Head geometry in user space approximates GNU's device-space
        // rotation — the shaft angle plus/minus the head angle.
        let shaft = (y1 - y0).atan2(x1 - x0);
        if code == 2 || code == 3 {
            for sign in [1.0f64, -1.0] {
                let a = shaft + std::f64::consts::PI + sign * half_angle;
                segments.push((x1, y1, x1 + head_len * a.cos(), y1 + head_len * a.sin()));
            }
        }
        if code == 1 || code == 3 {
            for sign in [1.0f64, -1.0] {
                let a = shaft + sign * half_angle;
                segments.push((x0, y0, x0 + head_len * a.cos(), y0 + head_len * a.sin()));
            }
        }
    }
    use r_graphics_engine::{Color, Path};
    let lwd = slots[9].and_then(|v| first_numeric(heap, v));
    let lty = slots[8].and_then(|v| lty_of_value(heap, interner, v));
    for (x0, y0, x1, y1) in segments {
        let col = slots[7]
            .and_then(|v| resolve_rcolor(heap, interner, v, 0))
            .unwrap_or(Color::BLACK);
        let stroke = stroke_with_line_style(heap, col, lwd, lty.clone());
        let (dx0, dy0) = heap.graphics.user_to_device(x0, y0);
        let (dx1, dy1) = heap.graphics.user_to_device(x1, y1);
        heap.graphics.scene_mut().push(DrawOperation::Path(Path {
            commands: vec![PathCommand::MoveTo(dx0, dy0), PathCommand::LineTo(dx1, dy1)],
            stroke,
            anti_alias: true,
            ..Default::default()
        }));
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
    use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x0", "y0", "x1", "y1", "col", "lty", "lwd"],
    )?;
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
    let n = x0.len().max(y0.len()).max(x1.len()).max(y1.len());
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    let lwd = slots[6].and_then(|v| first_numeric(heap, v));
    let lty = slots[5].and_then(|v| lty_of_value(heap, interner, v));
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
        let col = slots[4]
            .and_then(|v| resolve_rcolor(heap, interner, v, i))
            .unwrap_or(Color::BLACK);
        let stroke = stroke_with_line_style(heap, col, lwd, lty.clone());
        heap.graphics.scene_mut().push(DrawOperation::Path(Path {
            commands: vec![PathCommand::MoveTo(dx0, dy0), PathCommand::LineTo(dx1, dy1)],
            stroke,
            anti_alias: true,
            ..Default::default()
        }));
    }
    Ok(ValueId::NIL)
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
    use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
    let (slots, _dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["a", "b", "h", "v", "col", "lty", "lwd"],
    )?;
    let usr = match heap.graphics.query("usr") {
        Some(r_core::graphics::layout::ParValue::Real(u)) if u.len() == 4 => u,
        _ => vec![0.0, 1.0, 0.0, 1.0],
    };
    let mut spans: Vec<(f64, f64, f64, f64)> = Vec::new();
    // Horizontal levels span the x window exactly as h.
    if let Some(hs) = slots[2].and_then(|v| reals_of_value(heap, v).ok()) {
        for h in hs {
            if h.is_finite() {
                spans.push((usr[0], h, usr[1], h));
            }
        }
    }
    if let Some(vs) = slots[3].and_then(|v| reals_of_value(heap, v).ok()) {
        for v in vs {
            if v.is_finite() {
                spans.push((v, usr[2], v, usr[3]));
            }
        }
    }
    if let Some(aa) = slots[0].and_then(|v| reals_of_value(heap, v).ok()) {
        let bb = slots[1]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_else(|| vec![1.0]);
        for i in 0..aa.len() {
            let a = aa[i];
            let b = bb[i % bb.len()];
            if !(a.is_finite() && b.is_finite()) {
                continue;
            }
            // Evaluate at the window edges exactly as the line clips.
            let y0 = a + b * usr[0];
            let y1 = a + b * usr[1];
            spans.push((usr[0], y0, usr[1], y1));
        }
    }
    let lwd = slots[6].and_then(|v| first_numeric(heap, v));
    let lty = slots[5].and_then(|v| lty_of_value(heap, interner, v));
    for (i, (xa, ya, xb, yb)) in spans.iter().enumerate() {
        let (dx0, dy0) = heap.graphics.user_to_device(*xa, *ya);
        let (dx1, dy1) = heap.graphics.user_to_device(*xb, *yb);
        let col = slots[4]
            .and_then(|v| resolve_rcolor(heap, interner, v, i))
            .unwrap_or(Color::BLACK);
        let stroke = stroke_with_line_style(heap, col, lwd, lty.clone());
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
    if n == 0 {
        return Ok(ValueId::NIL);
    }
    const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let fill = slots[2]
        .and_then(|v| resolve_rcolor(heap, interner, v, 0))
        .unwrap_or(TRANSPARENT);
    let border = match slots[3] {
        Some(v) => resolve_rcolor(heap, interner, v, 0).unwrap_or(TRANSPARENT),
        None => Color::BLACK,
    };
    let lwd = slots[5].and_then(|v| first_numeric(heap, v));
    let lty = slots[4].and_then(|v| lty_of_value(heap, interner, v));
    // Split at NA exactly as lines does, closing each run.
    let mut run: Vec<(f32, f32)> = Vec::new();
    let emit_run = |heap: &mut Heap, run: &mut Vec<(f32, f32)>| {
        if run.len() >= 2 {
            let mut commands = vec![PathCommand::MoveTo(run[0].0, run[0].1)];
            for &(x, y) in &run[1..] {
                commands.push(PathCommand::LineTo(x, y));
            }
            commands.push(PathCommand::Close);
            let stroke = stroke_with_line_style(heap, border, lwd, lty.clone());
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
