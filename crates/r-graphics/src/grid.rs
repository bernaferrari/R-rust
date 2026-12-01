//! Grid's root viewport covers the whole device. Locations use its bottom-left
//! origin and bypass the base graphics plot region and margins.
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, raw_args, reals_of_value, string_operand};
use r_graphics_engine::{
    DrawOperation, FontFace, Path, PlotParameters, Point, Stroke, default_font_book,
};

use crate::drawing::resolve_rcolor;

struct UnitVector(Vec<(f64, i32)>);

impl UnitVector {
    fn read(heap: &Heap, interner: &SymbolInterner, id: ValueId) -> Result<Self, EvalError> {
        fn code(heap: &Heap, id: ValueId) -> Option<i32> {
            match heap.object(id)? {
                RObject::Integer(v) => v.first().copied(),
                _ => None,
            }
        }
        let invalid = EvalError::TypeError("invalid grid unit");
        let items = if let Some(unit) = get_attrib(heap, interner, id, "unit") {
            let code = code(heap, unit).ok_or(invalid.clone())?;
            reals_of_value(heap, id)?
                .into_iter()
                .map(|value| (value, code))
                .collect()
        } else if let Some(RObject::List(items)) = heap.object(id) {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(RObject::List(record)) = heap.object(*item) else {
                    return Err(invalid);
                };
                let [value, _, unit] = record.as_slice() else {
                    return Err(invalid);
                };
                let value = reals_of_value(heap, *value)?
                    .first()
                    .copied()
                    .ok_or(invalid.clone())?;
                out.push((value, code(heap, *unit).ok_or(invalid.clone())?));
            }
            out
        } else {
            return Err(invalid);
        };
        if items.is_empty() {
            return Err(invalid);
        }
        Ok(Self(items))
    }

    fn points(&self, i: usize, axis: f64, snpc: f64, line: f64) -> Result<f64, EvalError> {
        let (value, code) = self.0[i % self.0.len()];
        let scale = match code {
            0 | 4 => axis, // native root viewport range is [0, 1]
            1 => 72.0 / 2.54,
            2 => 72.0,
            3 => line,
            6 => snpc,
            7 => 72.0 / 25.4,
            8 => 72.0 / 72.27,
            9 => 12.0 * 72.0 / 72.27,
            10 => 1.0,
            11 => (1238.0 / 1157.0) * 72.0 / 72.27,
            12 => 12.0 * (1238.0 / 1157.0) * 72.0 / 72.27,
            13 => 72.0 / (65536.0 * 72.27),
            _ => return Err(EvalError::TypeError("grid unit requires a layout or grob")),
        };
        Ok(value * scale)
    }
}

fn numbers(heap: &Heap, id: ValueId) -> Result<Vec<f64>, EvalError> {
    let values = reals_of_value(heap, id)?;
    if values.is_empty() {
        return Err(EvalError::TypeError("zero-length grid parameter"));
    }
    Ok(values)
}

pub fn grid_device(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let count = raw_args(heap, args).len();
    let values = eval_args(heap, interner, args, caller_env, count)?;
    let Some((&action, operands)) = values.split_first() else {
        return Err(EvalError::TypeError("missing grid operation").into());
    };
    let action = string_operand(heap, interner, action).unwrap_or_default();
    let (dw, dh) = heap.graphics.layout.device_size();
    let snpc = dw.min(dh);
    match (action.as_str(), operands) {
        ("newpage", []) => heap.graphics.clear_scene(),
        ("rect", &[x, y, w, h, hj, vj, fill, col, lwd, line]) => {
            let [x, y, w, h] = [x, y, w, h].map(|id| UnitVector::read(heap, interner, id));
            let (x, y, w, h) = (x?, y?, w?, h?);
            let (hj, vj, lwd, line) = (
                numbers(heap, hj)?,
                numbers(heap, vj)?,
                numbers(heap, lwd)?,
                numbers(heap, line)?,
            );
            let count = x.0.len().max(y.0.len()).max(w.0.len()).max(h.0.len());
            for i in 0..count {
                let line = line[i % line.len()];
                let (w, h) = (w.points(i, dw, snpc, line)?, h.points(i, dh, snpc, line)?);
                let left = x.points(i, dw, snpc, line)? - hj[i % hj.len()] * w;
                let top = dh - y.points(i, dh, snpc, line)? - (1.0 - vj[i % vj.len()]) * h;
                if ![left, top, w, h].iter().all(|v| v.is_finite()) {
                    continue;
                }
                let fill = resolve_rcolor(heap, interner, fill, i).unwrap_or_default();
                let border = resolve_rcolor(heap, interner, col, i).unwrap_or_default();
                let path = Path {
                    fill,
                    stroke: Stroke::new(lwd[i % lwd.len()] as f32, border),
                    ..Path::rect(left as f32, top as f32, w as f32, h as f32)
                };
                heap.graphics.scene_mut().push(DrawOperation::Path(path));
            }
        }
        ("text", &[x, y, labels, hj, vj, size, col, angle, line]) => {
            let x = UnitVector::read(heap, interner, x)?;
            let y = UnitVector::read(heap, interner, y)?;
            let Some(RObject::String(labels)) = heap.object(labels) else {
                return Err(EvalError::TypeError("invalid grid labels").into());
            };
            let labels = labels.clone();
            if labels.is_empty() {
                return Ok(ValueId::NIL);
            }
            let (hj, vj, size, angle, line) = (
                numbers(heap, hj)?,
                numbers(heap, vj)?,
                numbers(heap, size)?,
                numbers(heap, angle)?,
                numbers(heap, line)?,
            );
            for i in 0..labels.len().max(x.0.len()).max(y.0.len()) {
                let text = interner.string_text(labels[i % labels.len()]).to_owned();
                let font_size = size[i % size.len()] as f32;
                let line = line[i % line.len()];
                let px = x.points(i, dw, snpc, line)? as f32;
                let py = (dh - y.points(i, dh, snpc, line)?) as f32;
                if !px.is_finite() || !py.is_finite() || !font_size.is_finite() || font_size <= 0.0
                {
                    continue;
                }
                let Some(color) = resolve_rcolor(heap, interner, col, i) else {
                    continue;
                };
                let metrics = default_font_book().measure_text(&text, font_size, FontFace::Plain);
                let dx = -metrics.width * hj[i % hj.len()] as f32;
                let dy =
                    (metrics.ascent + metrics.descent) * vj[i % vj.len()] as f32 - metrics.descent;
                let rotation = angle[i % angle.len()] as f32;
                let (sin, cos) = rotation.to_radians().sin_cos();
                let position = Point {
                    x: px + cos * dx + sin * dy,
                    y: py - sin * dx + cos * dy,
                };
                let params = PlotParameters {
                    font_size,
                    text_color: color,
                    text_angle: rotation,
                    dpi: 72.0,
                    ..Default::default()
                };
                heap.graphics.scene_mut().push(DrawOperation::Text {
                    text,
                    position,
                    params,
                });
            }
        }
        _ => return Err(EvalError::TypeError("invalid grid device operation").into()),
    }
    Ok(ValueId::NIL)
}
