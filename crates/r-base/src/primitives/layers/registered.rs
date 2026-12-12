//! Positional .External.graphics adapters. All R arguments were evaluated
//! and rooted by the caller; nested labels and coordinates remain data.
use super::*;
use r_core::prim::vector_length;

pub(super) fn draw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    symbol: &str,
    v: &[ValueId],
    rest: ValueId,
    env: ValueId,
) -> EvalResult {
    let (min, required) = match symbol {
        "C_arrows" => (4, 10),
        "C_raster" => (7, 7),
        "C_text" => (3, 9),
        "C_mtext" => (9, 10),
        _ => return Err(EvalError::TypeError("unknown graphics routine").into()),
    };
    if !heap.graphics.frame_started()
        && (!matches!(symbol, "C_arrows" | "C_raster") || v.len() >= min)
    {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    if v.len() < min {
        return Err(EvalError::TypeError("too few arguments").into());
    }
    let roots = heap.eval.eval_roots.frame();
    let device = heap.graphics.current_device_number();
    let mut slots = [None; 10];
    for (slot, &val) in slots.iter_mut().zip(v.iter().take(required)) {
        *slot = Some(val);
    }
    if matches!(symbol, "C_arrows" | "C_raster") {
        let offset = usize::from(symbol == "C_raster");
        if offset == 1 && vector_length(heap, v[0]).unwrap_or(0) == 0 {
            return Err(EvalError::TypeError("Empty raster").into());
        }
        let mut lengths = [0; 4];
        for (i, word) in ["first", "second", "third", "fourth"]
            .into_iter()
            .enumerate()
        {
            let val = v[offset + i];
            if is_factor(heap, interner, val)
                || !matches!(
                    heap.object(val),
                    Some(RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_))
                )
            {
                return Err(EvalError::Condition(format!("invalid {word} argument")).into());
            }
            lengths[i] = vector_length(heap, val).unwrap_or(0);
        }
        if lengths == [0; 4] {
            return Ok(ValueId::NIL);
        }
        if lengths.contains(&0) {
            return Err(EvalError::TypeError(
                "cannot mix zero-length and non-zero-length coordinates",
            )
            .into());
        }
        if symbol == "C_raster" {
            if vector_length(heap, v[5]).unwrap_or(0) == 0
                || vector_length(heap, v[6]).unwrap_or(0) == 0
            {
                return Err(EvalError::TypeError("invalid rasterImage placement").into());
            }
            return r_graphics::registered_raster(heap, interner, &slots);
        }
        for slot in &mut slots[4..7] {
            *slot = Some(slot.unwrap_or(ValueId::NIL));
        }
    } else {
        let text = symbol == "C_text";
        let label_index = usize::from(text);
        if text {
            let (x, y) = match heap.object(v[0]) {
                Some(RObject::List(ids)) if ids.len() >= 2 => (ids[0], ids[1]),
                Some(RObject::Pairlist { car, cdr, .. }) => (
                    *car,
                    pairlist_parts(heap, *cdr)
                        .ok_or(EvalError::TypeError("invalid plotting structure"))?
                        .0,
                ),
                _ => return Err(EvalError::TypeError("invalid plotting structure").into()),
            };
            let x = roots.protect(r_core::prim::materialize_operand(heap, x)?);
            let y = roots.protect(r_core::prim::materialize_operand(heap, y)?);
            let (Some(RObject::Real(xs)), Some(RObject::Real(ys))) =
                (heap.object(x), heap.object(y))
            else {
                return Err(
                    EvalError::TypeError("invalid type passed to graphics function").into(),
                );
            };
            if xs.len() != ys.len() {
                return Err(EvalError::TypeError("'x' and 'y' lengths differ in text()").into());
            }
            slots.copy_within(1..9, 2);
            slots[0] = Some(x);
            slots[1] = Some(y);
        }
        let id = v[label_index];
        let label = match heap.object(id) {
            _ if id == ValueId::NIL => {
                roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("\0NA")])))
            }
            Some(
                RObject::String(_)
                | RObject::Expression(_)
                | RObject::Language { .. }
                | RObject::Symbol { .. },
            ) => id,
            _ => roots.protect(coercion::coerce_character_storage(heap, interner, id)?),
        };
        slots[2 * label_index] = Some(label);
        if text {
            if vector_length(heap, label) == Some(0) {
                return Err(EvalError::TypeError("zero-length 'labels' specified").into());
            }
            if v[2] != ValueId::NIL
                && !matches!(
                    heap.object(v[2]),
                    Some(RObject::Integer(_) | RObject::Real(_))
                )
            {
                return Err(EvalError::TypeError("invalid 'adj' value").into());
            }
            if let Some(pos) = slots[4]
                && pos != ValueId::NIL
                && !matches!(heap.object(pos), Some(RObject::Integer(_)))
            {
                slots[4] = Some(roots.protect(coercion::coerce_integer(heap, interner, pos, env)?));
            }
            if slots[0].and_then(|id| vector_length(heap, id)) == Some(0) {
                return Err(EvalError::TypeError("no coordinates were supplied").into());
            }
        }
    }
    let color_index = if symbol == "C_arrows" { 7 } else { 8 };
    if let Some(mut id) = slots[color_index] {
        if matches!(
            heap.object(id),
            Some(RObject::Real(_) | RObject::Logical(_))
        ) {
            id = roots.protect(coercion::coerce_integer(heap, interner, id, env)?);
            slots[color_index] = Some(id);
        }
        for i in 0..vector_length(heap, id).unwrap_or(0) {
            r_graphics::color_channels(heap, interner, id, i)?;
        }
    }
    if !heap.graphics.frame_started() || heap.graphics.current_device_number() != device {
        return Err(EvalError::TypeError("graphics device changed during coercion").into());
    }
    let dots = raw_args_tagged(heap, rest)
        .into_iter()
        .zip(v)
        .skip(required)
        .map(|((_, tag), &val)| {
            let name = (tag != ValueId::NIL).then(|| pairlist_tag_text(heap, interner, tag));
            (name, val)
        })
        .collect::<Vec<_>>();
    match symbol {
        "C_text" => r_graphics::draw_text(heap, interner, &slots, &dots),
        "C_mtext" => r_graphics::draw_margin_text(heap, interner, &slots, &dots),
        _ => r_graphics::draw_arrows(heap, interner, &slots),
    }
}
