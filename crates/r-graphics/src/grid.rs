//! Grid's root viewport covers the whole device. Locations use its bottom-left
//! origin and bypass the base graphics plot region and margins.
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult};
use r_core::graphics::state::GridViewport;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, raw_args, reals_of_value, string_operand};
use r_graphics_engine::{
    DrawOperation, FontFace, LineCap, LineJoin, Path, PlotParameters, Point, Stroke,
    default_font_book,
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

    fn layout_lengths(&self, axis: f64, snpc: f64) -> Result<Vec<f64>, EvalError> {
        let mut fixed = 0.0;
        let mut weight = 0.0;
        let mut lengths = Vec::with_capacity(self.0.len());
        for (index, &(value, code)) in self.0.iter().enumerate() {
            if code == 5 {
                weight += value;
                lengths.push(0.0);
            } else {
                let size = self.points(index, axis, snpc, 14.4)?;
                fixed += size;
                lengths.push(size);
            }
        }
        if weight > 0.0 {
            let remaining = (axis - fixed).max(0.0) / weight;
            for (length, &(value, code)) in lengths.iter_mut().zip(&self.0) {
                if code == 5 {
                    *length = remaining * value;
                }
            }
        }
        Ok(lengths)
    }
}

fn numbers(heap: &Heap, id: ValueId) -> Result<Vec<f64>, EvalError> {
    let values = reals_of_value(heap, id)?;
    if values.is_empty() {
        return Err(EvalError::TypeError("zero-length grid parameter"));
    }
    Ok(values)
}

fn panel_bounds(
    heap: &Heap,
    index: ValueId,
    spans: &[f64],
    axis: f64,
) -> Result<(f64, f64), EvalError> {
    if index == ValueId::NIL {
        return Ok((0.0, axis));
    }
    let indices = numbers(heap, index)?;
    let from = indices[0];
    let to = *indices.last().unwrap_or(&from);
    if from.fract() != 0.0
        || to.fract() != 0.0
        || from < 1.0
        || to < from
        || to > spans.len() as f64
    {
        return Err(EvalError::TypeError("invalid viewport layout position"));
    }
    let (first, end) = (from as usize - 1, to as usize);
    let slack = (axis - spans.iter().sum::<f64>()).max(0.0) / 2.0;
    Ok((
        slack + spans[..first].iter().sum::<f64>(),
        spans[first..end].iter().sum(),
    ))
}

fn viewport(
    heap: &Heap,
    interner: &SymbolInterner,
    operands: &[ValueId],
) -> Result<GridViewport, EvalError> {
    let [x, y, w, h, hj, vj, row, col, widths, heights] = *operands else {
        return Err(EvalError::TypeError("invalid grid viewport"));
    };
    let (dw, dh) = heap.graphics.layout.device_size();
    let root = GridViewport {
        left: 0.0,
        bottom: 0.0,
        width: dw,
        height: dh,
        columns: Vec::new(),
        rows: Vec::new(),
    };
    let parent = heap.graphics.grid.viewports.last().unwrap_or(&root);
    let (left, bottom, width, height) = if row != ValueId::NIL || col != ValueId::NIL {
        let (x, w) = panel_bounds(heap, col, &parent.columns, parent.width)?;
        let (top, h) = panel_bounds(heap, row, &parent.rows, parent.height)?;
        (
            parent.left + x,
            parent.bottom + parent.height - top - h,
            w,
            h,
        )
    } else {
        let snpc = parent.width.min(parent.height);
        let points = |id, axis| UnitVector::read(heap, interner, id)?.points(0, axis, snpc, 14.4);
        let width = points(w, parent.width)?;
        let height = points(h, parent.height)?;
        let left = parent.left + points(x, parent.width)? - width * numbers(heap, hj)?[0];
        let bottom = parent.bottom + points(y, parent.height)? - height * numbers(heap, vj)?[0];
        (left, bottom, width, height)
    };
    if ![left, bottom, width, height]
        .iter()
        .all(|value| value.is_finite())
        || width < 0.0
        || height < 0.0
    {
        return Err(EvalError::TypeError("invalid grid viewport geometry"));
    }
    let snpc = width.min(height);
    let columns = if widths == ValueId::NIL {
        Vec::new()
    } else {
        UnitVector::read(heap, interner, widths)?.layout_lengths(width, snpc)?
    };
    let rows = if heights == ValueId::NIL {
        Vec::new()
    } else {
        UnitVector::read(heap, interner, heights)?.layout_lengths(height, snpc)?
    };
    Ok(GridViewport {
        left,
        bottom,
        width,
        height,
        columns,
        rows,
    })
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
    let (left, bottom, vw, vh) = heap
        .graphics
        .grid
        .viewports
        .last()
        .map_or((0.0, 0.0, dw, dh), |vp| {
            (vp.left, vp.bottom, vp.width, vp.height)
        });
    let snpc = vw.min(vh);
    let drawing_count = heap.graphics.scene().operations().len();
    match (action.as_str(), operands) {
        ("newpage", []) => {
            // GNU's GEcurrentDevice lattice exactly as devices.c arranges —
            // a new page with no open device evaluates the device option
            // first, erroring when it cannot produce one.
            crate::devices::ensure_device(heap, interner)?;
            heap.graphics.clear_scene();
            heap.graphics.grid.drawing_operations = 1;
        }
        ("replaypage", []) => {
            if drawing_count > 0 {
                heap.graphics.clear_scene();
                heap.graphics.grid.drawing_operations = 1;
            }
        }
        ("push", _) => {
            let vp = viewport(heap, interner, operands)?;
            heap.graphics.grid.viewports.push(vp);
        }
        ("pop", &[n]) => {
            let n = numbers(heap, n)?[0];
            let len = heap.graphics.grid.viewports.len();
            if !n.is_finite() || n.fract() != 0.0 || n < 0.0 || n > len as f64 {
                return Err(EvalError::TypeError("cannot pop the root viewport").into());
            }
            heap.graphics.grid.viewports.truncate(len - n as usize);
        }
        ("record", &[kind, value]) => {
            if heap.graphics.display_list_recording() {
                let kind = string_operand(heap, interner, kind)
                    .ok_or(EvalError::TypeError("invalid grid recording command"))?;
                let bytes = r_core::rbg1::encode_rds(heap, interner, value);
                heap.check_allocation(bytes.len(), 1)?;
                heap.graphics.grid.commands.push((kind, bytes));
            }
        }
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
                let (w, h) = (w.points(i, vw, snpc, line)?, h.points(i, vh, snpc, line)?);
                let left = left + x.points(i, vw, snpc, line)? - hj[i % hj.len()] * w;
                let top = dh - bottom - y.points(i, vh, snpc, line)? - (1.0 - vj[i % vj.len()]) * h;
                if ![left, top, w, h].iter().all(|v| v.is_finite()) {
                    continue;
                }
                let fill = resolve_rcolor(heap, interner, fill, i).unwrap_or_default();
                let border = resolve_rcolor(heap, interner, col, i).unwrap_or_default();
                let mut stroke = Stroke::new(lwd[i % lwd.len()] as f32, border);
                stroke.cap = LineCap::Round;
                stroke.join = LineJoin::Round;
                stroke.miter_limit = 10.0;
                let path = Path {
                    fill,
                    stroke,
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
                let px = (left + x.points(i, vw, snpc, line)?) as f32;
                let py = (dh - bottom - y.points(i, vh, snpc, line)?) as f32;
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
    if matches!(action.as_str(), "rect" | "text") {
        heap.graphics.grid.drawing_operations +=
            heap.graphics.scene().operations().len() - drawing_count;
    }
    Ok(ValueId::NIL)
}
