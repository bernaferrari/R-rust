//! Interpolation (`approx`), cubic/monotone spline, and smoothing-spline adapters.

use super::super::*;
use super::helpers::{invalid_state_argument, named_list_element, strict_real_vector};

/// Complete, distinct, ordinary real coordinates need just one sort.
/// Return NULL for ties (including signed zeros), missing coordinates,
/// attributed inputs and other xy.coords forms, so the R wrapper retains
/// its original warnings, tie callbacks and missing-value policy.
pub(in crate::primitives) fn interpolation_knots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller, 2, &roots)?;
    let &[x, y] = values.as_slice() else {
        return Ok(ValueId::NIL);
    };
    let plain = |id| {
        heap.get(id).and_then(|slot| match &slot.body {
            RObject::Real(v) if slot.attrib == ValueId::NIL && !slot.flags.s4() => {
                Some(v.as_slice())
            }
            _ => None,
        })
    };
    let (Some(xs), Some(ys)) = (plain(x), plain(y)) else {
        return Ok(ValueId::NIL);
    };
    if xs.len() != ys.len() || xs.iter().chain(ys).any(|v| v.is_nan()) {
        return Ok(ValueId::NIL);
    }
    let (x, y) = if xs.windows(2).all(|w| w[0] < w[1]) {
        (x, y)
    } else {
        heap.check_allocation(xs.len(), 4 * size_of::<f64>())?;
        let mut pairs: Vec<_> = xs.iter().copied().zip(ys.iter().copied()).collect();
        pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        if pairs.windows(2).any(|w| w[0].0 == w[1].0) {
            return Ok(ValueId::NIL);
        }
        let (xs, ys) = pairs.into_iter().unzip();
        (
            roots.protect(heap.alloc(RObject::Real(xs))),
            roots.protect(heap.alloc(RObject::Real(ys))),
        )
    };
    let kept = roots.protect(heap.alloc(RObject::Logical(vec![0])));
    named_list(
        heap,
        interner,
        vec![
            ("x", x),
            ("y", y),
            ("keptNA", kept),
            ("notNA", ValueId::NIL),
        ],
    )
}

pub(in crate::primitives) fn spline_coef_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(EvalError::TypeError("SplineCoef expects 3 arguments").into());
    }
    let method = first_as_integer(heap, values[0]);
    let x = reals_of_value(heap, values[1]).map_err(RSignal::from)?;
    let y = reals_of_value(heap, values[2]).map_err(RSignal::from)?;
    if x.len() != y.len() {
        return Err(EvalError::TypeError("inputs of different lengths").into());
    }
    let (b, c, d) = r_stats::splines::spline_coef(method, &x, &y);
    let method_obj = heap.alloc(RObject::Integer(vec![method]));
    let n_obj = if x.len() <= i32::MAX as usize {
        heap.alloc(RObject::Integer(vec![x.len() as i32]))
    } else {
        heap.alloc(RObject::Real(vec![x.len() as f64]))
    };
    let x_obj = heap.alloc(RObject::Real(x));
    let y_obj = heap.alloc(RObject::Real(y));
    let b_obj = heap.alloc(RObject::Real(b));
    let c_obj = heap.alloc(RObject::Real(c));
    let d_obj = heap.alloc(RObject::Real(d));
    named_list(
        heap,
        interner,
        vec![
            ("method", method_obj),
            ("n", n_obj),
            ("x", x_obj),
            ("y", y_obj),
            ("b", b_obj),
            ("c", c_obj),
            ("d", d_obj),
        ],
    )
}

#[allow(clippy::too_many_arguments)]
fn approx1_gnu(
    v: f64,
    x: &[f64],
    y: &[f64],
    method: i32,
    ylow: f64,
    yhigh: f64,
    f1: f64,
    f2: f64,
) -> f64 {
    if x.is_empty() {
        return f64::NAN;
    }
    let mut i = 0usize;
    let mut j = x.len() - 1;
    if v < x[i] {
        return ylow;
    }
    if v > x[j] {
        return yhigh;
    }
    while i + 1 < j {
        let ij = (i + j) / 2;
        if v < x[ij] {
            j = ij;
        } else {
            i = ij;
        }
    }
    if v == x[j] {
        return y[j];
    }
    if v == x[i] {
        return y[i];
    }
    if method == 1 {
        // GNU's hardware arithmetic propagates the NA_real payload through
        // the interpolation formula. Rust/LLVM is free to canonicalize NaNs
        // in fused arithmetic, so retain the payload explicitly when either
        // endpoint carries GNU's NA rather than an ordinary NaN.
        if y[i].to_bits() == r_core::object::NA_REAL_BITS
            || y[j].to_bits() == r_core::object::NA_REAL_BITS
        {
            return f64::from_bits(r_core::object::NA_REAL_BITS);
        }
        let ratio = (v - x[i]) / (x[j] - x[i]);
        (y[j] - y[i]).mul_add(ratio, y[i])
    } else {
        let left_na = f1 != 0.0 && y[i].to_bits() == r_core::object::NA_REAL_BITS;
        let right_na = f2 != 0.0 && y[j].to_bits() == r_core::object::NA_REAL_BITS;
        if left_na || right_na {
            return f64::from_bits(r_core::object::NA_REAL_BITS);
        }
        (if f1 != 0.0 { y[i] * f1 } else { 0.0 }) + (if f2 != 0.0 { y[j] * f2 } else { 0.0 })
    }
}

fn approx_test_gnu(x: &[f64], y: &[f64], method: i32, f: f64, na_rm: bool) -> Result<(), RSignal> {
    match method {
        1 => {}
        2 => {
            if !f.is_finite() || !(0.0..=1.0).contains(&f) {
                return Err(EvalError::TypeError("approx(): invalid f value").into());
            }
        }
        _ => return Err(EvalError::TypeError("approx(): invalid interpolation method").into()),
    }
    if na_rm {
        for i in 0..x.len().min(y.len()) {
            if x[i].is_nan() || y[i].is_nan() {
                return Err(
                    EvalError::TypeError("approx(): attempted to interpolate NA values").into(),
                );
            }
        }
    } else {
        for &xv in x {
            if xv.is_nan() {
                return Err(EvalError::TypeError(
                    "approx(x,y, .., na.rm=FALSE): NA values in x are not allowed",
                )
                .into());
            }
        }
    }
    Ok(())
}

fn scalar_real_coerce(heap: &Heap, value: ValueId) -> f64 {
    match heap.object(value) {
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(f64::NAN),
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => values
            .first()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    v as f64
                }
            })
            .unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

pub(in crate::primitives) fn approx_test_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(EvalError::TypeError("ApproxTest expects 5 arguments").into());
    }
    let (Some(RObject::Real(x)), Some(RObject::Real(y))) =
        (heap.object(values[0]), heap.object(values[1]))
    else {
        return Err(invalid_state_argument());
    };
    let method = first_as_integer(heap, values[2]);
    let f = scalar_real_coerce(heap, values[3]);
    let na_rm = first_as_logical(heap, values[4]).is_some_and(|v| v != 0);
    approx_test_gnu(x, y, method, f, na_rm)?;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn approx_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 8 {
        return Err(EvalError::TypeError("Approx expects 8 arguments").into());
    }
    let (Some(RObject::Real(x)), Some(RObject::Real(y))) =
        (heap.object(values[0]), heap.object(values[1]))
    else {
        return Err(invalid_state_argument());
    };
    let xout = reals_of_value(heap, values[2]).map_err(RSignal::from)?;
    let method = first_as_integer(heap, values[3]);
    let yleft = scalar_real_coerce(heap, values[4]);
    let yright = scalar_real_coerce(heap, values[5]);
    let f = scalar_real_coerce(heap, values[6]);
    let na_rm = first_as_logical(heap, values[7]).is_some_and(|v| v != 0);
    let _ = na_rm;
    let f2 = f;
    let f1 = 1.0 - f;
    let out: Vec<f64> = xout
        .iter()
        .map(|&v| {
            if v.is_nan() {
                v
            } else {
                approx1_gnu(v, x, y, method, yleft, yright, f1, f2)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

pub(in crate::primitives) fn mono_fc_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("monoFC_m expects 2 arguments").into());
    }
    let mut m = match heap.object(values[0]) {
        Some(RObject::Integer(items)) => items
            .iter()
            .map(|&x| {
                if x == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    x as f64
                }
            })
            .collect(),
        Some(RObject::Real(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("Argument m must be numeric").into()),
    };
    if m.len() < 2 {
        return Err(EvalError::TypeError("length(m) must be at least two").into());
    }
    let slopes = match heap.object(values[1]) {
        Some(RObject::Real(items)) if items.len() + 1 == m.len() => items.clone(),
        _ => {
            return Err(EvalError::TypeError(
                "Argument Sx must be numeric vector one shorter than m[]",
            )
            .into());
        }
    };
    r_stats::splines::mono_fc_mod(&mut m, &slopes);
    Ok(heap.alloc(RObject::Real(m)))
}

pub(in crate::primitives) fn spline_eval_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("SplineEval expects 2 arguments").into());
    }
    let xout = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let z = values[1];
    let method_value =
        named_list_element(heap, interner, z, "method").ok_or_else(invalid_state_argument)?;
    let n_value = named_list_element(heap, interner, z, "n").ok_or_else(invalid_state_argument)?;
    let x_value = named_list_element(heap, interner, z, "x").ok_or_else(invalid_state_argument)?;
    let y_value = named_list_element(heap, interner, z, "y").ok_or_else(invalid_state_argument)?;
    let b_value = named_list_element(heap, interner, z, "b").ok_or_else(invalid_state_argument)?;
    let c_value = named_list_element(heap, interner, z, "c").ok_or_else(invalid_state_argument)?;
    let d_value = named_list_element(heap, interner, z, "d").ok_or_else(invalid_state_argument)?;
    let method = first_as_integer(heap, method_value);
    let nx = match heap.object(n_value) {
        Some(RObject::Integer(items)) => {
            items.first().copied().unwrap_or(r_core::object::NA_INTEGER) as isize
        }
        Some(RObject::Real(items)) => items.first().copied().unwrap_or(f64::NAN) as isize,
        _ => r_core::object::NA_INTEGER as isize,
    };
    if nx < 0 {
        return Err(invalid_state_argument());
    }
    let nx = nx as usize;
    let x_all = strict_real_vector(heap, x_value).ok_or_else(invalid_state_argument)?;
    let y_all = strict_real_vector(heap, y_value).ok_or_else(invalid_state_argument)?;
    let b_all = strict_real_vector(heap, b_value).ok_or_else(invalid_state_argument)?;
    let c_all = strict_real_vector(heap, c_value).ok_or_else(invalid_state_argument)?;
    let d_all = strict_real_vector(heap, d_value).ok_or_else(invalid_state_argument)?;
    if x_all.len() < nx
        || y_all.len() < nx
        || b_all.len() < nx
        || c_all.len() < nx
        || d_all.len() < nx
    {
        return Err(invalid_state_argument());
    }
    let out = r_stats::splines::spline_eval(
        method,
        &xout,
        &x_all[..nx],
        &y_all[..nx],
        &b_all[..nx],
        &c_all[..nx],
        &d_all[..nx],
    );
    Ok(heap.alloc(RObject::Real(out)))
}

/// `.spline_fit` exactly as qsbart's rbart entry arranges — logical
/// inputs only, scratch owned inside, named outputs as the wrapper reads.
pub(in crate::primitives) fn spline_fit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 10)?;
    let penalty = real_values(heap, operands[0])
        .first()
        .copied()
        .unwrap_or(1.0);
    let dofoff = real_values(heap, operands[1])
        .first()
        .copied()
        .unwrap_or(0.0);
    let xbar = real_values(heap, operands[2]);
    let ybar = real_values(heap, operands[3]);
    let wbar = real_values(heap, operands[4]);
    let ssw = real_values(heap, operands[5])
        .first()
        .copied()
        .unwrap_or(0.0);
    let knot = real_values(heap, operands[6]);
    let iparms: Vec<f64> = real_values(heap, operands[7]);
    let spar_in = real_values(heap, operands[8])
        .first()
        .copied()
        .unwrap_or(0.0);
    let parms: Vec<f64> = real_values(heap, operands[9]);

    let n = xbar.len();
    if knot.len() < 8 {
        return Err(EvalError::Condition("spline: knot vector too short".to_string()).into());
    }
    if ybar.len() != n || !(wbar.len() == n || wbar.len() == 1) {
        return Err(EvalError::Condition("spline: conflicting input lengths".to_string()).into());
    }
    if iparms.len() < 4 || parms.len() < 5 {
        return Err(EvalError::Condition("spline: parameter vectors too short".to_string()).into());
    }
    if n == 0 {
        return Err(EvalError::Condition("spline: empty input".to_string()).into());
    }
    // All inputs must be finite because the banded Cholesky factorization
    // cannot accept NA or infinite entries.
    if !penalty.is_finite()
        || !dofoff.is_finite()
        || !ssw.is_finite()
        || xbar
            .iter()
            .chain(ybar.iter())
            .chain(wbar.iter())
            .chain(knot.iter())
            .any(|v| !v.is_finite())
        || iparms.iter().chain(parms.iter()).any(|v| !v.is_finite())
    {
        return Err(EvalError::Condition("spline: non-finite input".to_string()).into());
    }
    if knot.windows(2).any(|w| w[1] < w[0]) {
        return Err(EvalError::Condition("spline: knots must be nondecreasing".to_string()).into());
    }
    // the clamped cubic arrangement exactly as the wrapper's construction
    // arranges — three repetitions clamping each end, the interior knots
    // nondecreasing between them
    if !(knot[0] == knot[1] && knot[1] == knot[2] && knot[2] == knot[3]) {
        return Err(EvalError::Condition(
            "spline: knot vector is not clamped at the lower end".to_string(),
        )
        .into());
    }
    let kl = knot.len();
    if !(knot[kl - 1] == knot[kl - 2]
        && knot[kl - 2] == knot[kl - 3]
        && knot[kl - 3] == knot[kl - 4])
    {
        return Err(EvalError::Condition(
            "spline: knot vector is not clamped at the upper end".to_string(),
        )
        .into());
    }
    if knot[0] >= knot[kl - 1] {
        return Err(EvalError::Condition("spline: knot range is empty".to_string()).into());
    }
    // xbar must be strictly increasing within the knot range as required by
    // bsplvb's interval search; out-of-range values would fall outside the grid.
    if xbar.windows(2).any(|w| w[1] <= w[0]) {
        return Err(EvalError::Condition(
            "spline: x values must be strictly increasing".to_string(),
        )
        .into());
    }
    if xbar[0] < knot[0] || xbar[n - 1] > knot[kl - 1] {
        return Err(
            EvalError::Condition("spline: x values outside the knot range".to_string()).into(),
        );
    }
    if wbar.iter().any(|w| *w < 0.0) {
        return Err(
            EvalError::Condition("spline: weights must be non-negative".to_string()).into(),
        );
    }
    if wbar.iter().all(|w| *w == 0.0) {
        return Err(
            EvalError::Condition("spline: some weights should be positive".to_string()).into(),
        );
    }
    let nk = knot.len() - 4;
    // Compute the scratch requirement using the wrapper's (17+1)*nk+1 formula
    // and check total bytes against the session memory budget.
    let scratch_elems = 18usize
        .checked_mul(nk)
        .and_then(|v| v.checked_add(1))
        .ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "spline: dimensions too large".to_string(),
            ))
        })?;
    let total_elems = scratch_elems
        .checked_add(4 * nk)
        .and_then(|v| v.checked_add(3 * n))
        .ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "spline: dimensions too large".to_string(),
            ))
        })?;
    let bytes = total_elems.checked_mul(8).ok_or_else(|| {
        RSignal::from(EvalError::Condition(
            "spline: dimensions too large".to_string(),
        ))
    })?;
    let cap = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);
    if bytes > cap {
        return Err(EvalError::Condition("spline: dimensions too large".to_string()).into());
    }
    // weights broadcast exactly as the no-wgts arrangement arranges
    let wbar = if wbar.len() == 1 {
        vec![wbar[0]; n]
    } else {
        wbar
    };

    let icrit = iparms[0] as i32;
    let ispar = iparms[1] as i32;
    let iter = iparms[2] as i32;
    let spar_is_lambda = iparms[3] as i32 == 1;
    let lev_len = if icrit == 0 { 1 } else { n };
    let res = r_stats::spline::rbart_fit(
        penalty,
        dofoff,
        &xbar,
        &ybar,
        &wbar,
        ssw,
        &knot,
        icrit,
        ispar,
        iter,
        spar_is_lambda,
        spar_in,
        parms[0],
        parms[1],
        parms[2],
        parms[3],
        lev_len,
        4,
        1,
    );

    let _mklist = |heap: &mut Heap,
                   interner: &mut SymbolInterner,
                   entries: Vec<(&str, RObject)>|
     -> ValueId {
        let mut names = Vec::new();
        let mut values = Vec::new();
        for (nm, obj) in entries {
            names.push(interner.intern_string(nm));
            values.push(heap.alloc(obj));
        }
        let list = heap.alloc(RObject::List(values));
        let names_id = heap.alloc(RObject::String(names));
        copy_with_attrib(heap, interner, list, "names", names_id).unwrap_or(list)
    };
    // the names exactly as the .Fortran copies carry them — the wrapper
    // indexes parms by name and print reads ispar/iter by name
    let named =
        |heap: &mut Heap, interner: &mut SymbolInterner, vals: Vec<f64>, nms: &[&str]| -> ValueId {
            let v = heap.alloc(RObject::Real(vals));
            let ids: Vec<_> = nms.iter().map(|s| interner.intern_string(s)).collect();
            let nms_id = heap.alloc(RObject::String(ids));
            copy_with_attrib(heap, interner, v, "names", nms_id).unwrap_or(v)
        };
    let parms_id = named(
        heap,
        interner,
        vec![res.lspar, parms[1], parms[2], parms[3], res.ratio],
        &["low", "high", "tol", "eps", "ratio"],
    );
    let iparms_id = named(
        heap,
        interner,
        vec![icrit as f64, ispar as f64, res.iter as f64, iparms[3]],
        &["icrit", "ispar", "iter", ""],
    );
    let scratch_id = heap.alloc(RObject::Real(res.scratch));
    let entries: Vec<(&str, ValueId)> = vec![
        ("coef", heap.alloc(RObject::Real(res.coef))),
        ("ty", heap.alloc(RObject::Real(res.ty))),
        ("lev", heap.alloc(RObject::Real(res.lev))),
        ("spar", heap.alloc(RObject::Real(vec![res.spar]))),
        ("parms", parms_id),
        ("crit", heap.alloc(RObject::Real(vec![res.crit]))),
        ("iparms", iparms_id),
        ("ier", heap.alloc(RObject::Integer(vec![res.ier]))),
        ("scratch", scratch_id),
    ];
    let mut names = Vec::new();
    let mut values = Vec::new();
    for (nm, id) in entries {
        names.push(interner.intern_string(nm));
        values.push(id);
    }
    let list = heap.alloc(RObject::List(values));
    let names_id = heap.alloc(RObject::String(names));
    Ok(copy_with_attrib(heap, interner, list, "names", names_id).unwrap_or(list))
}

/// `.spline_eval` exactly as bvalus arranges — bvalue per point.
pub(in crate::primitives) fn spline_eval_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let knot = real_values(heap, operands[0]);
    let coef = real_values(heap, operands[1]);
    let x = real_values(heap, operands[2]);
    let deriv = real_values(heap, operands[3])
        .first()
        .copied()
        .unwrap_or(0.0) as i32;
    if knot.len() < 8 {
        return Err(EvalError::Condition("spline_eval: knot vector too short".to_string()).into());
    }
    if knot.iter().any(|v| !v.is_finite()) {
        return Err(EvalError::Condition("spline_eval: non-finite knots".to_string()).into());
    }
    if knot.windows(2).any(|w| w[1] < w[0]) {
        return Err(
            EvalError::Condition("spline_eval: knots must be nondecreasing".to_string()).into(),
        );
    }
    if deriv < 0 {
        return Err(EvalError::Condition(
            "spline_eval: derivative order must be non-negative".to_string(),
        )
        .into());
    }
    let nk = knot.len() - 4;
    if nk < 4 {
        return Err(EvalError::Condition(
            "spline_eval: too few knots for a cubic spline".to_string(),
        )
        .into());
    }
    if coef.len() != nk {
        return Err(EvalError::Condition(
            "spline_eval: coef length inconsistent with knots".to_string(),
        )
        .into());
    }
    if coef.iter().any(|v| !v.is_finite()) {
        return Err(
            EvalError::Condition("spline_eval: non-finite coefficients".to_string()).into(),
        );
    }
    // nonfinite queries evaluate to NA exactly as the arrangement's
    // interval search leaves them — never a panic path
    let out: Vec<f64> = x
        .iter()
        .map(|xi| {
            if xi.is_finite() {
                r_stats::spline::bvalus(&knot, &coef, &[*xi], deriv)[0]
            } else {
                f64::NAN
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}
