/*
 * FIG : Facility for Interactive Generation of figures
 * Copyright (c) 1985-1988 by Supoj Sutanthavibul
 * Parts Copyright (c) 1989-2002 by Brian V. Smith
 * Parts Copyright (c) 1991 by Paul King
 *
 * Any party obtaining a copy of these files is granted, free of charge, a
 * full and unrestricted irrevocable, world-wide, paid up, royalty-free,
 * nonexclusive right and license to deal in this software and
 * documentation files (the "Software"), including without limitation the
 * rights to use, copy, modify, merge, publish and/or distribute copies of
 * the Software, and to permit persons who receive copies from any such
 * party to do so, with the only requirement being that this copyright
 * notice remain intact.
 *
 */
// Blanc & Schlick X-splines, as adapted in GNU R src/main/xspline.c.
// All interpolation uses the original 1200 units/inch, independent of
// the device's raster resolution. Point storage is local to this call.
use super::*;
type Point = [f64; 2];
const MAX_POINTS: usize = 25_000;

fn f(num: f64, den: f64) -> f64 {
    let p = 2. * den * den;
    let u = num / den;
    let u2 = u * u;
    u * u2 * (10. - p + (2. * p - 15.) * u + (6. - p) * u2)
}
fn g(u: f64, q: f64) -> f64 {
    u * (q + u * (2. * q + u * (8. - 12. * q + u * (14. * q - 11. + u * (4. - 5. * q)))))
}
fn h(u: f64, q: f64) -> f64 {
    u * (q + u * (2. * q + u * u * (-2. * q - u * q)))
}

struct Segment {
    p: [Point; 4],
    s1: f64,
    s2: f64,
    k: f64,
}
impl Segment {
    fn at(&self, t: f64) -> Point {
        let (k, a, b) = (self.k, self.s1, self.s2);
        let u = t + k + 1.;
        let (w0, w2) = if a < 0. {
            (h(-t, -a), g(t, -a))
        } else {
            let (r, l) = (k + 1. + a, k + 1. - a);
            (
                if u < r { f(u - r, k - r) } else { 0. },
                f(u - l, k + 2. - l),
            )
        };
        let (w1, w3) = if b < 0. {
            (g(1. - t, -b), h(t - 1., -b))
        } else {
            let (r, l) = (k + 2. + b, k + 2. - b);
            (
                f(u - r, k + 1. - r),
                if u > l { f(u - l, k + 3. - l) } else { 0. },
            )
        };
        [0usize, 1].map(|j| {
            (w0 * self.p[0][j] + w1 * self.p[1][j] + w2 * self.p[2][j] + w3 * self.p[3][j])
                / (w0 + w1 + w2 + w3)
        })
    }
    fn step(&self, diag: f64) -> f64 {
        if self.s1 == 0. && self.s2 == 0. {
            return 1.;
        }
        let [x, y] = if self.s1 > 0. { self.at(0.) } else { self.p[1] };
        let [u, v] = if self.s2 > 0. { self.at(1.) } else { self.p[2] };
        let [a, b] = self.at(0.5);
        let (dx, dy, du, dv) = (x - a, y - b, u - a, v - b);
        let product = ((dx * dx + dy * dy) * (du * du + dv * dv)).sqrt();
        let cos = if product == 0. {
            0.
        } else {
            (dx * du + dy * dv) / product
        };
        let distance = ((u - x) * (u - x) + (v - y) * (v - y)).sqrt().min(diag);
        let steps = distance.sqrt() / 2. + ((1. + cos) * 10.).trunc();
        if steps > 5. { 1. / steps } else { 0.2 }
    }
}

fn vertices(
    heap: &mut Heap,
    xy: [&[f64]; 2],
    shape: &[f64],
    open: bool,
    repeat: bool,
) -> Result<Vec<Point>, EvalError> {
    let n = xy[0].len();
    let (w, h) = heap.graphics.scene().dimensions();
    let diag = (w as f64).hypot(h as f64) * 1200. / 72.;
    let mut result = Vec::new();
    let mut add = |pt: Point| -> Result<(), EvalError> {
        if result.len() >= MAX_POINTS {
            return Err(EvalError::TypeError(
                "add_point - reached MAXNUMPTS (25200)",
            ));
        }
        result.push(pt);
        Ok(())
    };
    let count = if !open {
        n
    } else if repeat {
        (n - 1).max(2)
    } else {
        n - 3
    };
    for i in 0..count {
        if i.is_multiple_of(128) {
            heap.check_numerical_limits()?;
        }
        let last = i == count - 1;
        let idx = if !open {
            [(i + n - 1) % n, i, (i + 1) % n, (i + 2) % n]
        } else if repeat {
            let j = i.min(n - 2);
            [j.saturating_sub(1), j, j + 1, (j + 2).min(n - 1)]
        } else {
            [i, i + 1, i + 2, i + 3]
        };
        let segment = Segment {
            p: idx.map(|j| [xy[0][j] * 1200., xy[1][j] * 1200.]),
            s1: shape[idx[1]],
            s2: shape[idx[2]],
            k: if open && repeat && last {
                i.saturating_sub(1) as f64
            } else {
                i as f64
            },
        };
        let step = segment.step(diag);
        let mut t = 0.;
        while t < 1. {
            add(segment.at(t))?;
            t += step;
        }
        if open && last {
            add(if repeat { segment.p[3] } else { segment.at(1.) })?;
        }
    }
    Ok(result)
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
    if v.len() < 8 {
        return Err(EvalError::TypeError("too few arguments").into());
    }
    let device = heap.graphics.current_device_number();
    let roots = heap.eval.eval_roots.frame();
    let mut ids = [v[0], v[1], v[2]];
    for id in &mut ids {
        if !matches!(heap.object(*id), Some(RObject::Real(_))) {
            *id = roots.protect(coercion::coerce_double(heap, interner, *id, Some(env))?);
        }
    }
    let [open, repeat, draw] = [3usize, 4, 5]
        .map(|i| first_as_logical(heap, v[i]).is_some_and(|n| n != 0 && n != i32::MIN));
    let fill = color(heap, interner, v[6], env, false)?;
    let border = color(heap, interner, v[7], env, true)?;
    for (id, name) in [(v[6], "col"), (v[7], "border")] {
        if r_core::prim::vector_length(heap, id).is_some_and(|n| n > 1) {
            conditions::signal_warning(
                heap,
                interner,
                &format!("incorrect length for '{name}' argument"),
                env,
            )?;
        }
    }
    if !heap.graphics.frame_started() || heap.graphics.current_device_number() != device {
        return Err(EvalError::TypeError("graphics device changed during coercion").into());
    }
    let n = r_core::prim::vector_length(heap, ids[0]).unwrap_or(0);
    match (open, repeat) {
        (false, _) if n < 3 => {
            return Err(EvalError::TypeError("There must be at least three control points").into());
        }
        (true, true) if n < 2 => {
            return Err(EvalError::TypeError("there must be at least two control points").into());
        }
        (true, false) if n < 4 => {
            return Err(EvalError::TypeError("there must be at least four control points").into());
        }
        _ => (),
    }
    let _budget =
        heap.reserve_diagnostic(n.saturating_mul(24).saturating_add((MAX_POINTS + 1) * 64))?;
    let mut data = [Vec::new(), Vec::new(), Vec::new()];
    for (i, id) in ids.into_iter().enumerate() {
        let Some(RObject::Real(vec)) = heap.object(id) else {
            return Err(EvalError::TypeError("invalid spline data").into());
        };
        if vec.len() < n {
            return Err(EvalError::TypeError("invalid spline data").into());
        }
        data[i].extend_from_slice(&vec[..n]);
    }
    let [mut x, mut y, shape] = data;
    let convert = |heap: &Heap, a: &mut [f64], b: &mut [f64], from, to| -> Result<(), EvalError> {
        for (axis, values) in [a, b].into_iter().enumerate() {
            let log = heap
                .graphics
                .logical_override(if axis == 0 { "xlog" } else { "ylog" });
            heap.graphics
                .layout
                .convert_locations(values, from, to, axis == 0, log, false)
                .map_err(EvalError::Condition)?;
        }
        Ok(())
    };
    convert(heap, &mut x, &mut y, 13, 14)?;
    let points = vertices(heap, [&x, &y], &shape, open, repeat)?;
    x.clear();
    y.clear();
    for [u, w] in points {
        x.push(u / 1200.);
        y.push(w / 1200.);
    }
    convert(heap, &mut x, &mut y, 14, 13)?;
    if !draw {
        let x = roots.protect(heap.alloc(RObject::Real(x)));
        let y = roots.protect(heap.alloc(RObject::Real(y)));
        let result = roots.protect(heap.alloc(RObject::List(vec![x, y])));
        let names = roots.protect(heap.alloc(RObject::String(vec![
            interner.intern_string("x"),
            interner.intern_string("y"),
        ])));
        return copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from);
    }
    let mut commands = Vec::with_capacity(x.len() + 1);
    for (u, w) in x.into_iter().zip(y) {
        let (u, w) = heap.graphics.user_to_device(u, w);
        if !u.is_finite() || !w.is_finite() {
            return Err(EvalError::TypeError("invalid spline coordinates").into());
        }
        commands.push(if commands.is_empty() {
            PathCommand::MoveTo(u, w)
        } else {
            PathCommand::LineTo(u, w)
        });
    }
    if !open {
        commands.push(PathCommand::Close);
    }
    let stroke = r_graphics::par_stroke(heap, border);
    heap.graphics.begin_drawing();
    heap.graphics.scene_mut().push(DrawOperation::Path(Path {
        commands,
        fill: if open { TRANSPARENT } else { fill },
        stroke,
        anti_alias: true,
    }));
    if heap.graphics.scene().overflowed() {
        return Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
    }
    Ok(ValueId::NIL)
}
