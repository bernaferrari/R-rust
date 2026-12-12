//! Registered graphics/src/plot.c operations taking already evaluated arguments.
mod dend;
mod registered;
mod spline;
mod symbols;
use super::*;
use r_graphics_engine::{Color, DrawOperation, Path, PathCommand};
const TRANSPARENT: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 0,
};

fn color(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut id: ValueId,
    env: ValueId,
    foreground: bool,
) -> Result<Color, RSignal> {
    let roots = heap.eval.eval_roots.frame();
    if r_core::prim::vector_length(heap, id).unwrap_or(0) == 0 {
        if !foreground {
            return Ok(TRANSPARENT);
        }
        let Some(r_core::graphics::layout::ParValue::String(s)) = heap.graphics.query("fg") else {
            return Ok(Color::BLACK);
        };
        id = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string(&s)])));
    }
    if matches!(
        heap.object(id),
        Some(RObject::Real(_) | RObject::Logical(_))
    ) {
        id = roots.protect(coercion::coerce_integer(heap, interner, id, env)?);
    }
    let [r, g, b, a] = r_graphics::color_channels(heap, interner, id, 0)?.map(|c| c as u8);
    Ok(Color { r, g, b, a })
}

pub(super) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    symbol: &str,
    v: &[ValueId],
    rest: ValueId,
    env: ValueId,
) -> EvalResult {
    let device = heap.graphics.current_device_number();
    let op = match (symbol, v) {
        ("C_text" | "C_mtext" | "C_title" | "C_arrows" | "C_raster", _) => {
            return registered::draw(heap, interner, symbol, v, rest, env);
        }
        ("C_dend" | "C_dendwindow", _) => {
            return dend::draw(heap, interner, symbol == "C_dendwindow", v, rest, env);
        }
        ("C_xspline", _) => return spline::draw(heap, interner, v, env),
        ("C_symbols", _) => return symbols::draw(heap, interner, v, env),
        ("C_clip", [x1, x2, y1, y2, ..]) => {
            let mut limits = [0.; 4];
            for (i, id) in [*x1, *x2, *y1, *y2].into_iter().enumerate() {
                let value = first_real(heap, id).unwrap_or(f64::NAN);
                if !value.is_finite()
                    || matches!(heap.object(id),Some(RObject::Logical(s)) if s.first()==Some(&i32::MIN))
                {
                    return Err(EvalError::Condition(format!(
                        "invalid '{}' argument",
                        ["x1", "x2", "y1", "y2"][i]
                    ))
                    .into());
                }
                limits[i] = value;
            }
            let (x, y) = heap.graphics.user_to_device(limits[0], limits[2]);
            let (u, w) = heap.graphics.user_to_device(limits[1], limits[3]);
            if ![x, y, u, w].into_iter().all(f32::is_finite) {
                return Err(EvalError::TypeError("invalid clipping region").into());
            }
            DrawOperation::Clip(Some([x.min(u), y.min(w), x.max(u), y.max(w)]))
        }
        ("C_erase", [id, ..]) => {
            let fill = color(heap, interner, *id, env, false)?;
            let (w, h) = heap.graphics.scene().dimensions();
            DrawOperation::Path(Path {
                fill,
                ..Path::rect(0., 0., w as f32, h as f32)
            })
        }
        ("C_path", [_, _, _, _, _, _, _, ..]) => path(heap, interner, v, env)?,
        ("C_path" | "C_clip" | "C_erase", _) => {
            return Err(EvalError::TypeError("too few arguments").into());
        }
        _ => {
            return Err(EvalError::Condition(format!(
                "registered native routine graphics::{symbol} is not wired"
            ))
            .into());
        }
    };
    if heap.graphics.current_device_number() != device {
        return Err(EvalError::TypeError("graphics device changed during coercion").into());
    }
    heap.graphics.begin_drawing();
    heap.graphics.scene_mut().push(op);
    if heap.graphics.scene().overflowed() {
        return Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
    }
    Ok(ValueId::NIL)
}

fn path(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    v: &[ValueId],
    env: ValueId,
) -> Result<DrawOperation, RSignal> {
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let roots = heap.eval.eval_roots.frame();
    let mut xy = [v[0], v[1]];
    for id in &mut xy {
        if !matches!(heap.object(*id), Some(RObject::Real(_))) {
            *id = roots.protect(coercion::coerce_double(heap, interner, *id, Some(env))?);
        }
    }
    let fill = color(heap, interner, v[4], env, false)?;
    let border = color(heap, interner, v[5], env, true)?;
    let stroke = r_graphics::path_stroke(heap, interner, border, v[6])?;
    let (Some(RObject::Real(x)), Some(RObject::Real(y)), Some(RObject::Integer(n))) =
        (heap.object(xy[0]), heap.object(xy[1]), heap.object(v[2]))
    else {
        return Err(EvalError::TypeError("invalid path coordinates").into());
    };
    let total = n
        .iter()
        .try_fold(0usize, |len, &k| len.checked_add(usize::try_from(k).ok()?));
    if total != Some(x.len()) || y.len() != x.len() {
        return Err(EvalError::TypeError("invalid path lengths").into());
    }
    match first_as_integer(heap, v[3]) {
        1 => (),
        2 if fill.a == 0 => (),
        2 => {
            return Err(EvalError::TypeError(
                "even-odd fills are unavailable on this graphics device",
            )
            .into());
        }
        _ => return Err(EvalError::TypeError("Invalid fill rule for graphics path").into()),
    }
    let count = x.len().saturating_add(n.len());
    heap.check_allocation(count, size_of::<PathCommand>())?;
    let mut commands = Vec::new();
    commands
        .try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("cannot allocate path"))?;
    let mut points = x.iter().zip(y);
    for &len in n {
        if len == 0 {
            continue;
        }
        for (i, (&x, &y)) in points.by_ref().take(len as usize).enumerate() {
            let (x, y) = heap.graphics.user_to_device(x, y);
            if !x.is_finite() || !y.is_finite() {
                return Err(EvalError::TypeError("invalid 'x' or 'y' (in 'GPath')").into());
            }
            commands.push(if i == 0 {
                PathCommand::MoveTo(x, y)
            } else {
                PathCommand::LineTo(x, y)
            });
        }
        commands.push(PathCommand::Close);
    }
    Ok(DrawOperation::Path(Path {
        commands,
        fill,
        stroke,
        anti_alias: true,
    }))
}
