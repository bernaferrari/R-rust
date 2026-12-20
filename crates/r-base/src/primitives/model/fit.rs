//! Assemble the two stats result layouts for an unpivoted, full-rank
//! single-response fit. The R wrappers handle rank deficiency, matrix
//! responses and reinserting observations that received zero weight.
use super::*;

pub(in crate::primitives) fn lm_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller, 5, &roots)?;
    let (z, x, residuals, fitted, weights) =
        (values[0], values[1], values[2], values[3], values[4]);
    let invalid = || EvalError::TypeError("invalid least squares result");
    let (n, p) = matrix_rows_cols(heap, interner, x).ok_or_else(invalid)?;
    let Some(RObject::List(parts)) = heap.object(z) else {
        return Err(invalid().into());
    };
    // These are the fields returned by the registered Cdqrls adapter.
    let &[qr, coef, _, effects, rank, pivot, qraux, tol, _] = parts.as_slice() else {
        return Err(invalid().into());
    };
    if p > n
        || n > i32::MAX as usize
        || !matches!(heap.object(rank), Some(RObject::Integer(v)) if v.as_slice() == [p as i32])
        || !matches!(heap.object(coef), Some(RObject::Real(v)) if v.len() == p)
        || !matches!(heap.object(effects), Some(RObject::Real(v)) if v.len() == n)
    {
        return Err(invalid().into());
    }
    heap.check_allocation(n, size_of::<InternedStr>())?;
    let columns = get_attrib(heap, interner, x, "dimnames")
        .and_then(|id| match heap.object(id) {
            Some(RObject::List(dims)) => dims.get(1).copied(),
            _ => None,
        })
        .unwrap_or(ValueId::NIL);
    let columns = if columns == ValueId::NIL {
        let labels = (1..=p)
            .map(|j| interner.intern_string(&format!("x{j}")))
            .collect();
        heap.alloc(RObject::String(labels))
    } else {
        columns
    };
    let Some(RObject::String(labels)) = heap.object(columns) else {
        return Err(invalid().into());
    };
    if labels.len() != p {
        return Err(invalid().into());
    }
    let mut effect_names = Vec::with_capacity(n);
    effect_names.extend_from_slice(labels);
    effect_names.resize(n, interner.intern_string(""));
    let effect_names = heap.alloc(RObject::String(effect_names));
    let coef = copy_with_attrib(heap, interner, coef, "names", columns)?;
    let effects = copy_with_attrib(heap, interner, effects, "names", effect_names)?;
    let qr = named_list(
        heap,
        interner,
        vec![
            ("qr", qr),
            ("qraux", qraux),
            ("pivot", pivot),
            ("tol", tol),
            ("rank", rank),
        ],
    )?;
    let class = heap.alloc(RObject::String(vec![interner.intern_string("qr")]));
    arithmetic::install_attribute_in_place(heap, interner, qr, "class", class);
    let assign = get_attrib(heap, interner, x, "assign").unwrap_or(ValueId::NIL);
    let df = heap.alloc(RObject::Integer(vec![(n - p) as i32]));
    let mut result = Vec::with_capacity(9);
    result.extend([("coefficients", coef), ("residuals", residuals)]);
    if weights == ValueId::NIL {
        result.extend([
            ("effects", effects),
            ("rank", rank),
            ("fitted.values", fitted),
        ]);
    } else {
        result.extend([
            ("fitted.values", fitted),
            ("effects", effects),
            ("weights", weights),
            ("rank", rank),
        ]);
    }
    result.extend([("assign", assign), ("qr", qr), ("df.residual", df)]);
    named_list(heap, interner, result)
}
