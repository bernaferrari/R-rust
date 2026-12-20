//! ARIMA, Kalman filter/smoother, `getQ0`, `TSconv`, and `pacf1` adapters and primitives.

use super::super::*;
use super::helpers::{
    invalid_state_argument, named_list_element, scalar_integer_value, scalar_numeric_value,
    strict_integer_vector, strict_real_vector,
};

fn overwrite_real_vector(heap: &mut Heap, target: ValueId, data: &[f64]) -> Result<(), RSignal> {
    match heap.object_mut(target) {
        Some(RObject::Real(values)) if values.len() == data.len() => {
            values.copy_from_slice(data);
            Ok(())
        }
        _ => Err(EvalError::TypeError("invalid argument type").into()),
    }
}

fn real_copy_with_data(heap: &mut Heap, source: ValueId, data: Vec<f64>) -> ValueId {
    let out = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, source, out);
    out
}

fn copy_list_with_updates(
    heap: &mut Heap,
    interner: &SymbolInterner,
    source: ValueId,
    updates: &[(&str, ValueId)],
) -> Result<ValueId, RSignal> {
    let mut items = match heap.object(source) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("invalid argument type").into()),
    };
    let names = get_attrib(heap, interner, source, "names")
        .map(|value| string_vec(heap, interner, value))
        .unwrap_or_default();
    for (name, value) in updates {
        if let Some(index) = names.iter().position(|candidate| candidate == name)
            && index < items.len()
        {
            items[index] = *value;
        }
    }
    let out = heap.alloc(RObject::List(items));
    copy_shallow_attributes(heap, source, out);
    Ok(out)
}

fn state_model_field(
    heap: &Heap,
    interner: &SymbolInterner,
    model: ValueId,
    name: &str,
) -> Result<(ValueId, Vec<f64>), RSignal> {
    let value =
        named_list_element(heap, interner, model, name).ok_or_else(invalid_state_argument)?;
    let data = strict_real_vector(heap, value).ok_or_else(invalid_state_argument)?;
    Ok((value, data))
}

/// GNU's registered ARIMA_Like adapter. Unlike the hidden flat primitive,
/// this is the genuine stateful surface: the specialized recursion writes
/// the final a, P, and Pn state arrays back into the caller's model
/// components, as arimaSS and predict.Arima rely on.
pub(in crate::primitives) fn arima_like_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(EvalError::TypeError("ARIMA_Like expects 4 arguments").into());
    }
    let y = strict_real_vector(heap, values[0]).ok_or_else(|| {
        RSignal::error(EvalError::TypeError(
            "REAL() can only be applied to a 'numeric', not a 'integer'",
        ))
    })?;
    let model = values[1];
    let (_phi_v, phi) = state_model_field(heap, interner, model, "phi")?;
    let (_theta_v, theta) = state_model_field(heap, interner, model, "theta")?;
    let (_delta_v, delta) = state_model_field(heap, interner, model, "Delta")?;
    let (a_v, a) = state_model_field(heap, interner, model, "a")?;
    let (p_v, pcov) = state_model_field(heap, interner, model, "P")?;
    let (pn_v, pn) = state_model_field(heap, interner, model, "Pn")?;
    let up = scalar_integer_value(heap, values[2]);
    let use_resid = scalar_logical_value(heap, values[3]);
    let (ssq, sumlog, nu, resid, a_fin, p_fin, pn_fin) =
        r_stats::arima::arima_like(&y, &phi, &theta, &delta, &a, &pcov, &pn, up);
    overwrite_real_vector(heap, a_v, &a_fin)?;
    overwrite_real_vector(heap, p_v, &p_fin)?;
    overwrite_real_vector(heap, pn_v, &pn_fin)?;
    let nres = heap.alloc(RObject::Real(vec![ssq, sumlog, nu]));
    if !use_resid {
        return Ok(nres);
    }
    let resid = heap.alloc(RObject::Real(resid));
    // GNU allocates a three-element VECSXP and never initializes the third
    // cell; at R level it is a bare NULL element and the list itself has no
    // names attribute.
    Ok(heap.alloc(RObject::List(vec![nres, resid, ValueId::NIL])))
}

fn updated_state_model(
    heap: &mut Heap,
    interner: &SymbolInterner,
    model: ValueId,
    a_update: (ValueId, Vec<f64>),
    p_update: (ValueId, Vec<f64>),
    pn_update: Option<(ValueId, Vec<f64>)>,
) -> Result<ValueId, RSignal> {
    let a_obj = real_copy_with_data(heap, a_update.0, a_update.1);
    let p_obj = real_copy_with_data(heap, p_update.0, p_update.1);
    let mut updates = vec![("a", a_obj), ("P", p_obj)];
    if let Some((pn_source, pn_fin)) = pn_update {
        let pn_obj = real_copy_with_data(heap, pn_source, pn_fin);
        updates.push(("Pn", pn_obj));
    }
    copy_list_with_updates(heap, interner, model, &updates)
}

fn attach_updated_model(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    result: ValueId,
    update: bool,
    model: ValueId,
) -> EvalResult {
    if update {
        copy_with_attrib(heap, interner, result, "mod", model).map_err(RSignal::from)
    } else {
        Ok(result)
    }
}

/// GNU's registered KalmanLike/KalmanRun adapter. The native routine works
/// on a duplicated whole model and exposes that mutated duplicate through
/// the result's `mod` attribute when update=TRUE; the caller's model stays
/// intact, unlike ARIMA_Like's deliberately in-place surface.
pub(in crate::primitives) fn kalman_like_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(EvalError::TypeError("KalmanLike expects 5 arguments").into());
    }
    let y = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let model = values[1];
    let (_z_v, z) = state_model_field(heap, interner, model, "Z")?;
    let (a_v, a) = state_model_field(heap, interner, model, "a")?;
    let (p_v, pcov) = state_model_field(heap, interner, model, "P")?;
    let (_t_v, t_mat) = state_model_field(heap, interner, model, "T")?;
    let (_v_v, v_mat) = state_model_field(heap, interner, model, "V")?;
    let (pn_v, pn) = state_model_field(heap, interner, model, "Pn")?;
    let h = named_list_element(heap, interner, model, "h")
        .map(|value| scalar_numeric_value(heap, value))
        .unwrap_or(f64::NAN);
    let up = scalar_integer_value(heap, values[2]);
    let op = scalar_logical_value(heap, values[3]);
    let update = scalar_logical_value(heap, values[4]);
    let (s2, sl, resid, states, a_fin, p_fin, pn_fin) =
        r_stats::arima::kalman_like(&y, &z, &a, &pcov, &t_mat, &v_mat, h, &pn, up);
    let updated_model = updated_state_model(
        heap,
        interner,
        model,
        (a_v, a_fin),
        (p_v, p_fin),
        Some((pn_v, pn_fin)),
    )?;
    let vals = heap.alloc(RObject::Real(vec![s2, sl]));
    let result = if op {
        let resid_obj = heap.alloc(RObject::Real(resid));
        let states_obj = heap.alloc(RObject::Real(states));
        let dim = heap.alloc(RObject::Integer(vec![y.len() as i32, a.len() as i32]));
        let states_obj =
            copy_with_attrib(heap, interner, states_obj, "dim", dim).map_err(RSignal::from)?;
        named_list(
            heap,
            interner,
            vec![
                ("values", vals),
                ("resid", resid_obj),
                ("states", states_obj),
            ],
        )?
    } else {
        vals
    };
    attach_updated_model(heap, interner, result, update, updated_model)
}

/// GNU's registered KalmanFore adapter — whole-model input, named pred/var
/// result, and the updated duplicated model attached exactly when requested.
pub(in crate::primitives) fn kalman_fore_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(EvalError::TypeError("KalmanFore expects 3 arguments").into());
    }
    let n_ahead = scalar_integer_value(heap, values[0]).max(0) as usize;
    let model = values[1];
    let (_z_v, z) = state_model_field(heap, interner, model, "Z")?;
    let (a_v, a) = state_model_field(heap, interner, model, "a")?;
    let (p_v, pcov) = state_model_field(heap, interner, model, "P")?;
    let (_t_v, t_mat) = state_model_field(heap, interner, model, "T")?;
    let (_v_v, v_mat) = state_model_field(heap, interner, model, "V")?;
    let h = named_list_element(heap, interner, model, "h")
        .map(|value| scalar_numeric_value(heap, value))
        .unwrap_or(f64::NAN);
    let update = scalar_logical_value(heap, values[2]);
    let (pred, var, a_fin, p_fin) =
        r_stats::arima::kalman_fore(n_ahead, &z, &a, &pcov, &t_mat, &v_mat, h);
    let updated_model =
        updated_state_model(heap, interner, model, (a_v, a_fin), (p_v, p_fin), None)?;
    let pred_obj = heap.alloc(RObject::Real(pred));
    let var_obj = heap.alloc(RObject::Real(var));
    let result = named_list(heap, interner, vec![("pred", pred_obj), ("var", var_obj)])?;
    attach_updated_model(heap, interner, result, update, updated_model)
}

/// GNU's registered KalmanSmooth adapter. The smoother does not mutate or
/// return the model; its variance payload is the flat n·p·p vector that the
/// R wrapper reshapes.
pub(in crate::primitives) fn kalman_smooth_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(EvalError::TypeError("KalmanSmooth expects 3 arguments").into());
    }
    let y = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let model = values[1];
    let (_z_v, z) = state_model_field(heap, interner, model, "Z")?;
    let (_a_v, a) = state_model_field(heap, interner, model, "a")?;
    let (_p_v, pcov) = state_model_field(heap, interner, model, "P")?;
    let (_t_v, t_mat) = state_model_field(heap, interner, model, "T")?;
    let (_v_v, v_mat) = state_model_field(heap, interner, model, "V")?;
    let (_pn_v, pn) = state_model_field(heap, interner, model, "Pn")?;
    let h = named_list_element(heap, interner, model, "h")
        .map(|value| scalar_numeric_value(heap, value))
        .unwrap_or(f64::NAN);
    let up = scalar_integer_value(heap, values[2]);
    let (smooth, var) =
        r_stats::arima::kalman_smooth(&y, &z, &a, &pcov, &t_mat, &v_mat, h, &pn, up);
    let smooth_obj = heap.alloc(RObject::Real(smooth));
    let dim = heap.alloc(RObject::Integer(vec![y.len() as i32, a.len() as i32]));
    let smooth_obj =
        copy_with_attrib(heap, interner, smooth_obj, "dim", dim).map_err(RSignal::from)?;
    let var_obj = heap.alloc(RObject::Real(var));
    named_list(
        heap,
        interner,
        vec![("smooth", smooth_obj), ("var", var_obj)],
    )
}

fn strict_arima_operands(heap: &Heap, values: &[ValueId]) -> Result<(Vec<f64>, Vec<i32>), RSignal> {
    let input = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let arma = strict_integer_vector(heap, values[1]).ok_or_else(invalid_state_argument)?;
    if arma.len() < 7 {
        return Err(invalid_state_argument());
    }
    Ok((input, arma))
}

pub(in crate::primitives) fn arima_undo_pars_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("ARIMA_undoPars expects 2 arguments").into());
    }
    let (input, arma) = strict_arima_operands(heap, values)?;
    Ok(heap.alloc(RObject::Real(r_stats::arima::arima_undo_pars(
        &input, &arma,
    ))))
}

pub(in crate::primitives) fn arima_invtrans_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("ARIMA_Invtrans expects 2 arguments").into());
    }
    let (input, arma) = strict_arima_operands(heap, values)?;
    Ok(heap.alloc(RObject::Real(r_stats::arima::arima_invtrans(&input, &arma))))
}

pub(in crate::primitives) fn arima_trans_pars_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(EvalError::TypeError("ARIMA_transPars expects 3 arguments").into());
    }
    let (input, arma) = strict_arima_operands(heap, values)?;
    let trans = scalar_logical_value(heap, values[2]);
    let (phi, theta) = r_stats::arima::arima_trans_pars(&input, &arma, trans);
    let phi = heap.alloc(RObject::Real(phi));
    let theta = heap.alloc(RObject::Real(theta));
    Ok(heap.alloc(RObject::List(vec![phi, theta])))
}

pub(in crate::primitives) fn arima_gradtrans_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("ARIMA_Gradtrans expects 2 arguments").into());
    }
    let (input, arma) = strict_arima_operands(heap, values)?;
    let n = input.len();
    let out = heap.alloc(RObject::Real(r_stats::arima::arima_gradtrans(
        &input, &arma,
    )));
    let dim = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

pub(in crate::primitives) fn arima_css_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 6 {
        return Err(EvalError::TypeError("ARIMA_CSS expects 6 arguments").into());
    }
    let y = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let arma = strict_integer_vector(heap, values[1]).ok_or_else(invalid_state_argument)?;
    let phi = strict_real_vector(heap, values[2]).ok_or_else(invalid_state_argument)?;
    let theta = strict_real_vector(heap, values[3]).ok_or_else(invalid_state_argument)?;
    let ncond = scalar_integer_value(heap, values[4]).max(0) as usize;
    let give_resid = scalar_logical_value(heap, values[5]);
    let (ssq, resid) = r_stats::arima::arima_css(&y, &arma, &phi, &theta, ncond);
    let ssq_obj = heap.alloc(RObject::Real(vec![ssq]));
    if !give_resid {
        return Ok(ssq_obj);
    }
    let resid_obj = heap.alloc(RObject::Real(resid));
    Ok(heap.alloc(RObject::List(vec![ssq_obj, resid_obj])))
}

pub(in crate::primitives) fn tsconv_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("TSconv expects 2 arguments").into());
    }
    let a = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let b = reals_of_value(heap, values[1]).map_err(RSignal::from)?;
    Ok(heap.alloc(RObject::Real(r_stats::arima::tsconv(&a, &b))))
}

pub(in crate::primitives) fn getq0bis_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(EvalError::TypeError("getQ0bis expects 3 arguments").into());
    }
    let phi = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let theta = strict_real_vector(heap, values[1]).ok_or_else(invalid_state_argument)?;
    let covariance = r_stats::arima::getq0bis(&phi, &theta).ok_or_else(|| {
        RSignal::error(EvalError::Condition(
            "system is exactly singular".to_string(),
        ))
    })?;
    let dim_len = phi.len().max(theta.len() + 1);
    let out = heap.alloc(RObject::Real(covariance));
    let dim = heap.alloc(RObject::Integer(vec![dim_len as i32, dim_len as i32]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

pub(in crate::primitives) fn getq0_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("getQ0 expects 2 arguments").into());
    }
    let phi = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let theta = reals_of_value(heap, values[1]).map_err(RSignal::from)?;
    let r = phi.len().max(theta.len() + 1);
    if r > 350 {
        return Err(EvalError::TypeError("maximum supported lag is 350").into());
    }
    let out = heap.alloc(RObject::Real(r_stats::arima::get_q0(&phi, &theta)));
    let dim = heap.alloc(RObject::Integer(vec![r as i32, r as i32]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

pub(in crate::primitives) fn pacf1_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("pacf1 expects 2 arguments").into());
    }
    let lag = first_real(heap, values[1])?.trunc();
    if !(1.0..=f64::from(i32::MAX)).contains(&lag) {
        return Err(EvalError::TypeError("invalid pacf1 lag").into());
    }
    let lagmax = lag as usize;
    let cor = reals_of_value(heap, values[0])?;
    if lagmax >= cor.len() {
        return Err(EvalError::TypeError("pacf1 correlation vector is too short").into());
    }
    heap.check_allocation(lagmax, 3 * size_of::<f64>())?;
    let mut p = vec![0.; lagmax];
    let mut w = vec![0.; lagmax];
    let mut v = vec![0.; lagmax];
    w[0] = cor[1];
    p[0] = cor[1];
    // stats/src/pacf.c:uni_pacf, with the same multiply-add
    // contractions as the native acf0 accumulator.
    for ll in 1..lagmax {
        heap.check_numerical_limits()?;
        let mut a = cor[ll + 1];
        let mut b = 1.;
        for i in 0..ll {
            a = (-w[i]).mul_add(cor[ll - i], a);
            b = (-w[i]).mul_add(cor[i + 1], b);
        }
        let c = a / b;
        p[ll] = c;
        if ll + 1 == lagmax {
            break;
        }
        w[ll] = c;
        v[..ll].copy_from_slice(&w[..ll]);
        for (wi, rev) in w[..ll].iter_mut().zip(v[..ll].iter().rev()) {
            *wi = (-c).mul_add(*rev, *wi);
        }
    }
    let out = heap.alloc(RObject::Real(p));
    let dim = heap.alloc(RObject::Integer(vec![lagmax as i32, 1, 1]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

/// `.arima_like(y, phi, theta, delta, a, P, Pn, up)` — GNU's ARIMA_Like
/// recursion exposed to the R orchestration, returning
/// list(ssq, sumlog, nu, resid, a, P, Pn) directly.
pub fn arima_like_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 8)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let y = get_reals(heap, operands[0]);
    let phi = get_reals(heap, operands[1]);
    let theta = get_reals(heap, operands[2]);
    let delta = get_reals(heap, operands[3]);
    let a = get_reals(heap, operands[4]);
    let pcov = get_reals(heap, operands[5]);
    let pn = get_reals(heap, operands[6]);
    let up = get_reals(heap, operands[7]).first().copied().unwrap_or(0.0) as i64;
    let (ssq, sumlog, nu, resid, a_fin, p_fin, pn_fin) =
        r_stats::arima::arima_like(&y, &phi, &theta, &delta, &a, &pcov, &pn, up);
    let ssq_o = heap.alloc(RObject::Real(vec![ssq]));
    let sumlog_o = heap.alloc(RObject::Real(vec![sumlog]));
    let nu_o = heap.alloc(RObject::Real(vec![nu]));
    let resid_o = heap.alloc(RObject::Real(resid));
    let a_o = heap.alloc(RObject::Real(a_fin));
    let p_o = heap.alloc(RObject::Real(p_fin));
    let pn_o = heap.alloc(RObject::Real(pn_fin));
    Ok(heap.alloc(RObject::List(vec![
        ssq_o, sumlog_o, nu_o, resid_o, a_o, p_o, pn_o,
    ])))
}

/// `.getQ0(phi, theta)` — GNU's initial ARMA state covariance exactly as
/// the Givens-rotation solve arranges, the full r×r matrix flattened
/// column-major.
pub fn getq0_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let phi: Vec<f64> = match heap.object(operands[0]) {
        Some(RObject::Real(x)) => x.clone(),
        Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
        _ => Vec::new(),
    };
    let theta: Vec<f64> = match heap.object(operands[1]) {
        Some(RObject::Real(x)) => x.clone(),
        Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
        _ => Vec::new(),
    };
    let q0 = r_stats::arima::get_q0(&phi, &theta);
    Ok(heap.alloc(RObject::Real(q0)))
}

/// `.kalman_like(y, Z, a, P, T, V, h, Pn, up)` — GNU's generic Kalman
/// recursion exactly; returns list(values, resid, states).
pub fn kalman_like_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 9)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let y = get_reals(heap, operands[0]);
    let z = get_reals(heap, operands[1]);
    let a = get_reals(heap, operands[2]);
    let pcov = get_reals(heap, operands[3]);
    let t_mat = get_reals(heap, operands[4]);
    let v_mat = get_reals(heap, operands[5]);
    let h = get_reals(heap, operands[6]).first().copied().unwrap_or(0.0);
    let pn = get_reals(heap, operands[7]);
    let up = get_reals(heap, operands[8]).first().copied().unwrap_or(0.0) as i64;
    let (s2, sl, resid, states, _a_fin, _p_fin, _pn_fin) =
        r_stats::arima::kalman_like(&y, &z, &a, &pcov, &t_mat, &v_mat, h, &pn, up);
    let vals = heap.alloc(RObject::Real(vec![s2, sl]));
    let resid_o = heap.alloc(RObject::Real(resid));
    let states_o = heap.alloc(RObject::Real(states));
    Ok(heap.alloc(RObject::List(vec![vals, resid_o, states_o])))
}

/// `.kalman_fore(n, Z, a, P, T, V, h)` — GNU's KalmanFore exactly.
pub fn kalman_fore_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 7)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let n = get_reals(heap, operands[0]).first().copied().unwrap_or(0.0) as usize;
    let z = get_reals(heap, operands[1]);
    let a = get_reals(heap, operands[2]);
    let pcov = get_reals(heap, operands[3]);
    let t_mat = get_reals(heap, operands[4]);
    let v_mat = get_reals(heap, operands[5]);
    let h = get_reals(heap, operands[6]).first().copied().unwrap_or(0.0);
    let (pred, var, _a_fin, _p_fin) =
        r_stats::arima::kalman_fore(n, &z, &a, &pcov, &t_mat, &v_mat, h);
    let pred_o = heap.alloc(RObject::Real(pred));
    let var_o = heap.alloc(RObject::Real(var));
    Ok(heap.alloc(RObject::List(vec![pred_o, var_o])))
}

/// `.kalman_smooth(y, Z, a, P, T, V, h, Pn, up)` — GNU's smoother exactly.
pub fn kalman_smooth_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 9)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let y = get_reals(heap, operands[0]);
    let z = get_reals(heap, operands[1]);
    let a = get_reals(heap, operands[2]);
    let pcov = get_reals(heap, operands[3]);
    let t_mat = get_reals(heap, operands[4]);
    let v_mat = get_reals(heap, operands[5]);
    let h = get_reals(heap, operands[6]).first().copied().unwrap_or(0.0);
    let pn = get_reals(heap, operands[7]);
    let up = get_reals(heap, operands[8]).first().copied().unwrap_or(0.0) as i64;
    let (smooth, var) =
        r_stats::arima::kalman_smooth(&y, &z, &a, &pcov, &t_mat, &v_mat, h, &pn, up);
    let smooth_o = heap.alloc(RObject::Real(smooth));
    let var_o = heap.alloc(RObject::Real(var));
    Ok(heap.alloc(RObject::List(vec![smooth_o, var_o])))
}
