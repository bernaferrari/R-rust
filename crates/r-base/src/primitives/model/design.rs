//! Design matrices and predictor levels for validated additive terms.
use super::*;

// Accept only a frame already in formula order with an identity block of
// main effects after any response row. Check the actual terms attributes:
// callers can edit terms objects, reorder data or supply a custom frame.
fn additive_columns(
    heap: &Heap,
    interner: &mut SymbolInterner,
    terms: ValueId,
    frame: ValueId,
) -> Option<(usize, usize, usize)> {
    let attr = |id, key| get_attrib(heap, interner, id, key);
    let RObject::List(cols) = heap.object(frame)? else {
        return None;
    };
    let len = plain_frame(heap, interner, frame, FrameKind::Model)?;
    let RObject::String(names) = heap.object(attr(frame, "names")?)? else {
        return None;
    };
    if names.len() != cols.len() {
        return None;
    }
    if !matches!(heap.object(attr(terms, "intercept")?), Some(RObject::Integer(v)) if v.as_slice() == [1])
    {
        return None;
    }
    // delete.response() sets a double zero for prediction on new data.
    let response = match heap.object(attr(terms, "response")?)? {
        RObject::Integer(v) if v.as_slice() == [1] => 1,
        RObject::Integer(v) if v.as_slice() == [0] => 0,
        RObject::Real(v) if v.as_slice() == [0.0] => 0,
        _ => return None,
    };
    let f = attr(terms, "factors")?;
    let RObject::Integer(factors) = heap.object(f)? else {
        return None;
    };
    let RObject::Integer(dims) = heap.object(attr(f, "dim")?)? else {
        return None;
    };
    let &[nr, nc] = dims.as_slice() else {
        return None;
    };
    let n = usize::try_from(nr).ok()?;
    // model.frame appends weights and offsets after the formula variables.
    // They belong to the fit but must never become design columns.
    if n <= response
        || n > names.len()
        || nc != nr - response as i32
        || factors.len() != n.checked_mul(n - response)?
        || names[n..]
            .iter()
            .any(|&name| !matches!(interner.string_text(name), "(weights)" | "(offset)"))
    {
        return None;
    }
    let names = &names[..n];
    let RObject::List(dn) = heap.object(attr(f, "dimnames")?)? else {
        return None;
    };
    if !matches!(heap.object(*dn.first()?), Some(RObject::String(v)) if v == names) {
        return None;
    }
    for (j, col) in factors.chunks_exact(n).enumerate() {
        if col
            .iter()
            .enumerate()
            .any(|(i, &v)| v != i32::from(i == j + response))
        {
            return None;
        }
    }
    let &RObject::Language { car, mut cdr, .. } = heap.object(attr(terms, "variables")?)? else {
        return None;
    };
    if !matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "list")
    {
        return None;
    }

    let mut seen = std::collections::HashSet::new();
    for &label in names {
        let (var, tail, tag) = pairlist_parts(heap, cdr)?;
        if tag != ValueId::NIL
            || variable_label(heap, interner, var)? != label
            || !seen.insert(label)
        {
            return None;
        }
        cdr = tail;
    }
    (cdr == ValueId::NIL).then_some((len, n, response))
}

fn named_values(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    keys: Vec<InternedStr>,
    values: Vec<ValueId>,
) -> ValueId {
    let labels = heap.alloc(RObject::String(keys));
    with_attributes(heap, interner, RObject::List(values), &[("names", labels)])
}

// Only plain symbols may be read directly from newdata. A column
// literally named "log(x)" must not replace evaluation of log(x).
fn prediction_columns(
    heap: &Heap,
    interner: &SymbolInterner,
    terms: ValueId,
    frame: ValueId,
) -> Option<()> {
    plain_frame(heap, interner, frame, FrameKind::CompleteNumeric)?;
    let attr = |id, key| get_attrib(heap, interner, id, key);
    let RObject::String(names) = heap.object(attr(frame, "names")?)? else {
        return None;
    };
    let classes = attr(terms, "dataClasses")?;
    let RObject::String(types) = heap.object(classes)? else {
        return None;
    };
    let RObject::String(keys) = heap.object(attr(classes, "names")?)? else {
        return None;
    };
    let &RObject::Language { mut cdr, .. } = heap.object(attr(terms, "variables")?)? else {
        return None;
    };
    for label in names {
        let pos = keys.iter().position(|key| key == label)?;
        let (var, next, _) = pairlist_parts(heap, cdr)?;
        if interner.string_text(*types.get(pos)?) != "numeric"
            || !matches!(heap.object(var),Some(RObject::Symbol {name,..}) if interner.symbol_name(*name)==interner.string_text(*label))
        {
            return None;
        }
        cdr = next;
    }
    (cdr == ValueId::NIL).then_some(())
}

pub(in crate::primitives) fn additive_design(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller, 4)?;
    build_design(
        heap,
        interner,
        operands[0],
        operands[1],
        logical_scalar(heap, operands[2]),
        operands[3],
    )
}

pub(in crate::primitives) fn prediction_design(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller, 2)?;
    let (terms, frame) = (operands[0], operands[1]);
    if prediction_columns(heap, interner, terms, frame).is_none() {
        return Ok(ValueId::NIL);
    }
    build_design(heap, interner, terms, frame, true, ValueId::NIL)
}

fn build_design(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    terms: ValueId,
    frame: ValueId,
    matrix: bool,
    contrasts: ValueId,
) -> EvalResult {
    let Some((n, p, response)) = additive_columns(heap, interner, terms, frame) else {
        return Ok(ValueId::NIL);
    };
    let Some(RObject::List(cols)) = heap.object(frame) else {
        return Ok(ValueId::NIL);
    };
    let Some(RObject::String(names)) =
        get_attrib(heap, interner, frame, "names").and_then(|id| heap.object(id))
    else {
        return Ok(ValueId::NIL);
    };
    let mut keys = Vec::new();
    let mut levels = Vec::new();
    let mut width = p + 1 - response;
    for j in response..p {
        if heap.get(cols[j]).is_some_and(|s| s.attrib != ValueId::NIL) {
            let Some(id) = get_attrib(heap, interner, cols[j], "levels") else {
                return Ok(ValueId::NIL);
            };
            let Some(RObject::String(labels)) = heap.object(id) else {
                return Ok(ValueId::NIL);
            };
            width = width.saturating_add(labels.len() - 2);
            keys.push(names[j]);
            levels.push(id);
        }
    }
    // .getXlevels needs the original levels, including the reference group.
    if !matrix {
        return Ok(named_values(heap, interner, keys, levels));
    }
    if !keys.is_empty()
        && !matches!(heap.object(contrasts), Some(RObject::String(opts)) if opts.first().is_some_and(|&v| interner.string_text(v) == "contr.treatment"))
    {
        return Ok(ValueId::NIL);
    }
    let cells = n.saturating_mul(width);
    let bytes = cells
        .saturating_mul(size_of::<f64>())
        .saturating_add(n.saturating_mul(size_of::<InternedStr>()))
        .saturating_add(width.saturating_mul(size_of::<InternedStr>() + size_of::<i32>()));
    heap.check_allocation(bytes, 1)?;
    if width > i32::MAX as usize {
        return Err(EvalError::TypeError("too many columns in model matrix").into());
    }
    let mut values = Vec::with_capacity(cells);
    values.resize(n, 1.0);
    let mut labels = Vec::with_capacity(width);
    let mut assign = Vec::with_capacity(width);
    labels.push(interner.intern_string("(Intercept)"));
    assign.push(0);
    let mut factors = levels.into_iter();
    for j in response..p {
        heap.check_numerical_limits()?;
        match heap.object(cols[j]) {
            Some(RObject::Real(v)) => values.extend_from_slice(v),
            Some(RObject::Integer(v))
                if heap.get(cols[j]).is_some_and(|s| s.attrib != ValueId::NIL) =>
            {
                let Some(RObject::String(groups)) = factors.next().and_then(|id| heap.object(id))
                else {
                    return Ok(ValueId::NIL);
                };
                // Treatment coding leaves out the first level. All indicators
                // for this term share the same assignment index.
                for (k, &level) in groups.iter().enumerate().skip(1) {
                    heap.check_numerical_limits()?;
                    let label = format!(
                        "{}{}",
                        interner.string_text(names[j]),
                        interner.string_text(level)
                    );
                    labels.push(interner.intern_string(&label));
                    assign.push((j + 1 - response) as i32);
                    values.extend(v.iter().map(|&code| f64::from(code as usize == k + 1)));
                }
                continue;
            }
            Some(RObject::Integer(v)) => values.extend(v.iter().map(|&i| {
                if i == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    f64::from(i)
                }
            })),
            _ => return Ok(ValueId::NIL),
        }
        labels.push(names[j]);
        assign.push((j + 1 - response) as i32);
    }
    let Some(rows) = row_labels(heap, interner, frame, n) else {
        return Ok(ValueId::NIL);
    };
    let labels = heap.alloc(RObject::String(labels));
    let dims = heap.alloc(RObject::Integer(vec![n as i32, width as i32]));
    let dn = heap.alloc(RObject::List(vec![rows, labels]));
    let assign = heap.alloc(RObject::Integer(assign));
    let mut attrs = vec![("dim", dims), ("dimnames", dn), ("assign", assign)];
    if !keys.is_empty() {
        let treatment = heap.alloc(RObject::String(vec![
            interner.intern_string("contr.treatment"),
        ]));
        let values = vec![treatment; keys.len()];
        attrs.push(("contrasts", named_values(heap, interner, keys, values)));
    }
    Ok(with_attributes(
        heap,
        interner,
        RObject::Real(values),
        &attrs,
    ))
}

// Convert automatic row names directly to character labels. Both the
// response and the design use this exact order, including after subset.
fn row_labels(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    frame: ValueId,
    n: usize,
) -> Option<ValueId> {
    let rows = get_attrib(heap, interner, frame, "row.names")?;
    match heap.object(rows)? {
        RObject::String(v) if v.len() == n => Some(rows),
        RObject::Integer(ids) if matches!(ids.as_slice(), [r_core::object::NA_INTEGER, count] if count.unsigned_abs() as usize == n) => {
            Some(heap.alloc(RObject::String(
                (1..=n).map(|i| interner.intern_integer(i as i32)).collect(),
            )))
        }
        RObject::Integer(ids) if ids.len() == n && ids.iter().all(|&i| i > 0) => Some(heap.alloc(
            RObject::String(ids.iter().map(|&i| interner.intern_integer(i)).collect()),
        )),
        _ => None,
    }
}

// Called after data[[1L]] has dispatched. Leave classed responses, matrix
// dimnames, conversion warnings and nonstandard row labels to model.response.
pub(in crate::primitives) fn numeric_response(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller, 2, &roots)?;
    let (frame, y) = (values[0], values[1]);
    let Some(slot) = heap.get(y) else {
        return Ok(ValueId::NIL);
    };
    if slot.flags.s4() || slot.attrib != ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    let RObject::Real(v) = &slot.body else {
        return Ok(ValueId::NIL);
    };
    let n = v.len();
    if n == 0 || n > i32::MAX as usize {
        return Ok(ValueId::NIL);
    }
    heap.check_allocation(n, size_of::<f64>() + size_of::<InternedStr>())?;
    let body = RObject::Real(v.clone());
    let Some(rows) = row_labels(heap, interner, frame, n) else {
        return Ok(ValueId::NIL);
    };
    Ok(with_attributes(heap, interner, body, &[("names", rows)]))
}
