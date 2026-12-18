//! Grid's root viewport covers the whole device. Locations use its bottom-left
//! origin and bypass the base graphics plot region and margins.
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult};
use r_core::graphics::state::GridViewport;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args_rooted, raw_args, reals_of_value, string_operand};
use r_graphics_engine::{
    DrawOperation, FontFace, LineCap, LineJoin, Path, PathCommand, PlotParameters, Point, Stroke,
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
            18 => line / 1.2,
            _ => return Err(EvalError::TypeError("grid unit requires a layout or grob")),
        };
        Ok(value * scale)
    }

    fn layout_axis(&self, axis: f64, snpc: f64, line: f64) -> Result<LayoutAxis, EvalError> {
        let mut space = axis;
        let mut weights = vec![0.0; self.0.len()];
        let mut lengths = vec![0.0; self.0.len()];
        for (index, &(value, code)) in self.0.iter().enumerate() {
            if code == 5 {
                weights[index] = value;
            } else {
                lengths[index] = self.points(index, axis, snpc, line)?;
                space -= lengths[index];
            }
        }
        Ok(LayoutAxis {
            space: space.max(0.0),
            weights,
            lengths,
        })
    }
}

struct LayoutAxis {
    space: f64,
    weights: Vec<f64>,
    lengths: Vec<f64>,
}

impl LayoutAxis {
    fn scale(&self) -> f64 {
        let total = self.weights.iter().sum::<f64>();
        if total > 0.0 {
            self.space / total
        } else {
            f64::INFINITY
        }
    }

    // Allocate the respected null tracks at the common physical scale,
    // then distribute the remaining space among the independent tracks.
    fn finish(mut self, respect: &[bool], scale: f64) -> Vec<f64> {
        for (i, &shared) in respect.iter().enumerate() {
            if shared && self.weights[i] > 0.0 {
                self.lengths[i] = self.weights[i] * scale;
                self.space -= self.lengths[i];
                self.weights[i] = 0.0;
            }
        }
        let local = self.scale().max(0.0);
        for (length, weight) in self.lengths.iter_mut().zip(self.weights) {
            if weight > 0.0 {
                *length = weight * local;
            }
        }
        self.lengths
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

/// Device-space origin in big points and the viewport's composed rotation.
/// Keep y upwards until the final conversion to the recording surface.
#[derive(Clone, Copy)]
struct Transform {
    left: f64,
    bottom: f64,
    sin: f64,
    cos: f64,
}

impl Transform {
    fn new(left: f64, bottom: f64, angle: f64) -> Self {
        let (sin, cos) = angle.to_radians().sin_cos();
        Self {
            left,
            bottom,
            sin,
            cos,
        }
    }

    fn dimension(self, x: f64, y: f64) -> (f64, f64) {
        (self.cos * x - self.sin * y, self.sin * x + self.cos * y)
    }

    fn location(self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = self.dimension(x, y);
        (self.left + dx, self.bottom + dy)
    }

    fn scene(self, x: f64, y: f64, device_height: f64) -> (f32, f32) {
        let (px, py) = self.location(x, y);
        (px as f32, (device_height - py) as f32)
    }

    fn device_coordinates(
        self,
        heap: &mut Heap,
        x: ValueId,
        y: ValueId,
        dimension: bool,
        device: bool,
    ) -> EvalResult {
        let (Some(RObject::Real(xs)), Some(RObject::Real(ys))) = (heap.object(x), heap.object(y))
        else {
            return Err(EvalError::TypeError("invalid grid coordinates").into());
        };
        if xs.is_empty() || ys.is_empty() {
            return Err(EvalError::TypeError("zero-length grid parameter").into());
        }
        let n = xs.len().max(ys.len());
        heap.check_allocation(n, 2 * size_of::<f64>())?;
        let mut out_x = Vec::new();
        let mut out_y = Vec::new();
        for output in [&mut out_x, &mut out_y] {
            output
                .try_reserve_exact(n)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        }
        let top = if dimension {
            0.0
        } else {
            heap.graphics.layout.device_size().1
        };
        let flip = device && heap.graphics.device_y_down();
        for i in 0..n {
            if i % 1024 == 0 {
                heap.check_numerical_limits()?;
            }
            let x = xs[i % xs.len()] * 72.0;
            let y = ys[i % ys.len()] * 72.0;
            let (px, py) = if dimension {
                self.dimension(x, y)
            } else {
                self.location(x, y)
            };
            out_x.push(if device { px } else { px / 72.0 });
            out_y.push(if flip {
                top - py
            } else if device {
                py
            } else {
                py / 72.0
            });
        }
        let x = heap.alloc(RObject::Real(out_x));
        let y = heap.alloc(RObject::Real(out_y));
        Ok(heap.alloc(RObject::List(vec![x, y])))
    }
}

fn viewport(
    heap: &Heap,
    interner: &SymbolInterner,
    operands: &[ValueId],
) -> Result<GridViewport, EvalError> {
    let [
        x,
        y,
        w,
        h,
        hj,
        vj,
        row,
        col,
        widths,
        heights,
        respect,
        fontsize,
        cex,
        angle,
        clip,
    ] = *operands
    else {
        return Err(EvalError::TypeError("invalid grid viewport"));
    };
    let (dw, dh) = heap.graphics.layout.device_size();
    let fontsize = numbers(heap, fontsize)?[0];
    let cex = numbers(heap, cex)?[0];
    let line = fontsize * cex * 1.2;
    if !line.is_finite() || fontsize <= 0.0 || cex <= 0.0 {
        return Err(EvalError::TypeError("invalid viewport font size"));
    }
    let root = GridViewport {
        rotation: 0.0,
        clip: None,
        clip_rejected: false,
        fontsize: heap.graphics.device_pointsize(),
        cex: 1.0,
        left: 0.0,
        bottom: 0.0,
        width: dw,
        height: dh,
        columns: Vec::new(),
        rows: Vec::new(),
    };
    let parent = heap
        .graphics
        .grid
        .viewports
        .get(&heap.graphics.grid.path)
        .unwrap_or(&root);
    let angle = numbers(heap, angle)?;
    let &[angle] = angle.as_slice() else {
        return Err(EvalError::TypeError("invalid 'angle' in viewport"));
    };
    let rotation = parent.rotation + angle;
    if !rotation.is_finite() {
        return Err(EvalError::TypeError("invalid 'angle' in viewport"));
    }
    // A layout supplies a bottom-left anchor. Otherwise rotate about
    // the requested justification point, not the center of the device.
    let (x, y, width, height, dx, dy) = if (row != ValueId::NIL || col != ValueId::NIL)
        && !parent.rows.is_empty()
        && !parent.columns.is_empty()
    {
        let (x, w) = panel_bounds(heap, col, &parent.columns, parent.width)?;
        let (top, h) = panel_bounds(heap, row, &parent.rows, parent.height)?;
        (x, parent.height - top - h, w, h, 0., 0.)
    } else {
        let snpc = parent.width.min(parent.height);
        let parent_line = parent.fontsize * parent.cex * 1.2;
        let points =
            |id, axis| UnitVector::read(heap, interner, id)?.points(0, axis, snpc, parent_line);
        let width = points(w, parent.width)?;
        let height = points(h, parent.height)?;
        (
            points(x, parent.width)?,
            points(y, parent.height)?,
            width,
            height,
            width * numbers(heap, hj)?[0],
            height * numbers(heap, vj)?[0],
        )
    };
    let parent_transform = Transform::new(parent.left, parent.bottom, parent.rotation);
    let (anchor_x, anchor_y) = parent_transform.location(x, y);
    let (left, bottom) = Transform::new(anchor_x, anchor_y, rotation).location(-dx, -dy);
    if ![left, bottom, width, height]
        .iter()
        .all(|value| value.is_finite())
        || width < 0.0
        || height < 0.0
    {
        return Err(EvalError::TypeError("invalid grid viewport geometry"));
    }
    let snpc = width.min(height);
    let (columns, rows) = if widths == ValueId::NIL && heights == ValueId::NIL {
        (Vec::new(), Vec::new())
    } else {
        let x = UnitVector::read(heap, interner, widths)?.layout_axis(width, snpc, line)?;
        let y = UnitVector::read(heap, interner, heights)?.layout_axis(height, snpc, line)?;
        let scale = x.scale().min(y.scale());
        let mask = numbers(heap, respect)?;
        let mut cols = vec![false; x.lengths.len()];
        let mut rows = vec![false; y.lengths.len()];
        if mask.len() == 1 {
            cols.fill(mask[0] != 0.0);
            rows.fill(mask[0] != 0.0);
        } else {
            if cols.len().checked_mul(rows.len()) != Some(mask.len()) {
                return Err(EvalError::TypeError("invalid layout respect matrix"));
            }
            for (col, cells) in cols.iter_mut().zip(mask.chunks_exact(rows.len())) {
                for (row, cell) in rows.iter_mut().zip(cells) {
                    if *cell != 0.0 {
                        *col = true;
                        *row = true;
                    }
                }
            }
        }
        (x.finish(&cols, scale), y.finish(&rows, scale))
    };
    let Some(RObject::Logical(mode)) = heap.object(clip) else {
        return Err(EvalError::TypeError("invalid 'clip' value"));
    };
    // GNU tests the cumulative angle directly, without reducing modulo 360.
    let clip_rejected = mode.as_slice() == [1] && !matches!(rotation, 0. | 90. | 270. | 360.);
    let clip = match mode.as_slice() {
        [0] => parent.clip,
        [i32::MIN] => None,
        [1] if clip_rejected => parent.clip,
        [1] => {
            let t = Transform::new(left, bottom, rotation);
            let (x1, y1) = t.scene(0., 0., dh);
            let (x2, y2) = t.scene(width, height, dh);
            if ![x1, y1, x2, y2].iter().all(|v| v.is_finite()) {
                return Err(EvalError::TypeError("non-finite viewport clip"));
            }
            Some([x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)])
        }
        _ => return Err(EvalError::TypeError("invalid 'clip' value")),
    };
    Ok(GridViewport {
        rotation,
        clip,
        clip_rejected,
        fontsize,
        cex,
        left,
        bottom,
        width,
        height,
        columns,
        rows,
    })
}

// Account for the full retained path, including repeated ancestors. Nested
// paths otherwise multiply a large name across the viewport tree.
fn viewport_bytes(path: &[String], vp: &GridViewport) -> usize {
    let geometry = size_of::<GridViewport>()
        .saturating_add(size_of_val(vp.rows.as_slice()))
        .saturating_add(size_of_val(vp.columns.as_slice()));
    path.iter()
        .fold(geometry.saturating_add(size_of_val(path)), |bytes, name| {
            bytes.saturating_add(name.len())
        })
}

fn remove_branch(grid: &mut r_core::graphics::state::GridState, depth: usize) {
    let branch = &grid.path[..depth];
    grid.viewports.retain(|path, vp| {
        if path.starts_with(branch) {
            grid.viewport_bytes -= viewport_bytes(path, vp);
            false
        } else {
            true
        }
    });
}

pub fn grid_device(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let count = raw_args(heap, args).len();
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let values = eval_args_rooted(heap, interner, args, caller_env, count, &roots)?;
    let Some((&action, operands)) = values.split_first() else {
        return Err(EvalError::TypeError("missing grid operation").into());
    };
    let action = string_operand(heap, interner, action).unwrap_or_default();
    let (dw, dh) = heap.graphics.layout.device_size();
    let (left, bottom, vw, vh, rotation, previous_clip) = heap
        .graphics
        .grid
        .viewports
        .get(&heap.graphics.grid.path)
        .map_or((0.0, 0.0, dw, dh, 0.0, None), |vp| {
            (
                vp.left,
                vp.bottom,
                vp.width,
                vp.height,
                vp.rotation,
                vp.clip,
            )
        });
    let transform = Transform::new(left, bottom, rotation);
    let snpc = vw.min(vh);
    let drawing_count = heap.graphics.scene().operations().len();
    let mut result = ValueId::NIL;
    match (action.as_str(), operands) {
        ("newpage", []) => {
            crate::devices::ensure_page_device(heap, interner, caller_env)?;
            crate::devices::clear_page(heap);
            heap.graphics.grid.drawing_operations = 1;
        }
        ("replaypage", []) => {
            if drawing_count > 0 {
                crate::devices::clear_page(heap);
                heap.graphics.grid.drawing_operations = 1;
            } else {
                // A viewport-only recording has no ink, but it still replaces
                // the former viewport tree and display list on this page.
                heap.graphics.grid = Default::default();
            }
        }
        ("font", []) => {
            let grid = &heap.graphics.grid;
            let (size, cex) = grid
                .viewports
                .get(&grid.path)
                .map_or((heap.graphics.device_pointsize(), 1.0), |vp| {
                    (vp.fontsize, vp.cex)
                });
            return Ok(heap.alloc(RObject::Real(vec![size, cex])));
        }
        ("measure", &[labels, size, height]) => {
            let size = numbers(heap, size)?;
            let height = numbers(heap, height)?[0] != 0.0;
            let Some(RObject::String(labels)) = heap.object(labels) else {
                return Err(EvalError::TypeError("invalid grid labels").into());
            };
            let mut extents = Vec::with_capacity(labels.len());
            for (i, label) in labels.iter().enumerate() {
                let text = interner.string_text(*label);
                let font_size = size[i % size.len()] as f32;
                if !font_size.is_finite() || font_size <= 0.0 {
                    return Err(EvalError::TypeError("invalid grid font size").into());
                }
                let metrics = default_font_book().measure_text(text, font_size, FontFace::Plain);
                let points = if height {
                    metrics.ascent + metrics.descent
                } else {
                    metrics.width
                };
                extents.push(f64::from(points) / 72.0);
            }
            return Ok(heap.alloc(RObject::Real(extents)));
        }
        ("rotation", []) => return Ok(heap.alloc(RObject::Real(vec![rotation]))),
        ("transform", []) => {
            let Transform { sin, cos, .. } = transform;
            return Ok(heap.alloc(RObject::Real(vec![
                cos,
                -sin,
                left / 72.,
                sin,
                cos,
                bottom / 72.,
                0.,
                0.,
                1.,
            ])));
        }
        ("location" | "dimension", &[x, y, device]) => {
            let device = numbers(heap, device)?[0] != 0.0;
            return transform.device_coordinates(heap, x, y, action == "dimension", device);
        }
        ("inches", []) => {
            return Ok(heap.alloc(RObject::Real(vec![vw / 72.0, vh / 72.0])));
        }
        ("push", [name, warned, geometry @ ..]) => {
            let vp = viewport(heap, interner, geometry)?;
            // Signal in R before committing the navigation. A handler may raise
            // an error, change viewports or close a device, so retry by name.
            if vp.clip_rejected && numbers(heap, *warned)?[0] == 0.0 {
                return Ok(heap.alloc(RObject::Logical(vec![0])));
            }
            let name = string_operand(heap, interner, *name).unwrap_or_else(|| {
                heap.graphics.grid.next_viewport += 1;
                format!("GRID.VP.{}", heap.graphics.grid.next_viewport)
            });
            if name.is_empty() || name.contains("::") {
                return Err(EvalError::TypeError("invalid viewport name").into());
            }
            let grid = &heap.graphics.grid;
            let extra = viewport_bytes(&grid.path, &vp)
                .saturating_add(size_of::<String>())
                .saturating_add(name.len());
            heap.check_allocation(grid.viewport_bytes.saturating_add(extra), 1)?;
            let grid = &mut heap.graphics.grid;
            grid.path.push(name);
            if grid.viewports.contains_key(&grid.path) {
                remove_branch(grid, grid.path.len());
            }
            grid.viewport_bytes += extra;
            grid.viewports.insert(grid.path.clone(), vp);
        }
        ("pop" | "up", &[n]) => {
            let n = numbers(heap, n)?[0];
            let grid = &mut heap.graphics.grid;
            let len = grid.path.len();
            if !n.is_finite() || n.fract() != 0.0 || n < 0.0 || n > len as f64 {
                return Err(EvalError::TypeError("cannot pop the root viewport").into());
            }
            let keep = if n == 0.0 { 0 } else { len - n as usize };
            if action == "pop" && keep < len {
                remove_branch(grid, keep + 1);
            }
            grid.path.truncate(keep);
        }
        ("down", &[name, strict, warned]) => {
            let name = string_operand(heap, interner, name)
                .ok_or(EvalError::TypeError("invalid viewport path"))?;
            let suffix: Vec<_> = name.split("::").map(str::to_owned).collect();
            let strict = numbers(heap, strict)?[0] != 0.0;
            let warned = numbers(heap, warned)?[0] != 0.0;
            let grid = &mut heap.graphics.grid;
            let base = &grid.path[..];
            let (target, vp) = grid
                .viewports
                .iter()
                .filter(|(key, _)| {
                    key.starts_with(base)
                        && key[base.len()..].ends_with(&suffix)
                        && (!strict || key.len() == base.len() + suffix.len())
                })
                .min_by_key(|(key, _)| key.len())
                .ok_or_else(|| EvalError::Condition(format!("Viewport '{name}' was not found")))?;
            if vp.clip_rejected && !warned {
                return Ok(heap.alloc(RObject::Logical(vec![0])));
            }
            let depth = target.len() - base.len();
            grid.path.clone_from(target);
            result = heap.alloc(RObject::Integer(vec![depth as i32]));
        }
        ("record", [kind, value, names @ ..]) if names.len() <= 1 => {
            let kind = string_operand(heap, interner, *kind)
                .ok_or(EvalError::TypeError("invalid grid recording command"))?;
            let name = names
                .first()
                .and_then(|&id| string_operand(heap, interner, id));
            if heap.graphics.display_list_recording() || name.is_some() {
                let bytes = r_core::rbg1::encode_rds(heap, interner, *value);
                r_core::graphics::state::GridState::record(heap, kind, name, bytes)?;
            }
        }
        ("grob", &[name]) => {
            let name = string_operand(heap, interner, name)
                .ok_or(EvalError::TypeError("invalid grob name"))?;
            let Some(record) = heap.graphics.grid.named_grob(&name) else {
                return Ok(ValueId::NIL);
            };
            return r_core::rbg1::decode_rds(heap, interner, &record.bytes, ValueId::NIL)
                .ok_or_else(|| EvalError::TypeError("invalid grid recording command").into());
        }
        ("path", []) => {
            let names: Vec<_> = heap
                .graphics
                .grid
                .path
                .iter()
                .map(|s| interner.intern_string(s))
                .collect();
            return Ok(heap.alloc(RObject::String(names)));
        }
        ("grobnames", []) => {
            let names: Vec<_> = heap
                .graphics
                .grid
                .all_records()
                .iter()
                .filter_map(|cmd| cmd.name())
                .map(|s| interner.intern_string(s))
                .collect();
            return Ok(heap.alloc(RObject::String(names)));
        }
        ("grobs", []) => {
            let records: Vec<_> = heap
                .graphics
                .grid
                .all_records()
                .iter()
                .filter(|cmd| cmd.kind == "draw")
                .cloned()
                .collect();
            let mut decoded = Vec::with_capacity(records.len());
            for rec in records {
                let val = r_core::rbg1::decode_rds(heap, interner, &rec.bytes, ValueId::NIL)
                    .ok_or(EvalError::TypeError("invalid grid recording command"))?;
                roots.protect(val);
                decoded.push(val);
            }
            return Ok(heap.alloc(RObject::List(decoded)));
        }
        ("lines", &[x, y, col, lwd, line]) => {
            let x = UnitVector::read(heap, interner, x)?;
            let y = UnitVector::read(heap, interner, y)?;
            let lwd = numbers(heap, lwd)?;
            let line = numbers(heap, line)?;
            let count = x.0.len().max(y.0.len());
            if count >= 2 {
                let mut commands = Vec::with_capacity(count);
                let mut started = false;
                for i in 0..count {
                    let ln = line[i % line.len()];
                    let (px, py) =
                        transform.scene(x.points(i, vw, snpc, ln)?, y.points(i, vh, snpc, ln)?, dh);
                    if !px.is_finite() || !py.is_finite() {
                        started = false;
                        continue;
                    }
                    if !started {
                        commands.push(PathCommand::MoveTo(px, py));
                        started = true;
                    } else {
                        commands.push(PathCommand::LineTo(px, py));
                    }
                }
                if !commands.is_empty() {
                    let border = resolve_rcolor(heap, interner, col, 0).unwrap_or_default();
                    let mut stroke = Stroke::new(lwd[0] as f32, border);
                    stroke.cap = LineCap::Round;
                    stroke.join = LineJoin::Round;
                    stroke.miter_limit = 10.0;
                    let path = Path {
                        fill: Default::default(),
                        stroke,
                        anti_alias: true,
                        commands,
                    };
                    heap.graphics.scene_mut().push(DrawOperation::Path(path));
                }
            }
        }
        ("segments", &[x0, y0, x1, y1, col, lwd, line]) => {
            let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|id| UnitVector::read(heap, interner, id));
            let (x0, y0, x1, y1) = (x0?, y0?, x1?, y1?);
            let lwd = numbers(heap, lwd)?;
            let line = numbers(heap, line)?;
            let count = x0.0.len().max(y0.0.len()).max(x1.0.len()).max(y1.0.len());
            for i in 0..count {
                let ln = line[i % line.len()];
                let (ax, ay) =
                    transform.scene(x0.points(i, vw, snpc, ln)?, y0.points(i, vh, snpc, ln)?, dh);
                let (bx, by) =
                    transform.scene(x1.points(i, vw, snpc, ln)?, y1.points(i, vh, snpc, ln)?, dh);
                if ![ax, ay, bx, by].iter().all(|v| v.is_finite()) {
                    continue;
                }
                let border = resolve_rcolor(heap, interner, col, i).unwrap_or_default();
                let mut stroke = Stroke::new(lwd[i % lwd.len()] as f32, border);
                stroke.cap = LineCap::Round;
                stroke.join = LineJoin::Round;
                stroke.miter_limit = 10.0;
                let path = Path {
                    fill: Default::default(),
                    stroke,
                    anti_alias: true,
                    commands: vec![PathCommand::MoveTo(ax, ay), PathCommand::LineTo(bx, by)],
                };
                heap.graphics.scene_mut().push(DrawOperation::Path(path));
            }
        }
        ("polygon", &[x, y, fill, col, lwd, line]) => {
            let x = UnitVector::read(heap, interner, x)?;
            let y = UnitVector::read(heap, interner, y)?;
            let lwd = numbers(heap, lwd)?;
            let line = numbers(heap, line)?;
            let count = x.0.len().max(y.0.len());
            if count >= 2 {
                let mut commands = Vec::with_capacity(count + 1);
                for i in 0..count {
                    let ln = line[i % line.len()];
                    let (px, py) =
                        transform.scene(x.points(i, vw, snpc, ln)?, y.points(i, vh, snpc, ln)?, dh);
                    if !px.is_finite() || !py.is_finite() {
                        continue;
                    }
                    if commands.is_empty() {
                        commands.push(PathCommand::MoveTo(px, py));
                    } else {
                        commands.push(PathCommand::LineTo(px, py));
                    }
                }
                if commands.len() >= 2 {
                    commands.push(PathCommand::Close);
                    let fill_col = resolve_rcolor(heap, interner, fill, 0).unwrap_or_default();
                    let border = resolve_rcolor(heap, interner, col, 0).unwrap_or_default();
                    let mut stroke = Stroke::new(lwd[0] as f32, border);
                    stroke.cap = LineCap::Round;
                    stroke.join = LineJoin::Round;
                    stroke.miter_limit = 10.0;
                    let path = Path {
                        fill: fill_col,
                        stroke,
                        anti_alias: true,
                        commands,
                    };
                    heap.graphics.scene_mut().push(DrawOperation::Path(path));
                }
            }
        }
        ("points", &[x, y, size, col, fill, lwd, line]) => {
            let x = UnitVector::read(heap, interner, x)?;
            let y = UnitVector::read(heap, interner, y)?;
            let size = UnitVector::read(heap, interner, size)?;
            let lwd = numbers(heap, lwd)?;
            let line = numbers(heap, line)?;
            let count = x.0.len().max(y.0.len());
            for i in 0..count {
                let ln = line[i % line.len()];
                let (cx, cy) =
                    transform.scene(x.points(i, vw, snpc, ln)?, y.points(i, vh, snpc, ln)?, dh);
                let radius = (size.points(i, vw, snpc, ln)?.abs() * 0.5) as f32;
                if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() {
                    continue;
                }
                let fill_col = resolve_rcolor(heap, interner, fill, i).unwrap_or_default();
                let border = resolve_rcolor(heap, interner, col, i).unwrap_or_default();
                let mut stroke = Stroke::new(lwd[i % lwd.len()] as f32, border);
                stroke.cap = LineCap::Round;
                stroke.join = LineJoin::Round;
                stroke.miter_limit = 10.0;
                let path = Path {
                    fill: fill_col,
                    stroke,
                    ..Path::circle(cx, cy, radius)
                };
                heap.graphics.scene_mut().push(DrawOperation::Path(path));
            }
        }
        ("circle", &[x, y, r, fill, col, lwd, line]) => {
            let x = UnitVector::read(heap, interner, x)?;
            let y = UnitVector::read(heap, interner, y)?;
            let r = UnitVector::read(heap, interner, r)?;
            let lwd = numbers(heap, lwd)?;
            let line = numbers(heap, line)?;
            let count = x.0.len().max(y.0.len()).max(r.0.len());
            for i in 0..count {
                let line = line[i % line.len()];
                let radius = r
                    .points(i, vw, snpc, line)?
                    .min(r.points(i, vh, snpc, line)?);
                let (cx, cy) = transform.scene(
                    x.points(i, vw, snpc, line)?,
                    y.points(i, vh, snpc, line)?,
                    dh,
                );
                if !cx.is_finite() || !cy.is_finite() || !(radius as f32).is_finite() {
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
                    ..Path::circle(cx, cy, radius as f32)
                };
                heap.graphics.scene_mut().push(DrawOperation::Path(path));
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
                let x = x.points(i, vw, snpc, line)? - hj[i % hj.len()] * w;
                let y = y.points(i, vh, snpc, line)? + (1.0 - vj[i % vj.len()]) * h;
                let (x1, y1) = transform.scene(x, y, dh);
                let (x2, y2) = transform.scene(x + w, y, dh);
                let (x3, y3) = transform.scene(x + w, y - h, dh);
                let (x4, y4) = transform.scene(x, y - h, dh);
                if ![x1, y1, x2, y2, x3, y3, x4, y4]
                    .iter()
                    .all(|v| v.is_finite())
                {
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
                    anti_alias: true,
                    commands: vec![
                        PathCommand::MoveTo(x1, y1),
                        PathCommand::LineTo(x2, y2),
                        PathCommand::LineTo(x3, y3),
                        PathCommand::LineTo(x4, y4),
                        PathCommand::Close,
                    ],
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
                let (px, py) = transform.scene(
                    x.points(i, vw, snpc, line)?,
                    y.points(i, vh, snpc, line)?,
                    dh,
                );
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
                let rotation = (rotation + angle[i % angle.len()]) as f32;
                if !rotation.is_finite() {
                    continue;
                }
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
    if matches!(action.as_str(), "push" | "pop" | "up" | "down") {
        let grid = &heap.graphics.grid;
        let clip = grid.viewports.get(&grid.path).and_then(|vp| vp.clip);
        if clip != previous_clip {
            heap.graphics.scene_mut().push(DrawOperation::Clip(clip));
        }
    }
    if !matches!(action.as_str(), "newpage" | "replaypage") {
        heap.graphics.grid.drawing_operations +=
            heap.graphics.scene().operations().len() - drawing_count;
    }
    Ok(result)
}
