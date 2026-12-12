//! graphics/src/plot.c C_symbols. Dimensions are column-major, while
//! physical extents use the portable device's 72 raster units per inch.
use super::*;

fn reals(heap: &Heap, id: ValueId) -> Result<&[f64], EvalError> {
    match heap.object(id) {
        Some(RObject::Real(v)) => Ok(v),
        _ => Err(EvalError::TypeError("invalid symbol parameter vector")),
    }
}
fn range(data: &[f64]) -> (f64, f64) {
    data.iter()
        .filter(|v| v.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        })
}
fn palette(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut id: ValueId,
    env: ValueId,
) -> Result<Vec<Color>, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    if matches!(
        heap.object(id),
        Some(RObject::Real(_) | RObject::Logical(_))
    ) {
        id = roots.protect(coercion::coerce_integer(heap, interner, id, env)?);
    }
    let len = r_core::prim::vector_length(heap, id).unwrap_or(0);
    if len == 0 {
        return Ok(vec![TRANSPARENT]);
    }
    heap.check_allocation(len, size_of::<Color>())?;
    let mut colors = Vec::new();
    colors
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("cannot allocate color vector"))?;
    for i in 0..len {
        let [r, g, b, a] = r_graphics::color_channels(heap, interner, id, i)?.map(|v| v as u8);
        colors.push(Color { r, g, b, a });
    }
    Ok(colors)
}
pub(super) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    v: &[ValueId],
    env: ValueId,
) -> EvalResult {
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    if v.len() < 7 {
        return Err(EvalError::TypeError("too few arguments").into());
    }
    let device = heap.graphics.current_device_number();
    let roots = heap.eval.eval_roots.frame();
    let mut ids = [v[0], v[1], v[3]];
    for id in &mut ids {
        if !matches!(heap.object(*id), Some(RObject::Real(_))) {
            *id = roots.protect(coercion::coerce_double(heap, interner, *id, Some(env))?);
        }
    }
    let [x, y, data] = ids;
    let n = reals(heap, x)?.len();
    if n == 0 {
        return Err(EvalError::TypeError("invalid symbol coordinates").into());
    }
    let len = reals(heap, data)?.len();
    let (rows, cols) =
        match get_attrib(heap, interner, v[3], "dim").and_then(|dim| heap.object(dim)) {
            Some(RObject::Integer(d)) => match d.as_slice() {
                [r, c] if *r > 0 && *c > 0 => (*r as usize, *c as usize),
                [r] if *r > 0 => (*r as usize, 1),
                _ => (0, 0),
            },
            _ => (len, 1),
        };
    if len == 0 || rows.checked_mul(cols) != Some(len) {
        return Err(EvalError::TypeError("invalid symbol parameter vector").into());
    }
    if rows != n || rows != reals(heap, y)?.len() {
        return Err(EvalError::TypeError("x/y/parameter length mismatch").into());
    }
    let inches = first_real(heap, v[4]).unwrap_or(0.);
    let bg = palette(heap, interner, v[5], env)?;
    let fg = palette(heap, interner, v[6], env)?;
    let kind = first_as_integer(heap, v[2]);
    let invalid = match kind {
        1 if cols != 1 => Some("invalid circles data"),
        2 if cols != 1 => Some("invalid squares data"),
        3 if cols != 2 => Some("invalid rectangles data (need 2 columns)"),
        4 if cols < 3 => Some("invalid stars data"),
        5 if !matches!(cols, 3 | 4) => Some("invalid thermometers data (need 3 or 4 columns)"),
        6 if cols != 5 => Some("invalid 'boxplots' data (need 5 columns)"),
        1..=6 => None,
        _ => Some("invalid symbol type"),
    };
    if let Some(msg) = invalid {
        return Err(EvalError::TypeError(msg).into());
    }
    let (sizes, err) = match kind {
        5 => {
            let (lo, hi) = range(&reals(heap, data)?[2 * n..3 * n]);
            let col = if cols == 4 { "3:4" } else { "3" };
            if lo > hi {
                return Err(
                    EvalError::Condition(format!("invalid 'thermometers[, {col}]'")).into(),
                );
            }
            if lo < 0. || hi > 1. {
                conditions::signal_warning(
                    heap,
                    interner,
                    &format!("'thermometers[, {col}]' not in [0,1] -- may look funny"),
                    env,
                )?;
            }
            (2 * n, "invalid 'thermometers[, 1:2]'")
        }
        6 => {
            if reals(heap, data)?[4 * n..]
                .iter()
                .any(|&value| !value.is_nan() && !(0.0..=1.0).contains(&value))
            {
                conditions::signal_warning(
                    heap,
                    interner,
                    "'boxplots[, 5]' outside [0,1] -- may look funny",
                    env,
                )?;
            }
            (4 * n, "invalid 'boxplots[, 1:4]'")
        }
        _ => (len, "invalid symbol parameter"),
    };
    let (lo, hi) = range(&reals(heap, data)?[..sizes]);
    if lo < 0. || lo > hi {
        return Err(EvalError::TypeError(err).into());
    }
    if !heap.graphics.frame_started() || heap.graphics.current_device_number() != device {
        return Err(EvalError::TypeError("graphics device changed during coercion").into());
    }
    let (sx, sy) = if inches > 0. && inches.is_finite() {
        let scale = if hi > 0. { 72. * inches / hi } else { 0. };
        (scale, scale)
    } else {
        let Some(r_core::graphics::layout::ParValue::Real(usr)) = heap.graphics.query("usr") else {
            return Err(EvalError::TypeError("invalid user coordinates").into());
        };
        let [l, t, r, b] = heap.graphics.layout.regions().plot;
        (
            (r - l) / (usr[1] - usr[0]).abs(),
            (b - t) / (usr[3] - usr[2]).abs(),
        )
    };
    heap.graphics.begin_drawing();
    for i in 0..n {
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        let (cx, cy) = heap
            .graphics
            .user_to_device(reals(heap, x)?[i], reals(heap, y)?[i]);
        if !cx.is_finite() || !cy.is_finite() {
            continue;
        }
        let values = reals(heap, data)?;
        let p = |j: usize| values[i + j * n];
        if kind != 4 && (0..cols).any(|j| !p(j).is_finite()) {
            continue;
        }
        let fill = bg[i % bg.len()];
        let stroke = r_graphics::par_stroke(heap, fg[i % fg.len()]);
        let mut paths = Vec::new();
        let shape = match kind {
            1 => {
                let r = (p(0) * sx) as f32;
                Path::circle(cx, cy, if r == 0. { 1. } else { r })
            }
            4 => {
                heap.check_allocation(cols + 1, size_of::<PathCommand>())?;
                let mut commands = Vec::new();
                commands
                    .try_reserve_exact(cols + 1)
                    .map_err(|_| EvalError::TypeError("cannot allocate star"))?;
                for j in 0..cols {
                    let r = if p(j).is_finite() { p(j) * sx } else { 0. };
                    let (sin, cos) = (std::f64::consts::TAU * j as f64 / cols as f64).sin_cos();
                    let (u, w) = (cx + (r * cos) as f32, cy - (r * sin) as f32);
                    commands.push(if j == 0 {
                        PathCommand::MoveTo(u, w)
                    } else {
                        PathCommand::LineTo(u, w)
                    });
                }
                commands.push(PathCommand::Close);
                Path {
                    commands,
                    anti_alias: true,
                    ..Path::default()
                }
            }
            _ => {
                let w = (sx * p(0)) as f32;
                let h = if kind == 2 { w } else { (sy * p(1)) as f32 };
                let (l, t, r, b) = (cx - w / 2., cy - h / 2., cx + w / 2., cy + h / 2.);
                let mut lines = Vec::new();
                if kind == 5 {
                    let a = b - h * p(2).clamp(0., 1.) as f32;
                    let z = if cols == 4 {
                        b - h * p(3).clamp(0., 1.) as f32
                    } else {
                        b
                    };
                    paths.push(Path {
                        fill: stroke.color,
                        stroke: stroke.clone(),
                        ..Path::rect(l, a.min(z), w, (a - z).abs())
                    });
                    lines.extend([
                        PathCommand::MoveTo(l, cy),
                        PathCommand::LineTo(l - w / 4., cy),
                        PathCommand::MoveTo(r, cy),
                        PathCommand::LineTo(r + w / 4., cy),
                    ]);
                } else if kind == 6 {
                    let median = b - h * p(4) as f32;
                    lines.extend([
                        PathCommand::MoveTo(l, median),
                        PathCommand::LineTo(r, median),
                        PathCommand::MoveTo(cx, b),
                        PathCommand::LineTo(cx, b + (sy * p(2)) as f32),
                        PathCommand::MoveTo(cx, t),
                        PathCommand::LineTo(cx, t - (sy * p(3)) as f32),
                    ]);
                }
                if !lines.is_empty() {
                    paths.push(Path {
                        commands: lines,
                        stroke: stroke.clone(),
                        anti_alias: true,
                        ..Path::default()
                    });
                }
                Path::rect(l, t, w, h)
            }
        };
        for path in std::iter::once(Path {
            fill,
            stroke,
            ..shape
        })
        .chain(paths)
        {
            if !path.commands.iter().all(|c| match c {
                PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => {
                    x.is_finite() && y.is_finite()
                }
                PathCommand::CubicTo(a, b, c, d, x, y) => {
                    [*a, *b, *c, *d, *x, *y].into_iter().all(f32::is_finite)
                }
                PathCommand::Close => true,
                _ => false,
            }) {
                return Err(EvalError::TypeError("invalid symbol coordinates").into());
            }
            heap.graphics.scene_mut().push(DrawOperation::Path(path));
            if heap.graphics.scene().overflowed() {
                return Err(
                    EvalError::TypeError("retained graphics scene exceeds byte limit").into(),
                );
            }
        }
    }
    Ok(ValueId::NIL)
}
