//! GNU graphics/src/plot3d.c, C_persp and DrawFacets. The viewing matrix
//! belongs to this invocation, including during device and GC callbacks.
use super::*;
use r_graphics_engine::DashPattern;

type Matrix = [[f64; 4]; 4];
type Vertex = [f64; 3];

fn project(vt: &Matrix, [x, y, z]: Vertex) -> (Point, f64) {
    let component = |k: usize| x * vt[0][k] + y * vt[1][k] + z * vt[2][k] + vt[3][k];
    let w = component(3);
    ((component(0) / w, component(1) / w), w)
}

// GNU FacetShade uses diagonals in scaled world space, not screen space.
fn shade(vertices: [Vertex; 4], scale: Vertex, light: Vertex, power: f64) -> f64 {
    let [a, b, c, d] = vertices;
    let dx = (b[0] - a[0]) * scale[0];
    let dy = (d[1] - a[1]) * scale[1];
    let u = (b[2] - d[2]) * scale[2];
    let v = (c[2] - a[2]) * scale[2];
    let n = [-dy * (u + v), dx * (u - v), 2. * dx * dy];
    let norm = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let dot = n[0] * light[0] + n[1] * light[1] + n[2] * light[2];
    (0.5 * (1. + dot / if norm == 0. { 1. } else { norm })).powf(power)
}

fn box_edges(
    heap: &mut Heap,
    vt: &Matrix,
    limits: [[f64; 2]; 3],
    front: bool,
    seen: &mut [bool; 12],
) {
    let faces = [
        ([0, 1, 5, 4], [0, 1, 2, 3]),
        ([2, 6, 7, 3], [4, 5, 6, 7]),
        ([0, 2, 3, 1], [8, 7, 9, 0]),
        ([4, 5, 7, 6], [2, 10, 5, 11]),
        ([0, 4, 6, 2], [3, 11, 4, 8]),
        ([1, 3, 7, 5], [9, 6, 10, 1]),
    ];
    for (vertices, edges) in faces {
        let points = vertices.map(|k: usize| {
            project(
                vt,
                [limits[0][k >> 2], limits[1][(k >> 1) & 1], limits[2][k & 1]],
            )
            .0
        });
        let [a, b, c, _] = points;
        let near = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) < 0.;
        if near != front {
            continue;
        }
        for (i, k) in edges.into_iter().enumerate() {
            if std::mem::replace(&mut seen[k], true) {
                continue;
            }
            let ((x, y), (u, v)) = (points[i], points[(i + 1) % 4]);
            let (x, y) = heap.graphics.user_to_device(x, y);
            let (u, v) = heap.graphics.user_to_device(u, v);
            if ![x, y, u, v].into_iter().all(f32::is_finite) {
                continue;
            }
            let mut stroke = r_graphics::par_stroke(heap, Color::BLACK);
            stroke.dash_pattern = front.then(|| DashPattern {
                intervals: vec![1., 3.],
                offset: 0.,
            });
            heap.graphics.scene_mut().push(DrawOperation::Path(Path {
                commands: vec![PathCommand::MoveTo(x, y), PathCommand::LineTo(u, v)],
                stroke,
                anti_alias: true,
                ..Path::default()
            }));
        }
    }
}

struct Facets {
    view: Matrix,
    limits: [[f64; 2]; 3],
    scale: Vertex,
    fill: Vec<Color>,
    border: Color,
    lighting: Option<(Vertex, f64)>,
    boxed: bool,
}

impl Facets {
    fn render(&self, heap: &mut Heap, vals: &[ValueId]) -> Result<(), EvalError> {
        let nx = reals(heap, vals[0])?.len();
        let ny = reals(heap, vals[1])?.len();
        let count = (nx - 1)
            .checked_mul(ny - 1)
            .ok_or(EvalError::TypeError("invalid 'z' argument"))?;
        let _work = heap.reserve_diagnostic(count.saturating_mul(size_of::<(f64, usize)>()))?;
        let mut order = Vec::new();
        order
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("cannot allocate facet order"))?;
        let vertices = |heap: &Heap, k: usize| -> Result<[Vertex; 4], EvalError> {
            let x = reals(heap, vals[0])?;
            let y = reals(heap, vals[1])?;
            let z = reals(heap, vals[2])?;
            let i = k % (nx - 1);
            let j = k / (nx - 1);
            Ok([(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)]
                .map(|(u, v)| [x[u], y[v], z[u + v * nx]]))
        };
        // DepthOrder deliberately projects z = 0, independent of terrain.
        for k in 0..count {
            if k.is_multiple_of(1024) {
                heap.check_numerical_limits()?;
            }
            let depth = vertices(heap, k)?
                .into_iter()
                .map(|[x, y, _]| project(&self.view, [x, y, 0.]).1)
                .fold(-f64::MAX, f64::max);
            order.push((-depth, k));
        }
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut seen = [false; 12];
        heap.graphics.begin_drawing();
        if self.boxed {
            box_edges(heap, &self.view, self.limits, false, &mut seen);
        }
        for (index, (_, k)) in order.into_iter().enumerate() {
            if index.is_multiple_of(1024) {
                heap.check_numerical_limits()?;
            }
            let corners = vertices(heap, k)?;
            let mut fill = self.fill[k % self.fill.len()];
            if let Some((light, power)) = self.lighting {
                let f = shade(corners, self.scale, light, power);
                if !f.is_finite() {
                    continue;
                }
                [fill.r, fill.g, fill.b] =
                    [fill.r, fill.g, fill.b].map(|c| (f * f64::from(c)) as u8);
                fill.a = 255;
            }
            let mut points = [(0., 0.); 4];
            let mut n = 0;
            for v in corners {
                if v.into_iter().all(f64::is_finite) {
                    points[n] = project(&self.view, v).0;
                    n += 1;
                }
            }
            if n >= 3 {
                let stroke = r_graphics::par_stroke(heap, self.border);
                paint_with_border(heap, &points[..n], fill, stroke)?;
            }
        }
        if self.boxed {
            box_edges(heap, &self.view, self.limits, true, &mut seen);
        }
        Ok(())
    }
}

pub(in crate::primitives) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    rest: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(rest);
    roots.protect(caller_env);
    let vals =
        r_core::prim::eval_args_up_to_rooted(heap, interner, rest, caller_env, usize::MAX, &roots)?;
    if vals.len() < 24 {
        return Err(EvalError::TypeError("too few parameters").into());
    }
    let mut vals = vals;
    for (i, name) in ["x", "y", "z", "xlim", "ylim", "zlim"]
        .into_iter()
        .enumerate()
    {
        if i == 2
            && !dimensions(
                heap,
                interner,
                vals[i],
                reals(heap, vals[0])?.len(),
                reals(heap, vals[1])?.len(),
            )
        {
            return Err(EvalError::TypeError("invalid 'z' argument").into());
        }
        if !matches!(heap.object(vals[i]), Some(RObject::Real(_))) && vals[i] != ValueId::NIL {
            vals[i] = roots.protect(coercion::coerce_double(
                heap,
                interner,
                vals[i],
                Some(caller_env),
            )?);
        }
        let len = reals(heap, vals[i])?.len();
        if (i < 2 && len < 2)
            || (i >= 3 && len != 2)
            || (i == 2
                && reals(heap, vals[0])?
                    .len()
                    .checked_mul(reals(heap, vals[1])?.len())
                    != Some(len))
        {
            return Err(EvalError::Condition(format!("invalid '{name}' argument")).into());
        }
    }
    let mut limits = [[0.; 2]; 3];
    for (i, name) in ["x", "y", "z"].into_iter().enumerate() {
        let v = reals(heap, vals[i + 3])?;
        if !ascending(v) {
            return Err(EvalError::Condition(format!("invalid '{name}' limits")).into());
        }
        limits[i] = [v[0], v[1]];
    }
    let [xlim, ylim, zlim] = limits;
    let [theta, phi, r, d, expand, lt, lp, shade] =
        [6usize, 7, 8, 9, 11, 14, 15, 16].map(|i| match heap.object(vals[i]) {
            Some(RObject::Logical(v)) if v.first() == Some(&i32::MIN) => f64::NAN,
            _ => first_real(heap, vals[i]).unwrap_or(f64::NAN),
        });
    let scale = first_as_logical(heap, vals[10]).is_some_and(|x| x != 0 && x != i32::MIN);
    for (i, name) in ["xlab", "ylab", "zlab"].into_iter().enumerate() {
        if !matches!(heap.object(vals[i+21]),Some(RObject::String(v)) if !v.is_empty()) {
            return Err(EvalError::Condition(format!(
                "'{name}' must be a character vector of length 1"
            ))
            .into());
        }
    }
    if ![theta, phi, r, d].into_iter().all(f64::is_finite) || d < 0. || r < 0. {
        return Err(EvalError::TypeError("invalid viewing parameters").into());
    }
    if !expand.is_finite() || expand < 0. {
        return Err(EvalError::TypeError("invalid 'expand' value").into());
    }
    if first_as_integer(heap, vals[19]) < 0 {
        return Err(EvalError::TypeError("invalid 'nticks' value").into());
    }
    if !(1..=2).contains(&first_as_integer(heap, vals[20])) {
        return Err(EvalError::TypeError("invalid 'ticktype' value").into());
    }
    for slot in &mut vals[12..14] {
        if matches!(
            heap.object(*slot),
            Some(RObject::Real(_) | RObject::Logical(_))
        ) {
            *slot = roots.protect(coercion::coerce_integer(heap, interner, *slot, caller_env)?);
        }
    }
    let n = vector_length(heap, vals[12]).unwrap_or_default();
    let _colors = heap.reserve_diagnostic(n.saturating_mul(size_of::<Color>()))?;
    let mut fill = Vec::new();
    fill.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("cannot allocate facet colors"))?;
    let color = |id, k| -> Result<Color, EvalError> {
        let [r, g, b, a] = r_graphics::color_channels(heap, interner, id, k)?.map(|c| c as u8);
        Ok(Color { r, g, b, a })
    };
    for k in 0..n {
        fill.push(color(vals[12], k)?);
    }
    if fill.is_empty() {
        fill.push(Color::WHITE);
    }
    let border = if vector_length(heap, vals[13]).unwrap_or_default() == 0 {
        Color::BLACK
    } else {
        color(vals[13], 0)?
    };
    let boxed = logical_scalar(heap, vals[17]);
    let lighting =
        (fill[0].a == 255 && [lt, lp, shade].into_iter().all(f64::is_finite)).then(|| {
            let (st, ct) = lt.to_radians().sin_cos();
            let (sp, cp) = lp.to_radians().sin_cos();
            (
                [st * cp, -ct * cp, sp],
                if shade <= 0. { 1. } else { shade },
            )
        });
    let matmul = |a: [[f64; 4]; 4], b: [[f64; 4]; 4]| -> [[f64; 4]; 4] {
        let mut c = [[0.0; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                for k in 0..4 {
                    c[i][j] += a[i][k] * b[k][j];
                }
            }
        }
        c
    };
    let ident = || -> [[f64; 4]; 4] {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]
    };
    let translate = |x: f64, y: f64, z: f64| -> [[f64; 4]; 4] {
        let mut m = ident();
        m[3][0] = x;
        m[3][1] = y;
        m[3][2] = z;
        m
    };
    let scale_m = |x: f64, y: f64, z: f64| -> [[f64; 4]; 4] {
        let mut m = ident();
        m[0][0] = x;
        m[1][1] = y;
        m[2][2] = z;
        m
    };
    let xrot = |deg: f64| -> [[f64; 4]; 4] {
        let rad = deg * std::f64::consts::PI / 180.0;
        let (s, c) = rad.sin_cos();
        let mut m = ident();
        m[1][1] = c;
        m[1][2] = s;
        m[2][1] = -s;
        m[2][2] = c;
        m
    };
    let yrot = |deg: f64| -> [[f64; 4]; 4] {
        let rad = deg * std::f64::consts::PI / 180.0;
        let (s, c) = rad.sin_cos();
        let mut m = ident();
        m[0][0] = c;
        m[0][2] = -s;
        m[2][0] = s;
        m[2][2] = c;
        m
    };

    let mut xs = 2.0 / (xlim[1] - xlim[0]);
    let mut ys = 2.0 / (ylim[1] - ylim[0]);
    let mut zs = 2.0 / (zlim[1] - zlim[0]);
    if !scale {
        let s = xs.min(ys).min(zs);
        xs = s;
        ys = s;
        zs = s;
    }
    let mut vt = ident();
    vt = matmul(
        vt,
        translate(
            -0.5 * (xlim[0] + xlim[1]),
            -0.5 * (ylim[0] + ylim[1]),
            -0.5 * (zlim[0] + zlim[1]),
        ),
    );
    vt = matmul(vt, scale_m(xs, ys, expand * zs));
    vt = matmul(vt, xrot(-90.0));
    vt = matmul(vt, yrot(-theta));
    vt = matmul(vt, xrot(phi));
    vt = matmul(vt, translate(0.0, 0.0, -r - d));
    let mut p = ident();
    p[2][3] = -1.0 / d;
    vt = matmul(vt, p);

    let (mut xmin, mut xmax) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
    for &x in &xlim {
        for &y in &ylim {
            for &z in &zlim {
                let u = x * vt[0][0] + y * vt[1][0] + z * vt[2][0] + vt[3][0];
                let v = x * vt[0][1] + y * vt[1][1] + z * vt[2][1] + vt[3][1];
                let w = x * vt[0][3] + y * vt[1][3] + z * vt[2][3] + vt[3][3];
                if w != 0.0 {
                    let px = u / w;
                    let py = v / w;
                    if px.is_finite() {
                        xmin = xmin.min(px);
                        xmax = xmax.max(px);
                    }
                    if py.is_finite() {
                        ymin = ymin.min(py);
                        ymax = ymax.max(py);
                    }
                }
            }
        }
    }
    if !xmin.is_finite() || !xmax.is_finite() || xmin == xmax {
        xmin = -1.0;
        xmax = 1.0;
    }
    if !ymin.is_finite() || !ymax.is_finite() || ymin == ymax {
        ymin = -1.0;
        ymax = 1.0;
    }
    let xlim_obj = heap.alloc(RObject::Real(vec![xmin, xmax]));
    let ylim_obj = heap.alloc(RObject::Real(vec![ymin, ymax]));
    let aspect = heap.alloc(RObject::Real(vec![1.]));
    let log = heap.alloc(RObject::String(vec![interner.intern_string("")]));
    let last = heap.alloc(RObject::Pairlist {
        car: aspect,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let third = heap.alloc(RObject::Pairlist {
        car: log,
        cdr: last,
        tag: ValueId::NIL,
    });
    let second = heap.alloc(RObject::Pairlist {
        car: ylim_obj,
        cdr: third,
        tag: ValueId::NIL,
    });
    let win_args = heap.alloc(RObject::Pairlist {
        car: xlim_obj,
        cdr: second,
        tag: ValueId::NIL,
    });
    roots.protect(win_args);
    plot_window_primitive(heap, interner, win_args, caller_env)?;
    Facets {
        view: vt,
        limits,
        scale: [xs, ys, expand * zs],
        fill,
        border,
        lighting,
        boxed,
    }
    .render(heap, &vals)?;

    let mut flat = Vec::with_capacity(16);
    for col in 0..4 {
        for row in &vt {
            flat.push(row[col]);
        }
    }
    let mat = heap.alloc(RObject::Real(flat));
    let dim = heap.alloc(RObject::Integer(vec![4, 4]));
    copy_with_attrib(heap, interner, mat, "dim", dim).map_err(RSignal::from)
}
