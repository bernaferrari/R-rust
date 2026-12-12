//! Reverse communication for stats::nlminb. The numerical driver owns no
//! heap references. Only this adapter evaluates callbacks and publishes
//! working vectors to R.
use super::*;

const WORK: &str = "invalid PORT workspace";

struct Work {
    iv: Vec<i32>,
    v: Vec<f64>,
    _charge: r_core::heap::DiagnosticCharge,
}

impl Work {
    fn read(heap: &mut Heap, iv: ValueId, v: ValueId, n: usize) -> Result<Self, EvalError> {
        let (Some(RObject::Integer(i)), Some(RObject::Real(f))) = (heap.object(iv), heap.object(v))
        else {
            return Err(EvalError::TypeError(WORK));
        };
        if i.len() < 78usize.saturating_add(n.saturating_mul(3))
            || f.len() < 130usize.saturating_add(n.saturating_mul(n.saturating_add(27)) / 2)
        {
            return Err(EvalError::TypeError(WORK));
        }
        // The state machine may call back into R between any two steps.
        // Account for the local work arrays, x, scale, bounds and gradient.
        let bytes = size_of_val(i.as_slice())
            .saturating_add(size_of_val(f.as_slice()))
            .saturating_add(n.saturating_mul(5 * size_of::<f64>()));
        let charge = heap.reserve_diagnostic(bytes)?;
        match (heap.object(iv), heap.object(v)) {
            (Some(RObject::Integer(i)), Some(RObject::Real(f))) => Ok(Self {
                iv: i.clone(),
                v: f.clone(),
                _charge: charge,
            }),
            _ => Err(EvalError::TypeError(WORK)),
        }
    }

    fn publish(&self, heap: &mut Heap, iv: ValueId, v: ValueId) -> Result<(), EvalError> {
        if !matches!(heap.object(iv), Some(RObject::Integer(i)) if i.len() == self.iv.len())
            || !matches!(heap.object(v), Some(RObject::Real(f)) if f.len() == self.v.len())
        {
            return Err(EvalError::TypeError(WORK));
        }
        if let Some(RObject::Integer(out)) = heap.object_mut(iv) {
            out.copy_from_slice(&self.iv);
        }
        if let Some(RObject::Real(out)) = heap.object_mut(v) {
            out.copy_from_slice(&self.v);
        }
        Ok(())
    }
}

pub(super) fn ivset(heap: &mut Heap, args: &[ValueId]) -> EvalResult {
    let &[kind, iv, v] = args else {
        return Err(EvalError::TypeError(WORK).into());
    };
    let mut work = Work::read(heap, iv, v, 0)?;
    r_stats::port::ivset(
        coercion::first_as_integer(heap, kind),
        &mut work.iv,
        &mut work.v,
    )
    .map_err(EvalError::TypeError)?;
    work.publish(heap, iv, v)?;
    Ok(ValueId::NIL)
}

fn bind_parameters(
    heap: &mut Heap,
    rho: ValueId,
    symbol: r_core::intern::SymId,
    template: ValueId,
    x: &[f64],
) -> Result<(), EvalError> {
    // Publish a new vector after every callback. A saved argument must
    // remain a snapshot even if the next step mutates x in place.
    heap.check_allocation(x.len(), size_of::<f64>())?;
    let value = heap.alloc(RObject::Real(x.to_vec()));
    coercion::copy_shallow_attributes(heap, template, value);
    if r_core::env::lookup_in_frame(heap, rho, symbol).is_some_and(|b| b.active || b.locked) {
        return Err(EvalError::TypeError("cannot replace '.par' binding"));
    }
    r_core::env::define(heap, rho, symbol, value)
        .map_err(|_| EvalError::TypeError("cannot replace '.par' binding"))
}

fn trace(heap: &mut Heap, names: &SymbolInterner, iteration: i32, fx: f64, x: &[f64]) {
    let [Err(objective), Err(parameter)] = &printing::parse_format_pieces("%#14.8g%#8g")[..] else {
        return;
    };
    let scalar = heap.alloc(RObject::Real(vec![fx]));
    let text = printing::format_spec(heap, names, objective, scalar, 0);
    heap.emit(&format!("{iteration:3}:{text}:"));
    for &p in x {
        if let Some(RObject::Real(cell)) = heap.object_mut(scalar) {
            cell[0] = p;
        }
        let text = printing::format_spec(heap, names, parameter, scalar, 0);
        heap.emit(" ");
        heap.emit(&text);
    }
    heap.emit("\n");
}

pub(super) fn minimize(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: &[ValueId],
    caller: ValueId,
) -> EvalResult {
    let &[objective, gradient, hessian, rho, lo, hi, scale, iv, v] = args else {
        return Err(EvalError::TypeError(WORK).into());
    };
    if rho == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    if !matches!(heap.object(rho), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("'rho' must be an environment").into());
    }
    let n = match heap.object(scale) {
        Some(RObject::Real(x)) if !x.is_empty() => x.len(),
        _ => {
            return Err(
                EvalError::TypeError("'d' must be a nonempty numeric (double) vector").into(),
            );
        }
    };
    if hessian != ValueId::NIL && gradient == ValueId::NIL {
        return Err(
            EvalError::TypeError("When Hessian defined must also have gradient defined").into(),
        );
    }
    let symbol = names.intern_symbol(".par");
    let template = r_core::env::lookup_in_frame(heap, rho, symbol)
        .filter(|b| !b.active)
        .map(|b| b.value)
        .filter(|&id| matches!(heap.object(id), Some(RObject::Real(x)) if x.len()==n))
        .ok_or_else(|| {
            EvalError::Condition(format!(
                "environment 'rho' must contain a numeric (double) vector '.par' of length {n}"
            ))
        })?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(template);
    roots.protect(caller);
    let mut work = Work::read(heap, iv, v, n)?;
    if work.iv[0] != 12 {
        return Err(EvalError::TypeError(WORK).into());
    }
    let doubles = |id| match heap.object(id) {
        Some(RObject::Real(x)) if x.len() == n => Ok(x.clone()),
        _ => Err(EvalError::TypeError(
            "'lower' and 'upper' must be numeric (double) vectors",
        )),
    };
    let mut x = doubles(template)?;
    let mut d = doubles(scale)?;
    let bounds = if vector_length(heap, lo) == Some(n) && vector_length(heap, hi) == Some(n) {
        Some((doubles(lo)?, doubles(hi)?))
    } else {
        None
    };
    let bounds = bounds.as_ref().map(|(l, u)| (l.as_slice(), u.as_slice()));
    let mut grad = (gradient != ValueId::NIL).then(|| vec![0.; n]);
    let packed = if hessian == ValueId::NIL {
        0
    } else {
        n.checked_mul(n + 1).ok_or(EvalError::TypeError(WORK))? / 2
    };
    let _charge = heap.reserve_diagnostic(packed.saturating_mul(size_of::<f64>()))?;
    let mut h = vec![0.; packed];
    let mut fx = f64::INFINITY;
    loop {
        heap.check_numerical_limits()?;
        let step = r_stats::port::Iteration {
            bounds,
            d: &mut d,
            fx,
            g: grad.as_deref_mut(),
            iv: &mut work.iv,
            v: &mut work.v,
            x: &mut x,
        };
        let report = |i, value, parameters: &[f64]| trace(heap, names, i, value, parameters);
        if h.is_empty() {
            step.advance(report)
        } else {
            step.advance_hessian(&mut h, report)
        }
        .map_err(EvalError::TypeError)?;
        // A callback may inspect the reverse-communication request and
        // counters. Never import untrusted workspace offsets back from R.
        work.publish(heap, iv, v)?;
        bind_parameters(heap, rho, symbol, template, &x)?;
        let frame = heap.eval.eval_roots.frame();
        if work.iv[0] == 2
            && let Some(g) = grad.as_mut()
        {
            let result = frame.protect(eval(heap, names, gradient, rho)?);
            let real = frame.protect(coercion::coerce_real(heap, names, result)?);
            let Some(RObject::Real(values)) = heap
                .object(real)
                .filter(|obj| matches!(obj, RObject::Real(v) if v.len()==n))
            else {
                return Err(EvalError::Condition(format!(
                    "gradient function must return a numeric vector of length {n}"
                ))
                .into());
            };
            if values.iter().any(|v| v.is_nan()) {
                return Err(EvalError::TypeError("NA/NaN gradient evaluation").into());
            }
            g.copy_from_slice(values);
            if !h.is_empty() {
                let result = frame.protect(eval(heap, names, hessian, rho)?);
                let shape = get_attrib(heap, names, result, "dim").and_then(|id| heap.object(id));
                let Some(RObject::Real(values)) = heap.object(result).filter(|_| matches!(shape,Some(RObject::Integer(dims)) if dims.as_slice()==[n as i32,n as i32])) else {
                    return Err(EvalError::Condition(format!("Hessian function must return a square numeric matrix of order {n}")).into());
                };
                let mut pos = 0;
                for i in 0..n {
                    for j in 0..=i {
                        let &value = values.get(i + j * n).ok_or(EvalError::TypeError(WORK))?;
                        if value.is_nan() {
                            return Err(EvalError::TypeError("NA/NaN Hessian evaluation").into());
                        }
                        h[pos] = value;
                        pos += 1;
                    }
                }
            }
        } else {
            // GNU evaluates the objective once more on termination. Do not
            // use that side effect to overwrite the accepted minimum in V.
            let result = frame.protect(eval(heap, names, objective, rho)?);
            let real = frame.protect(coercion::coerce_real(heap, names, result)?);
            fx = r_core::prim::first_real(heap, real).unwrap_or(f64::NAN);
            if fx.is_nan() {
                signal_warning(heap, names, "NA/NaN function evaluation", caller)?;
                fx = f64::INFINITY;
            }
        }
        if work.iv[0] >= 3 {
            break;
        }
    }
    bind_parameters(heap, rho, symbol, template, &x)?;
    work.publish(heap, iv, v)?;
    Ok(ValueId::NIL)
}
