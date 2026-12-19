use super::*;

// asLogical reads only the first element, including for long alpha vectors.
pub(super) fn alpha_flag(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<bool> {
    match heap.object(value)? {
        RObject::Logical(v) | RObject::Integer(v) => {
            v.first().filter(|&&x| x != i32::MIN).map(|&x| x != 0)
        }
        RObject::Real(v) => v.first().filter(|x| !x.is_nan()).map(|&x| x != 0.0),
        RObject::Complex(v) => v
            .first()
            .filter(|z| !z.r.is_nan() && !z.i.is_nan())
            .map(|z| z.r != 0.0 || z.i != 0.0),
        RObject::Raw(v) => v.first().map(|&x| x != 0),
        RObject::String(v) => match interner.string_text(*v.first()?) {
            "TRUE" | "True" | "true" | "T" => Some(true),
            "FALSE" | "False" | "false" | "F" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// grDevices/src/colors.c: hcl. Preserve all four independently
/// recycled channels across coercion warnings and their handlers.
pub(in crate::primitives) fn hcl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[h, c, l, alpha, fixup] = values else {
        return Err(incorrect_foreign_count("hcl", values.len(), 5));
    };
    let roots = heap.eval.eval_roots.frame();
    let mut channels = [h, c, l, alpha];
    let present = if alpha == ValueId::NIL { 3 } else { 4 };
    for id in &mut channels[..present] {
        let input = r_core::prim::materialize_operand(heap, *id)?;
        if !matches!(heap.object(input), Some(RObject::Real(_))) {
            heap.check_allocation(vector_length(heap, input).unwrap_or(0), size_of::<f64>())?;
            *id = roots.protect(coercion::coerce_double(
                heap,
                interner,
                input,
                Some(caller_env),
            )?);
        }
    }
    let flag = r_core::prim::materialize_operand(heap, fixup)?;
    // asLogical(NA) is nonzero in the C fixup test.
    let fixup = alpha_flag(heap, interner, flag).unwrap_or(true);
    let [hs, cs, ls, alphas] = channels.map(|id| match heap.object(id) {
        Some(RObject::Real(v)) => v.as_slice(),
        _ => &[][..],
    });
    let lengths = [hs.len(), cs.len(), ls.len(), alphas.len()];
    let n = if lengths[..present].contains(&0) {
        0
    } else {
        lengths.into_iter().max().unwrap_or(0)
    };
    heap.check_allocation(n, size_of::<r_core::intern::InternedStr>())?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = (alpha != ValueId::NIL).then(|| alphas[i % alphas.len()]);
        let color = r_graphics::hcl_color(
            hs[i % hs.len()],
            cs[i % cs.len()],
            ls[i % ls.len()],
            a,
            fixup,
        )?;
        out.push(interner.intern_string(color.as_deref().unwrap_or("\0NA")));
    }
    Ok(heap.alloc(RObject::String(out)))
}

/// grDevices/src/colors.c: col2rgb. The R wrapper handles factors and the
/// exact string "0" before the native integer coercion and palette lookup.
pub(in crate::primitives) fn col2rgb(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[input, alpha] = values else {
        return Err(incorrect_foreign_count("col2rgb", values.len(), 2));
    };
    let roots = heap.eval.eval_roots.frame();
    let alpha = roots.protect(r_core::prim::materialize_operand(heap, alpha)?);
    let alpha =
        alpha_flag(heap, interner, alpha).ok_or(EvalError::TypeError("invalid 'alpha' value"))?;
    let x = roots.protect(r_core::prim::materialize_operand(heap, input)?);
    let n = vector_length(heap, x).unwrap_or(0);
    let colors = match heap.object(x) {
        Some(RObject::Integer(_) | RObject::String(_)) => x,
        Some(RObject::Real(_)) => {
            heap.check_allocation(n, size_of::<i32>())?;
            roots.protect(coercion::coerce_integer(heap, interner, x, caller_env)?)
        }
        _ => {
            heap.check_allocation(n, size_of::<r_core::intern::InternedStr>())?;
            roots.protect(coercion::coerce_character_storage(heap, interner, x)?)
        }
    };
    let columns = vector_length(heap, colors).unwrap_or(0);
    let names = if columns == 0 {
        ValueId::NIL
    } else {
        roots.protect(attributes::raw_names(heap, interner, x)?)
    };
    let rows = 3 + usize::from(alpha);
    let large = EvalError::TypeError("allocation is too large");
    let width = i32::try_from(columns).map_err(|_| large.clone())?;
    let count = columns.checked_mul(rows).ok_or_else(|| large.clone())?;
    heap.check_allocation(count, size_of::<i32>())?;
    let mut cells = Vec::new();
    cells.try_reserve_exact(count).map_err(|_| large)?;
    for i in 0..columns {
        if i % 4096 == 0 {
            heap.check_numerical_limits()?;
        }
        let rgba = r_graphics::color_channels(heap, interner, colors, i)?;
        cells.extend_from_slice(&rgba[..rows]);
    }
    let result = roots.protect(heap.alloc(RObject::Integer(cells)));
    let dim = roots.protect(heap.alloc(RObject::Integer(vec![rows as i32, width])));
    let labels = ["red", "green", "blue", "alpha"][..rows]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let labels = roots.protect(heap.alloc(RObject::String(labels)));
    let dimnames = roots.protect(heap.alloc(RObject::List(vec![labels, names])));
    arithmetic::install_attribute_in_place(heap, interner, result, "dim", dim);
    arithmetic::install_attribute_in_place(heap, interner, result, "dimnames", dimnames);
    Ok(result)
}
