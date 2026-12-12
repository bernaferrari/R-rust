//! Registered graphics grid adapters, following graphics/src/plot3d.c.
//! Evaluate every operand before coercion. The retained scene owns only
//! device coordinates and colors, never handles into the R heap.
pub(super) mod perspective;
use super::*;
use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};

const TRANSPARENT: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 0,
};

fn reals(heap: &Heap, id: ValueId) -> Result<&[f64], EvalError> {
    match heap.object(id) {
        Some(RObject::Real(data)) => Ok(data),
        _ if id == ValueId::NIL => Ok(&[]),
        _ => Err(EvalError::TypeError("numeric argument expected")),
    }
}

fn dimensions(heap: &Heap, interner: &SymbolInterner, z: ValueId, nx: usize, ny: usize) -> bool {
    let dims = get_attrib(heap, interner, z, "dim").and_then(|v| heap.object(v));
    matches!(dims, Some(RObject::Integer(d)) if d.len() == 2 && d[0] as usize == nx && d[1] as usize == ny)
        && nx
            .checked_mul(ny)
            .is_some_and(|n| r_core::prim::vector_length(heap, z) == Some(n))
}

fn ascending(v: &[f64]) -> bool {
    v.iter().all(|x| x.is_finite()) && v.windows(2).all(|w| w[0] < w[1])
}

pub(super) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    rest: ValueId,
    caller_env: ValueId,
    symbol: &str,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(rest);
    roots.protect(caller_env);
    let args =
        r_core::prim::eval_args_up_to_rooted(heap, interner, rest, caller_env, usize::MAX, &roots)?;
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    if symbol == "C_plotXY" {
        return r_graphics::plot_xy_external(heap, interner, &args, caller_env);
    }
    let filled = symbol == "C_filledcontour";
    let expected = if filled { 5 } else { 4 };
    if args.len() != expected {
        return Err(EvalError::TypeError("wrong argument count").into());
    }
    let device = heap.graphics.current_device_number();
    let real = |heap: &mut Heap, interner: &mut SymbolInterner, value| -> EvalResult {
        if value == ValueId::NIL || matches!(heap.object(value), Some(RObject::Real(_))) {
            return Ok(value);
        }
        Ok(roots.protect(coercion::coerce_double(
            heap,
            interner,
            value,
            Some(caller_env),
        )?))
    };
    let x = real(heap, interner, args[0])?;
    let y = real(heap, interner, args[1])?;
    let nx = reals(heap, x)?.len();
    let ny = reals(heap, y)?.len();
    let (z, levels) = if filled {
        if nx < 2 || ny < 2 {
            return Err(EvalError::TypeError("insufficient 'x' or 'y' values").into());
        }
        if !dimensions(heap, interner, args[2], nx, ny) {
            return Err(EvalError::TypeError("dimension mismatch").into());
        }
        let z = real(heap, interner, args[2])?;
        let levels = real(heap, interner, args[3])?;
        if reals(heap, levels)?.is_empty() {
            return Err(EvalError::TypeError("no contour values").into());
        }
        (z, Some(levels))
    } else {
        let z = roots.protect(coercion::coerce_integer(
            heap, interner, args[2], caller_env,
        )?);
        let count = nx.saturating_sub(1).checked_mul(ny.saturating_sub(1));
        if !matches!(heap.object(z),Some(RObject::Integer(v)) if Some(v.len()) == count) {
            return Err(EvalError::TypeError("dimension mismatch").into());
        }
        (z, None)
    };
    let mut col = args[expected - 1];
    if matches!(
        heap.object(col),
        Some(RObject::Real(_) | RObject::Logical(_))
    ) {
        col = roots.protect(coercion::coerce_integer(heap, interner, col, caller_env)?);
    }
    let n = r_core::prim::vector_length(heap, col).unwrap_or(0);
    let _budget = heap.reserve_diagnostic(n.saturating_mul(size_of::<Color>()))?;
    let mut colors = Vec::new();
    colors
        .try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("cannot allocate color vector"))?;
    for k in 0..n {
        let [r, g, b, a] = r_graphics::color_channels(heap, interner, col, k)?.map(|v| v as u8);
        colors.push(Color { r, g, b, a });
    }
    if colors.is_empty() {
        colors.push(TRANSPARENT);
    }
    if let Some(levels) = levels {
        if !ascending(reals(heap, x)?) || !ascending(reals(heap, y)?) {
            return Err(EvalError::TypeError("invalid x / y values or limits").into());
        }
        if !ascending(reals(heap, levels)?) {
            return Err(EvalError::TypeError(
                "invalid contour levels: must be strictly increasing",
            )
            .into());
        }
        if nx.checked_mul(ny) != Some(reals(heap, z)?.len()) {
            return Err(EvalError::TypeError("dimension mismatch").into());
        }
    }
    if !heap.graphics.frame_started() || heap.graphics.current_device_number() != device {
        return Err(EvalError::TypeError("graphics device changed during coercion").into());
    }
    heap.graphics.begin_drawing();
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
    let clip = Some(heap.graphics.layout.regions().plot.map(|v| v as f32));
    if previous != clip {
        heap.graphics.scene_mut().push(DrawOperation::Clip(clip));
    }
    let result = Grid {
        x,
        y,
        z,
        levels,
        colors,
    }
    .render(heap);
    if previous != clip {
        heap.graphics
            .scene_mut()
            .push(DrawOperation::Clip(previous));
    }
    result?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

struct Grid {
    x: ValueId,
    y: ValueId,
    z: ValueId,
    levels: Option<ValueId>,
    colors: Vec<Color>,
}

impl Grid {
    fn render(&self, heap: &mut Heap) -> Result<(), EvalError> {
        let nx = reals(heap, self.x)?.len();
        let ny = reals(heap, self.y)?.len();
        for i in 1..nx {
            for j in 1..ny {
                let k = i - 1 + (j - 1) * (nx - 1);
                if k.is_multiple_of(1024) {
                    heap.check_numerical_limits()?;
                }
                let x = reals(heap, self.x)?;
                let y = reals(heap, self.y)?;
                let corners = [
                    (x[i - 1], y[j - 1]),
                    (x[i], y[j - 1]),
                    (x[i], y[j]),
                    (x[i - 1], y[j]),
                ];
                if let Some(levels) = self.levels {
                    let z = reals(heap, self.z)?;
                    let p = i - 1 + (j - 1) * nx;
                    let heights = [z[p], z[p + 1], z[p + 1 + nx], z[p + nx]];
                    let low = heights.into_iter().fold(f64::INFINITY, f64::min);
                    let high = heights.into_iter().fold(f64::NEG_INFINITY, f64::max);
                    let breaks = reals(heap, levels)?;
                    let start = breaks.partition_point(|&v| v < low).saturating_sub(1);
                    let end = breaks.partition_point(|&v| v <= high).min(breaks.len() - 1);
                    for band in start..end {
                        if band % 1024 == 1023 {
                            heap.check_numerical_limits()?;
                        }
                        let breaks = reals(heap, levels)?;
                        let fill = self.colors[band % self.colors.len()];
                        let mut vertices = [(0., 0.); 8];
                        let n = polygon(
                            &mut vertices,
                            corners,
                            heights,
                            breaks[band],
                            breaks[band + 1],
                        );
                        if n >= 3 {
                            paint(heap, &vertices[..n], fill)?;
                        }
                    }
                } else if let Some(RObject::Integer(values)) = heap.object(self.z)
                    && let Some(&fill) = self.colors.get(values[k] as usize)
                {
                    paint(heap, &corners, fill)?;
                }
            }
        }
        Ok(())
    }
}

// FindPolygonVertices visits the bottom, right, top and left edges. Each
// contributes at most two cut points, even when a corner is infinite.
type Point = (f64, f64);
fn polygon(
    out: &mut [Point; 8],
    corners: [Point; 4],
    heights: [f64; 4],
    low: f64,
    high: f64,
) -> usize {
    let mut n = 0;
    let mut add = |p| {
        out[n] = p;
        n += 1;
    };
    for i in 0..4 {
        let j = (i + 1) % 4;
        let (a, b) = (heights[i], heights[j]);
        let (p, q) = (corners[i], corners[j]);
        let cut = |level: f64| {
            let fraction = (a - level) / (a - b);
            (p.0 + fraction * (q.0 - p.0), p.1 + fraction * (q.1 - p.1))
        };
        let back = |level: f64| {
            let fraction = (b - level) / (b - a);
            (q.0 - fraction * (q.0 - p.0), q.1 - fraction * (q.1 - p.1))
        };
        if a > b {
            if b > high || a < low {
                continue;
            }
            add(if a < high {
                p
            } else if a.is_infinite() {
                q
            } else {
                cut(high)
            });
            if b.is_infinite() {
                add(p)
            } else if b <= low {
                add(back(low))
            }
        } else if a < b {
            if b < low || a > high {
                continue;
            }
            add(if a > low {
                p
            } else if a.is_infinite() {
                q
            } else {
                cut(low)
            });
            if b.is_infinite() {
                add(p)
            } else if b >= high {
                add(back(high))
            }
        } else if low <= a && a <= high {
            add(p)
        }
    }
    n
}

fn paint(heap: &mut Heap, points: &[Point], fill: Color) -> Result<(), EvalError> {
    paint_with_border(heap, points, fill, r_graphics_engine::Stroke::default())
}

fn paint_with_border(
    heap: &mut Heap,
    points: &[Point],
    fill: Color,
    stroke: r_graphics_engine::Stroke,
) -> Result<(), EvalError> {
    if fill.a == 0 && stroke.color.a == 0 {
        return Ok(());
    }
    let mut commands = Vec::with_capacity(points.len() + 1);
    for &(x, y) in points {
        let (x, y) = heap.graphics.user_to_device(x, y);
        if !x.is_finite() || !y.is_finite() {
            return Ok(());
        }
        commands.push(if commands.is_empty() {
            PathCommand::MoveTo(x, y)
        } else {
            PathCommand::LineTo(x, y)
        });
    }
    commands.push(PathCommand::Close);
    heap.graphics.scene_mut().push(DrawOperation::Path(Path {
        commands,
        fill,
        anti_alias: true,
        stroke,
    }));
    if heap.graphics.scene().overflowed() {
        return Err(EvalError::TypeError(
            "retained graphics scene exceeds byte limit",
        ));
    }
    Ok(())
}
