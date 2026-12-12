//! graphics/src/plot.c C_mtext and graphics.c GMtext on the retained device.
use super::*;
use crate::axis::{color_of_name, compute_padj, font_face, par_int, par_real, par_text};
use r_graphics_engine::{DrawOperation, PlotParameters, Point, TextAnchor};

pub fn draw_margin_text(
    heap: &mut Heap,
    interner: &SymbolInterner,
    slots: &[Option<ValueId>],
    dots: &[(Option<String>, ValueId)],
) -> EvalResult {
    let [text, side, line, outer, at, adj, padj, cex, col, font] = slots else {
        return Err(EvalError::TypeError("invalid margin arguments").into());
    };
    let label = text.unwrap_or(ValueId::NIL);
    let labels = Labels::new(heap, interner, label)?;
    let mut n = labels.len();
    if n == 0 {
        return Err(EvalError::TypeError("zero-length 'text' specified").into());
    }
    let mut numbers =
        |id: Option<ValueId>, name: &str, default: f64| -> Result<Vec<f64>, RSignal> {
            let Some(id) = id else {
                return Ok(vec![default]);
            };
            let v = match heap.object(id) {
                Some(RObject::String(vals)) => {
                    let mut warn = false;
                    let values = vals
                        .iter()
                        .map(|&s| {
                            let t = interner.string_text(s).trim();
                            t.parse::<f64>().unwrap_or_else(|_| {
                                warn |= !matches!(t, "" | "\0NA");
                                f64::NAN
                            })
                        })
                        .collect();
                    if warn {
                        crate::par_specify::warn(heap, "NAs introduced by coercion".into());
                    }
                    values
                }
                _ if id == ValueId::NIL => Vec::new(),
                _ => reals_of_value(heap, id)?,
            };
            if v.is_empty() {
                if matches!(name, "cex" | "font") {
                    return Ok(vec![default]);
                }
                return Err(EvalError::Condition(format!("zero-length '{name}' specified")).into());
            }
            n = n.max(v.len());
            Ok(v)
        };
    let side = numbers(*side, "side", 3.)?;
    let line = numbers(*line, "line", 0.)?;
    let outer = numbers(*outer, "outer", 0.)?;
    let at = numbers(*at, "at", f64::NAN)?;
    let adj = numbers(*adj, "adj", f64::NAN)?;
    let padj = numbers(*padj, "padj", f64::NAN)?;
    let cex = numbers(*cex, "cex", f64::NAN)?;
    let font = numbers(*font, "font", f64::NAN)?;
    n = n.max(
        col.and_then(|id| r_core::prim::vector_length(heap, id))
            .unwrap_or(0),
    );
    let las = crate::par::dots_value(dots, "las")
        .map(|id| crate::par_specify::as_integer(heap, interner, id))
        .unwrap_or_else(|| par_int(heap, "las", 0));
    if !(0..=3).contains(&las) {
        return Err(EvalError::TypeError(
            "invalid value specified for graphical parameter \"las\"",
        )
        .into());
    }
    let ps = par_real(heap, "ps", 12.);
    let mex = par_real(heap, "mex", 1.);
    let line_height = ps * 1.2 * mex;
    let bias = par_real(heap, "ylbias", 0.2);
    let base_cex = par_real(heap, "cex", 1.);
    let default_font = par_int(heap, "font", 1);
    let default_col = color_of_name(&par_text(heap, "col", "black"));
    let regions = heap.graphics.layout.regions();
    let previous = heap
        .graphics
        .scene()
        .operations()
        .iter()
        .rev()
        .find_map(|op| match op {
            DrawOperation::Clip(rect) => Some(*rect),
            DrawOperation::Clear(_) => Some(None),
            _ => None,
        })
        .flatten();
    for i in 0..n {
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        let get = |v: &[f64]| v[i % v.len()];
        let side = get(&side) as i32;
        let is_outer = get(&outer).is_finite() && get(&outer) != 0.;
        if !is_outer {
            heap.graphics.begin_drawing();
        }
        if !(1..=4).contains(&side) || !get(&line).is_finite() {
            continue;
        }
        let horizontal = matches!(side, 1 | 3);
        let vertical = if horizontal {
            matches!(las, 2 | 3)
        } else {
            matches!(las, 0 | 3)
        };
        let parallel = horizontal != vertical;
        let adj = if get(&adj).is_finite() {
            get(&adj)
        } else if parallel {
            0.5
        } else if side <= 2 {
            1.
        } else {
            0.
        };
        let padj = compute_padj(get(&padj), side, las);
        let rect = if is_outer {
            regions.inner
        } else {
            regions.plot
        };
        let [l, t, r, b] = rect;
        let a = get(&at);
        let along = if a.is_finite() && !is_outer {
            let mut value = [a];
            let log = heap
                .graphics
                .logical_override(if horizontal { "xlog" } else { "ylog" });
            heap.graphics
                .layout
                .convert_locations(&mut value, 13, 1, horizontal, log, true)
                .map_err(EvalError::Condition)?;
            value[0]
        } else {
            let fraction = if a.is_finite() {
                a
            } else if parallel {
                adj
            } else {
                0.5
            };
            if horizontal {
                l + fraction * (r - l)
            } else {
                b - fraction * (b - t)
            }
        };
        let shift = if !parallel {
            0.
        } else if matches!(side, 1 | 4) {
            1. - bias
        } else {
            bias
        };
        let distance = (get(&line) + shift / mex) * line_height;
        let (x, y) = match side {
            1 => (along, b + distance),
            2 => (l - distance, along),
            3 => (along, t - distance),
            _ => (r + distance, along),
        };
        let scale = get(&cex);
        let size = (ps
            * if scale.is_finite() && scale > 0. {
                scale
            } else {
                base_cex
            }) as f32;
        if !size.is_finite() || !(x as f32).is_finite() || !(y as f32).is_finite() {
            continue;
        }
        let face = font_face(if get(&font).is_finite() {
            get(&font) as i32
        } else {
            default_font
        });
        let params = PlotParameters {
            font_face: face,
            font_size: size,
            text_color: col
                .and_then(|id| resolve_rcolor(heap, interner, id, i))
                .unwrap_or(default_col),
            text_anchor: TextAnchor::Adjust(adj as f32),
            text_angle: if vertical { 90. } else { 0. },
            dpi: 72.,
            ..Default::default()
        };
        let mut position = Point {
            x: x as f32,
            y: y as f32,
        };
        if let Some(s) = labels.text(interner, i) {
            let shift = padj as f32
                * r_graphics_engine::default_font_book()
                    .measure_text(s, size, face)
                    .ascent;
            if vertical {
                position.x += shift;
            } else {
                position.y += shift;
            }
        }
        let clip = if is_outer {
            None
        } else {
            Some(regions.figure.map(|v| v as f32))
        };
        if clip != previous {
            heap.graphics.scene_mut().push(DrawOperation::Clip(clip));
        }
        let result = labels.emit(heap, interner, i, position, params);
        if clip != previous {
            heap.graphics
                .scene_mut()
                .push(DrawOperation::Clip(previous));
        }
        result?;
        if heap.graphics.scene().overflowed() {
            return Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
        }
    }
    Ok(ValueId::NIL)
}
