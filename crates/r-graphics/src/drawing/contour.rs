//! Geometry shared by grDevices::contourLines and graphics::contour.
//! Port of GNU R's contour-common.h. A cell owns at most two segments.
//! Store only a consumption mask and reconstruct endpoints on demand, so
//! even a sparse level over a large image needs one byte per grid point.
use super::{LineStyles, line_color, stroke_with_line_style};
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{first_real, named_list};
use r_graphics_engine::{DrawOperation, Path, PathCommand, PlotParameters, Point, TextAnchor};
use std::collections::VecDeque;

type Vertex = (f64, f64);
type Segment = [Vertex; 2];
type Cell = (usize, usize);

pub struct ContourGrid {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub levels: Vec<f64>,
    pub max_segments: usize,
}

impl ContourGrid {
    pub fn check_range(&self) -> Result<f64, &'static str> {
        let mut min = f64::MAX;
        let mut max = f64::MIN_POSITIVE;
        for &v in &self.z {
            if v.is_finite() {
                min = min.min(v);
                max = max.max(v);
            }
        }
        if min == max {
            return Err("all z values are equal");
        }
        if min > max {
            return Err("all z values are NA");
        }
        Ok(0.001 * (max - min))
    }

    fn segments(
        &self,
        (i, j): Cell,
        level: f64,
        atom: f64,
    ) -> Result<[Option<Segment>; 2], EvalError> {
        let stride = self.x.len();
        let k = i + j * stride;
        let z = [k, k + 1, k + stride, k + stride + 1].map(|p| {
            let v = self.z[p];
            if v == level { v + atom } else { v }
        });
        let edges: &[(usize, usize)] = match z.map(f64::is_finite) {
            [true, true, true, true] => &[(0, 1), (0, 2), (1, 3), (2, 3)],
            [false, true, true, true] => &[(1, 3), (2, 3), (2, 1)],
            [true, false, true, true] => &[(0, 2), (2, 3), (0, 3)],
            [true, true, false, true] => &[(1, 3), (0, 1), (0, 3)],
            [true, true, true, false] => &[(0, 2), (0, 1), (2, 1)],
            _ => return Ok([None, None]),
        };
        let mut points = [(0., 0.); 4];
        let mut count = 0;
        for &(a, b) in edges {
            if (z[a] < level) == (z[b] < level) || z[a] == level || z[b] == level {
                continue;
            }
            let f = (level - z[a]) / (z[b] - z[a]);
            let interpolate = |lo: f64, hi: f64| if lo == hi { lo } else { f.mul_add(hi - lo, lo) };
            points[count] = (
                interpolate(self.x[i + a % 2], self.x[i + b % 2]),
                interpolate(self.y[j + a / 2], self.y[j + b / 2]),
            );
            count += 1;
        }
        match count {
            0 => Ok([None, None]),
            2 => Ok([Some([points[0], points[1]]), None]),
            4 => {
                // GNU selection order matters for equal x in saddle cells.
                for end in (1..4).rev() {
                    let mut m = end;
                    for l in 0..end {
                        if points[l].0 > points[m].0 {
                            m = l;
                        }
                    }
                    points.swap(end, m);
                }
                Ok([Some([points[2], points[3]]), Some([points[0], points[1]])])
            }
            k => Err(EvalError::Condition(format!("k = {k}, should be 2 or 4"))),
        }
    }

    fn neighbor(&self, (i, j): Cell, (x, y): Vertex) -> Option<(Cell, bool)> {
        if y == self.y[j] {
            Some(((i, j.checked_sub(1)?), true))
        } else if x == self.x[i] {
            Some(((i.checked_sub(1)?, j), false))
        } else if y == self.y[j + 1] && j + 2 < self.y.len() {
            Some(((i, j + 1), true))
        } else if x == self.x[i + 1] && i + 2 < self.x.len() {
            Some(((i + 1, j), false))
        } else {
            None
        }
    }

    fn walk(
        &self,
        heap: &mut Heap,
        atom: f64,
        interner: &mut SymbolInterner,
        mut warn: impl FnMut(&mut Heap, &mut SymbolInterner, &str) -> Result<(), RSignal>,
        mut emit: impl FnMut(
            &mut Heap,
            &mut SymbolInterner,
            usize,
            &mut [Vertex],
        ) -> Result<(), RSignal>,
    ) -> Result<(), RSignal> {
        if self.x.len() < 2
            || self.y.len() < 2
            || self.x.len().checked_mul(self.y.len()) != Some(self.z.len())
        {
            return Err(EvalError::Condition("dimension mismatch".into()).into());
        }
        heap.check_allocation(self.z.len(), 1)?;
        let mut taken = vec![0u8; self.z.len()];
        let mut line = VecDeque::new();
        let mut work = 0usize;
        for (index, &level) in self.levels.iter().enumerate() {
            if !level.is_finite() {
                continue;
            }
            heap.check_numerical_limits()?;
            taken.fill(0);
            let mut take = |heap: &Heap,
                            cell: Cell,
                            entry: Option<(Vertex, bool)>|
             -> Result<Option<Segment>, EvalError> {
                work += 1;
                if work.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                let mask = &mut taken[cell.0 + cell.1 * self.x.len()];
                if *mask == 3 {
                    return Ok(None);
                }
                for (slot, segment) in self.segments(cell, level, atom)?.into_iter().enumerate() {
                    if *mask & (1 << slot) != 0 {
                        continue;
                    }
                    let Some(mut points) = segment else {
                        *mask |= 1 << slot;
                        continue;
                    };
                    if let Some((v, horizontal)) = entry {
                        let matches = |p: Vertex| if horizontal { p.1 == v.1 } else { p.0 == v.0 };
                        if !matches(points[0]) {
                            if !matches(points[1]) {
                                continue;
                            }
                            points.swap(0, 1);
                        }
                    }
                    *mask |= 1 << slot;
                    return Ok(Some(points));
                }
                Ok(None)
            };
            for i in 0..self.x.len() - 1 {
                for j in 0..self.y.len() - 1 {
                    while let Some([first, last]) = take(heap, (i, j), None)? {
                        line.clear();
                        line.extend([first, last]);
                        for (tail, mut end) in [(true, last), (false, first)] {
                            let mut cell = (i, j);
                            while let Some((next, horizontal)) = self.neighbor(cell, end) {
                                let Some([_, far]) = take(heap, next, Some((end, horizontal)))?
                                else {
                                    break;
                                };
                                if tail {
                                    if line.len() <= self.max_segments {
                                        line.push_back(far);
                                    }
                                } else {
                                    if line.len() > self.max_segments {
                                        line.pop_back();
                                    }
                                    line.push_front(far);
                                }
                                end = far;
                                cell = next;
                            }
                        }
                        if line.len() > self.max_segments {
                            warn(
                                heap,
                                interner,
                                &format!(
                                    "contour(): circular/long seglist -- set options(\"max.contour.segments\") > {}?",
                                    self.max_segments
                                ),
                            )?;
                        }
                        emit(heap, interner, index, line.make_contiguous())?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn lines(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        atom: f64,
        warn: impl FnMut(&mut Heap, &mut SymbolInterner, &str) -> Result<(), RSignal>,
    ) -> EvalResult {
        let mut result = Vec::new();
        let roots = heap.eval.eval_roots.frame();
        self.walk(
            heap,
            atom,
            interner,
            warn,
            |heap, interner, index, points| {
                heap.check_allocation(points.len(), 16)?;
                let level = heap.alloc(RObject::Real(vec![self.levels[index]]));
                let x = heap.alloc(RObject::Real(points.iter().map(|p| p.0).collect()));
                let y = heap.alloc(RObject::Real(points.iter().map(|p| p.1).collect()));
                let values =
                    named_list(heap, interner, vec![("level", level), ("x", x), ("y", y)])?;
                roots.protect(values);
                result.push(values);
                Ok(())
            },
        )?;
        Ok(heap.alloc(RObject::List(result)))
    }

    pub fn draw(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        atom: f64,
        args: &[ValueId],
        warn: impl FnMut(&mut Heap, &mut SymbolInterner, &str) -> Result<(), RSignal>,
    ) -> EvalResult {
        let [
            _,
            _,
            _,
            _,
            labels,
            labcex,
            drawlabels,
            method,
            vfont,
            col,
            lty,
            lwd,
            ..,
        ] = args
        else {
            return Err(EvalError::TypeError("too few arguments").into());
        };
        let styles = LineStyles::new(heap, interner, Some(*lty), Some(*lwd))?;
        let show = first_real(heap, *drawlabels)? != 0.;
        let method = first_real(heap, *method)? as i32;
        let mut occupied = Vec::new();
        let size = heap
            .graphics
            .query("ps")
            .and_then(|v| match v {
                r_core::graphics::layout::ParValue::Real(v) => v.first().copied(),
                r_core::graphics::layout::ParValue::Integer(v) => v.first().map(|&n| n as f64),
                _ => None,
            })
            .unwrap_or(12.)
            * first_real(heap, *labcex)?;
        if show && *vfont != ValueId::NIL {
            return Err(EvalError::TypeError(
                "Hershey font metrics are not supported by the portable device",
            )
            .into());
        }
        if !heap.graphics.frame_started() {
            return Err(EvalError::TypeError("plot.new has not been called yet").into());
        }
        heap.graphics.begin_drawing();
        let device = heap.graphics.current_device_number();
        self.walk(
            heap,
            atom,
            interner,
            warn,
            |heap, interner, index, points| {
                // A warning handler can close or change the current device.
                if heap.graphics.current_device_number() != device || !heap.graphics.frame_started()
                {
                    return Err(EvalError::TypeError("invalid graphics state").into());
                }
                let color = line_color(heap, interner, Some(*col), index);
                let stroke = stroke_with_line_style(
                    heap,
                    color,
                    styles.width(index).filter(|v| v.is_finite()),
                    styles.line_type(index),
                );
                let mut commands = Vec::new();
                let mut label = None;
                let device = points
                    .iter()
                    .map(|&(x, y)| heap.graphics.user_to_device(x, y))
                    .collect::<Vec<_>>();
                let mut gap = None;
                if show
                    && size.is_finite()
                    && size > 0.
                    && device.iter().all(|(x, y)| x.is_finite() && y.is_finite())
                {
                    let text = match heap.object(*labels) {
                        Some(RObject::String(v)) if !v.is_empty() => {
                            interner.string_text(v[index % v.len()]).to_owned()
                        }
                        _ => r_core::print::format_real(self.levels[index]),
                    };
                    let text = format!(" {text} ");
                    let layout = LabelLayout::new(heap, &text, size);
                    if let Some(placement) =
                        layout.place(heap, method, points, &device, &mut occupied)?
                    {
                        gap = placement.gap;
                        label = Some(DrawOperation::Text {
                            text,
                            position: placement.position,
                            params: PlotParameters {
                                font_size: size as f32,
                                text_color: color,
                                dpi: 72.,
                                text_anchor: TextAnchor::Middle,
                                text_angle: placement.angle,
                                font_family: Some(layout.family),
                                ..Default::default()
                            },
                        });
                    }
                }
                let mut pen_up = true;
                for (i, &(x, y)) in device.iter().enumerate() {
                    if let Some((start, end, from, to)) = gap {
                        if i > start && i < end {
                            continue;
                        }
                        if i == end {
                            commands.push(PathCommand::LineTo(from.0, from.1));
                            commands.push(PathCommand::MoveTo(to.0, to.1));
                        }
                    }
                    if !x.is_finite() || !y.is_finite() {
                        pen_up = true;
                        continue;
                    }
                    commands.push(if pen_up {
                        PathCommand::MoveTo(x, y)
                    } else {
                        PathCommand::LineTo(x, y)
                    });
                    pen_up = false;
                }
                if !commands.is_empty() {
                    heap.graphics.scene_mut().push(DrawOperation::Path(Path {
                        commands,
                        stroke,
                        anti_alias: true,
                        ..Default::default()
                    }));
                }
                if let Some(text) = label {
                    heap.graphics.scene_mut().push(text);
                }
                Ok(())
            },
        )?;
        heap.eval.visible = false;
        Ok(ValueId::NIL)
    }
}

use r_graphics_engine::afm::{PostScriptFamily, postscript_dimensions};
type DevicePoint = (f32, f32);
struct Placement {
    position: Point,
    angle: f32,
    gap: Option<(usize, usize, DevicePoint, DevicePoint)>,
}

struct LabelLayout {
    family: PostScriptFamily,
    width: f32,
    height: f32,
    limits: [f64; 4],
}

impl LabelLayout {
    fn new(heap: &Heap, text: &str, size: f64) -> Self {
        use r_core::graphics::layout::ParValue;
        let family = match heap.graphics.query("family") {
            Some(ParValue::String(name)) => PostScriptFamily::parse(&name),
            _ => None,
        }
        .unwrap_or(PostScriptFamily::Helvetica);
        let limits = match heap.graphics.query("usr") {
            Some(ParValue::Real(vals)) => vals.try_into().unwrap_or([0., 1., 0., 1.]),
            _ => [0., 1., 0., 1.],
        };
        let (width, height) =
            postscript_dimensions(text, family, Default::default(), size.round(), true);
        Self {
            family,
            width: width as f32,
            height: height as f32,
            limits,
        }
    }

    fn edge(&self, (x, y): Vertex) -> f64 {
        let [left, right, bottom, top] = self.limits;
        (x - left).min(right - x).min(y - bottom).min(top - y)
    }

    fn place(
        &self,
        heap: &Heap,
        method: i32,
        user: &[Vertex],
        device: &[DevicePoint],
        occupied: &mut Vec<[f32; 4]>,
    ) -> Result<Option<Placement>, EvalError> {
        let last = device.len() - 1;
        let start = self.edge(user[0]) < self.edge(user[last]);
        if method == 1 {
            let (x, y) = device[if start { 0 } else { last }];
            return Ok(Some(Placement {
                position: Point {
                    x,
                    y: y + self.height * 0.5,
                },
                angle: 0.,
                gap: None,
            }));
        }
        if self.width <= 0. || !self.width.is_finite() {
            return Ok(None);
        }
        let plot = heap.graphics.layout.regions().plot.map(|v| v as f32);
        let mut best = None;
        let mut lowest = f64::INFINITY;
        let mut work = 0usize;
        // Each candidate gap starts at a contour vertex. The flattest
        // method minimizes GNU's running-gradient variance; the edge method
        // scans inward only from the endpoint nearest the plot boundary.
        for i in 0..if method == 2 { 1 } else { last } {
            let mut gradient = 0.;
            let mut squares = 0.;
            let reverse = method == 2 && !start;
            let a = if reverse { last } else { i };
            let mut reached = false;
            for n in 1..=last - i {
                if method == 3 && i + n == last {
                    break;
                }
                work += 1;
                if work.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
                let b = if reverse { last - n } else { i + n };
                if !reverse {
                    let dx = user[b].0 - user[b - 1].0;
                    gradient += (user[b].1 - user[b - 1].1) / if dx == 0. { 1. } else { dx };
                    squares += gradient * gradient;
                }
                let lo = a.min(b);
                let hi = a.max(b);
                let p = device[lo];
                let q = device[hi];
                let length = (q.0 - p.0).hypot(q.1 - p.1);
                if length < self.width {
                    continue;
                }
                reached = true;
                let variance = (squares - gradient * gradient / n as f64) / n as f64;
                if variance >= lowest {
                    break;
                }
                let ux = (q.0 - p.0) / length;
                let uy = (q.1 - p.1) / length;
                let offset = if self.edge(user[lo]) < self.edge(user[hi]) {
                    0.
                } else {
                    length - self.width
                };
                let from = (p.0 + offset * ux, p.1 + offset * uy);
                let to = (from.0 + self.width * ux, from.1 + self.width * uy);
                let x = (from.0 + to.0) * 0.5;
                let y = (from.1 + to.1) * 0.5;
                let dx = (ux.abs() * self.width + uy.abs() * self.height) * 0.5;
                let dy = (ux.abs() * self.height + uy.abs() * self.width) * 0.5;
                let rect = [x - dx, y - dy, x + dx, y + dy];
                if rect[0] < plot[0]
                    || rect[1] < plot[1]
                    || rect[2] > plot[2]
                    || rect[3] > plot[3]
                    || occupied.iter().any(|r| {
                        r[0] < rect[2] && rect[0] < r[2] && r[1] < rect[3] && rect[1] < r[3]
                    })
                {
                    break;
                }
                let dir = if ux > 0. { 1. } else { -1. };
                best = Some((
                    Placement {
                        position: Point {
                            x: x - uy * dir * self.height * 0.5,
                            y: y + ux * dir * self.height * 0.5,
                        },
                        angle: (-uy * dir).atan2(ux * dir).to_degrees(),
                        gap: Some((lo, hi, from, to)),
                    },
                    rect,
                ));
                lowest = variance;
                break;
            }
            if !reached || lowest == 0. {
                break;
            }
        }
        Ok(best.map(|(placement, rect)| {
            occupied.push(rect);
            placement
        }))
    }
}
