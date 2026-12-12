//! graphics/src/plot.c on devices without a locator callback. No event is
//! accepted, but the R wrappers still expect the native result pairlists.
use super::*;

pub(super) fn query(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    symbol: &str,
    v: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let locator = symbol == "C_locator";
    let required = if locator { 2 } else { 8 };
    // Both entry points also take named graphical parameters in ...
    if v.len() < required {
        return Err(incorrect_foreign_count(symbol, v.len(), required));
    }
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let roots = heap.eval.eval_roots.frame();
    if locator {
        let n = first_as_integer(heap, v[0]);
        if n <= 0 {
            return Err(EvalError::TypeError("invalid number of points in locator()").into());
        }
        if !matches!(heap.object(v[1]),Some(RObject::String(s)) if s.len()==1) {
            return Err(EvalError::TypeError("invalid plot type").into());
        }
        let n = n as usize;
        heap.check_allocation(n, 2 * size_of::<f64>())?;
        // Keep the two dense buffers within signed 32-bit byte addressing
        // on native hosts too, including sessions with no configured cap.
        if n > i32::MAX as usize / (2 * size_of::<f64>()) {
            return Err(EvalError::TypeError("allocation is too large").into());
        }
        let coord = |heap: &mut Heap| -> Result<ValueId, EvalError> {
            let mut values = Vec::new();
            values
                .try_reserve_exact(n)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            values.resize(n, f64::from_bits(r_core::object::NA_REAL_BITS));
            Ok(heap.alloc(RObject::Real(values)))
        };
        let x = roots.protect(coord(heap)?);
        let y = roots.protect(coord(heap)?);
        let count = roots.protect(heap.alloc(RObject::Integer(vec![0])));
        return Ok(value_pairlist(heap, &[x, y, count]));
    }
    if first_as_integer(heap, v[3]) <= 0 {
        return Err(EvalError::TypeError("invalid number of points in identify()").into());
    }
    let (
        Some(RObject::Real(x)),
        Some(RObject::Real(y)),
        Some(RObject::String(labels)),
        Some(RObject::Real(_)),
    ) = (
        heap.object(v[0]),
        heap.object(v[1]),
        heap.object(v[2]),
        heap.object(v[5]),
    )
    else {
        return Err(EvalError::TypeError("incorrect argument type").into());
    };
    let tol = first_real(heap, v[6]).unwrap_or(f64::NAN);
    if tol <= 0.
        || tol.is_nan()
        || matches!(heap.object(v[6]),Some(RObject::Logical(s)) if s.first()==Some(&i32::MIN))
    {
        return Err(EvalError::TypeError("invalid 'tolerance' value").into());
    }
    for (i, name) in [(4, "plot"), (7, "atpen")] {
        if alpha_flag(heap, interner, v[i]).is_none() {
            return Err(EvalError::Condition(format!("invalid '{name}' value")).into());
        }
    }
    if labels.is_empty() {
        return Err(EvalError::TypeError("zero-length 'labels' specified").into());
    }
    let n = x.len();
    if n != y.len() {
        return Err(EvalError::TypeError("different argument lengths").into());
    }
    if labels.len() > n {
        conditions::signal_warning(heap, interner, "more 'labels' than points", env)?;
    }
    heap.check_allocation(n, 3 * size_of::<i32>())?;
    let selected = roots.protect(heap.alloc(RObject::Logical(vec![0; n])));
    let pos = roots.protect(heap.alloc(RObject::Integer(vec![0; n])));
    let order = roots.protect(heap.alloc(RObject::Integer(vec![0; n])));
    Ok(value_pairlist(heap, &[selected, pos, order]))
}
