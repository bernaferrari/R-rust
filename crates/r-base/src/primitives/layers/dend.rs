//! graphics:::plotHclust. Validate the backward references once, then
//! compute anchors in merge order, without a recursive host call stack.
use super::*;
use r_core::graphics::layout::ParValue;

const INVALID: EvalError = EvalError::TypeError("invalid dendrogram input");
fn pair(heap: &mut Heap, car: ValueId, cdr: ValueId, tag: ValueId) -> ValueId {
    heap.alloc(RObject::Pairlist { car, cdr, tag })
}

pub(super) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    window: bool,
    v: &[ValueId],
    rest: ValueId,
    env: ValueId,
) -> EvalResult {
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let start = if window { 5 } else { 6 };
    if v.len() < start {
        return Err(EvalError::TypeError("too few arguments").into());
    }
    let n = first_as_integer(heap, v[0]);
    if n < 2 {
        return Err(INVALID.into());
    }
    let n = n as usize;
    let hang = first_real(heap, v[start - 2]).unwrap_or(f64::NAN);
    let labels = v[start - 1];
    if !hang.is_finite()
        || matches!(heap.object(v[start-2]),Some(RObject::Logical(x)) if x.first()==Some(&i32::MIN))
        || !matches!(heap.object(labels),Some(RObject::String(s)) if s.len()==n+1)
    {
        return Err(INVALID.into());
    }
    let roots = heap.eval.eval_roots.frame();
    let mut tags = Vec::new();
    for ((_, tag), &val) in raw_args_tagged(heap, rest).into_iter().zip(v).skip(start) {
        tags.push((pairlist_tag_text(heap, interner, tag), val));
    }
    let lookup = |name: &str| {
        tags.iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, val)| *val)
            .unwrap_or(ValueId::NIL)
    };
    let cex = lookup("cex");
    let font = lookup("font");
    let family = lookup("family");
    let units = roots.protect(heap.alloc(RObject::Integer(vec![3])));
    let m = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("m")])));
    let measure = |heap: &mut Heap, id| {
        r_graphics::text_extent_with_family(
            heap,
            interner,
            &[id, units, cex, font, ValueId::NIL],
            Some(family),
            true,
        )
    };
    let width = measure(heap, m)?;
    let offset = first_real(heap, width)?;
    let widths = roots.protect(measure(heap, labels)?);
    let Some(ParValue::Real(pin)) = heap.graphics.query("pin") else {
        return Err(INVALID.into());
    };
    let pin = pin[1];
    let xpos = if window {
        ValueId::NIL
    } else {
        if r_core::prim::vector_length(heap, v[3]) != Some(n + 1) {
            return Err(INVALID.into());
        }
        roots.protect(coercion::coerce_double(heap, interner, v[3], Some(env))?)
    };
    let col = color(heap, interner, lookup("col"), env, true)?;
    let stroke = r_graphics::path_stroke(heap, interner, col, lookup("lty"))?;
    if r_core::prim::vector_length(heap, v[2]) != Some(n) || n > isize::MAX as usize / 128 {
        return Err(INVALID.into());
    }
    let _budget = heap.reserve_diagnostic(n * 128)?;
    let (
        Some(RObject::Integer(merge)),
        Some(RObject::Real(h)),
        Some(RObject::String(names)),
        Some(RObject::Real(lengths)),
    ) = (
        heap.object(v[1]),
        heap.object(v[2]),
        heap.object(labels),
        heap.object(widths),
    )
    else {
        return Err(INVALID.into());
    };
    if merge.len() != 2 * n
        || h.len() != n
        || !h.iter().all(|x| x.is_finite())
        || lengths.len() != n + 1
    {
        return Err(INVALID.into());
    }
    let mut leaf_height = vec![f64::NAN; n + 1];
    let mut used = vec![false; n];
    for (i, &height) in h.iter().enumerate() {
        for k in [merge[i], merge[n + i]] {
            if k < 0 {
                let slot = leaf_height
                    .get_mut(k.unsigned_abs() as usize - 1)
                    .ok_or(INVALID)?;
                if !slot.is_nan() {
                    return Err(INVALID.into());
                }
                *slot = height;
            } else if k == 0 || k as usize > i || std::mem::replace(&mut used[k as usize - 1], true)
            {
                return Err(INVALID.into());
            }
        }
    }
    if window {
        let ymin = h.iter().copied().fold(f64::INFINITY, f64::min);
        let ymax = h.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = if hang >= 0. {
            (1. + hang) * (ymax - ymin)
        } else {
            ymax
        };
        let mut max_depth = f64::NEG_INFINITY;
        let mut extra = 0.;
        for i in 0..=n {
            let w = if interner.string_text(names[i]) == "\0NA" {
                0.
            } else {
                lengths[i] + offset
            };
            let depth = if hang >= 0. && span != 0. {
                (ymax - leaf_height[i]) / span * pin
            } else {
                pin
            };
            if depth + w > max_depth {
                max_depth = depth + w;
                extra = w;
            }
        }
        let lower = ymax - pin / (pin - extra) * span;
        let x = roots.protect(heap.alloc(RObject::Real(vec![1., (n + 1) as f64])));
        let y = roots.protect(heap.alloc(RObject::Real(vec![lower, ymax])));
        let tail = pair(heap, y, ValueId::NIL, ValueId::NIL);
        let args = roots.protect(pair(heap, x, tail, ValueId::NIL));
        return plot_window_primitive(heap, interner, args, env);
    }
    let Some(RObject::Real(x)) = heap.object(xpos) else {
        return Err(INVALID.into());
    };
    if x.len() != n + 1 || !x.iter().all(|v| v.is_finite()) {
        return Err(INVALID.into());
    }
    let Some(ParValue::Real(usr)) = heap.graphics.query("usr") else {
        return Err(INVALID.into());
    };
    let delta = hang * (h[n - 1] - h[0]);
    let label_offset = offset * (usr[3] - usr[2]).abs() / pin;
    let mut labels_y = Vec::with_capacity(n + 1);
    for (i, &level) in leaf_height.iter().enumerate() {
        let y = if delta >= 0. { level - delta } else { 0. };
        labels_y.push(if interner.string_text(names[i]) == "\0NA" {
            f64::NAN
        } else {
            y - label_offset
        });
    }
    let mut anchors = Vec::<f64>::with_capacity(n);
    let mut commands = Vec::with_capacity(4 * n);
    for (i, &height) in h.iter().enumerate() {
        let child = |k: i32| {
            if k > 0 {
                (anchors[k as usize - 1], h[k as usize - 1])
            } else {
                (
                    x[k.unsigned_abs() as usize - 1],
                    if delta >= 0. { height - delta } else { 0. },
                )
            }
        };
        let (l, a) = child(merge[i]);
        let (r, b) = child(merge[i + n]);
        anchors.push(l * 0.5 + r * 0.5);
        for (j, (x, y)) in [(l, a), (l, height), (r, height), (r, b)]
            .into_iter()
            .enumerate()
        {
            let (u, w) = heap.graphics.user_to_device(x, y);
            if !u.is_finite() || !w.is_finite() {
                return Err(INVALID.into());
            }
            commands.push(if j == 0 {
                PathCommand::MoveTo(u, w)
            } else {
                PathCommand::LineTo(u, w)
            });
        }
    }
    let ypos = roots.protect(heap.alloc(RObject::Real(labels_y)));
    let adj = roots.protect(heap.alloc(RObject::Real(vec![1., 0.3])));
    let rotation = roots.protect(heap.alloc(RObject::Real(vec![90.])));
    let mut args = ValueId::NIL;
    for (name, id) in [
        ("srt", rotation),
        ("family", family),
        ("font", font),
        ("col", lookup("col")),
        ("cex", cex),
        ("adj", adj),
        ("labels", labels),
        ("y", ypos),
        ("x", xpos),
    ] {
        if id != ValueId::NIL {
            let tag = heap.install_symbol_object(
                interner.intern_symbol(name),
                ValueId::NIL,
                ValueId::NIL,
            );
            let val = heap.alloc(RObject::Promise {
                expr: id,
                value: id,
                env,
            });
            args = pair(heap, val, args, tag);
        }
    }
    roots.protect(args);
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
    let figure = heap.graphics.layout.regions().figure.map(|v| v as f32);
    heap.graphics
        .scene_mut()
        .push(DrawOperation::Clip(Some(figure)));
    let result = r_graphics::text_primitive(heap, interner, args, env);
    if result.is_ok() {
        heap.graphics.scene_mut().push(DrawOperation::Path(Path {
            commands,
            stroke,
            anti_alias: true,
            ..Path::default()
        }));
    }
    heap.graphics
        .scene_mut()
        .push(DrawOperation::Clip(previous));
    result
}
