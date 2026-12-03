use super::*;

fn value_pairlist(heap: &mut Heap, values: &[ValueId]) -> ValueId {
    let mut out = ValueId::NIL;
    for value in values.iter().rev() {
        out = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: out,
            tag: ValueId::NIL,
        });
    }
    out
}

pub(super) fn raw_args_tagged(heap: &Heap, mut args: ValueId) -> Vec<(ValueId, ValueId)> {
    let mut out = Vec::new();
    for _ in 0..100_000 {
        match heap.object(args) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                out.push((*car, *tag));
                if *cdr == ValueId::NIL {
                    break;
                }
                args = *cdr;
            }
            _ => break,
        }
    }
    out
}

pub(super) fn pairlist_tag_text(heap: &Heap, interner: &SymbolInterner, tag: ValueId) -> String {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(values)) => values
            .first()
            .map(|v| interner.string_text(*v).to_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

fn stl_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 17 {
        return Err(EvalError::TypeError("stl expects 17 arguments").into());
    }
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let scalar = |index: usize| first_as_integer(heap, values[index]);
    let np = scalar(2).max(0) as usize;
    let ns = scalar(3).max(0) as usize;
    let nt = scalar(4).max(0) as usize;
    let nl = scalar(5).max(0) as usize;
    let isdeg = scalar(6);
    let itdeg = scalar(7);
    let ildeg = scalar(8);
    let nsjump = scalar(9).max(0) as usize;
    let ntjump = scalar(10).max(0) as usize;
    let nljump = scalar(11).max(0) as usize;
    let ni = scalar(12).max(0) as usize;
    let no = scalar(13).max(0) as usize;
    let (weights, seasonal, trend) = r_stats::stl::stl(
        &x, np, ns, nt, nl, isdeg, itdeg, ildeg, nsjump, ntjump, nljump, ni, no,
    );
    let mut result: Vec<ValueId> = values.to_vec();
    result[14] = heap.alloc(RObject::Real(weights));
    result[15] = heap.alloc(RObject::Real(seasonal));
    result[16] = heap.alloc(RObject::Real(trend));
    let names: Vec<_> = tagged
        .iter()
        .map(|(_, tag)| interner.intern_string(&pairlist_tag_text(heap, interner, *tag)))
        .collect();
    let list = heap.alloc(RObject::List(result));
    let names_id = heap.alloc(RObject::String(names));
    let list = copy_with_attrib(heap, interner, list, "names", names_id).map_err(RSignal::from)?;
    heap.eval.visible = false;
    Ok(list)
}

fn foreign_copyback_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    updates: &[(usize, ValueId)],
) -> EvalResult {
    let mut result: Vec<ValueId> = values.to_vec();
    for (index, value) in updates {
        if *index < result.len() {
            result[*index] = *value;
        }
    }
    let names: Vec<_> = tagged
        .iter()
        .map(|(_, tag)| interner.intern_string(&pairlist_tag_text(heap, interner, *tag)))
        .collect();
    let list = heap.alloc(RObject::List(result));
    let names_id = heap.alloc(RObject::String(names));
    let list = copy_with_attrib(heap, interner, list, "names", names_id).map_err(RSignal::from)?;
    heap.eval.visible = false;
    Ok(list)
}

fn replace_real_prefix(heap: &mut Heap, input: ValueId, prefix: &[f64]) -> ValueId {
    let mut values = strict_real_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Real(values))
}

fn replace_integer_prefix(heap: &mut Heap, input: ValueId, prefix: &[i32]) -> ValueId {
    let mut values = strict_integer_vector(heap, input).unwrap_or_default();
    for (i, value) in prefix.iter().enumerate() {
        if i < values.len() {
            values[i] = *value;
        }
    }
    heap.alloc(RObject::Integer(values))
}

fn real_arg(heap: &Heap, values: &[ValueId], index: usize) -> Vec<f64> {
    values
        .get(index)
        .and_then(|v| strict_real_vector(heap, *v))
        .unwrap_or_default()
}

fn int_arg(heap: &Heap, values: &[ValueId], index: usize) -> i32 {
    values
        .get(index)
        .map(|v| first_as_integer(heap, *v))
        .unwrap_or(0)
}

fn scalar_real_arg(heap: &Heap, values: &[ValueId], index: usize) -> f64 {
    values
        .get(index)
        .map(|v| scalar_numeric_value(heap, *v))
        .unwrap_or(f64::NAN)
}

fn string_arg(heap: &Heap, interner: &SymbolInterner, values: &[ValueId], index: usize) -> String {
    values
        .get(index)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::String(items)) if !items.is_empty() => {
                Some(interner.string_text(items[0]).to_string())
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn loess_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    let mut updates: Vec<(usize, ValueId)> = Vec::new();
    match symbol {
        "loess_raw" => {
            if values.len() != 24 {
                return Err(EvalError::TypeError("loess_raw expects 24 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let weights = real_arg(heap, values, 2);
            let robust = real_arg(heap, values, 3);
            let d = int_arg(heap, values, 4).max(1) as usize;
            let n = int_arg(heap, values, 5).max(0) as usize;
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 11);
            let surf = string_arg(heap, interner, values, 12);
            let setlf = int_arg(heap, values, 23) != 0;
            // The C entry receives span*cell in wv(2). loessf's driver keeps
            // the R-level control cell and performs that multiplication in its
            // ntol calculation, so recover the control value here.
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            let out = r_stats::loess_native::raw(
                &y, &x, &weights, &robust, d, n, span, degree, cell, &surf, setlf,
            );
            if let Some(v) = out.fitted {
                updates.push((13, replace_real_prefix(heap, values[13], &v)));
            }
            if let Some(v) = out.parameter {
                updates.push((14, replace_integer_prefix(heap, values[14], &v)));
            }
            if let Some(v) = out.a {
                updates.push((15, replace_integer_prefix(heap, values[15], &v)));
            }
            if let Some(v) = out.xi {
                updates.push((16, replace_real_prefix(heap, values[16], &v)));
            }
            if let Some(v) = out.vert {
                updates.push((17, replace_real_prefix(heap, values[17], &v)));
            }
            if let Some(v) = out.vval {
                updates.push((18, replace_real_prefix(heap, values[18], &v)));
            }
            if let Some(v) = out.diagonal {
                updates.push((19, replace_real_prefix(heap, values[19], &v)));
            }
            if let Some(v) = out.trl {
                updates.push((20, replace_real_prefix(heap, values[20], &[v])));
            }
            if let Some(v) = out.delta1 {
                updates.push((21, replace_real_prefix(heap, values[21], &[v])));
            }
            if let Some(v) = out.delta2 {
                updates.push((22, replace_real_prefix(heap, values[22], &[v])));
            }
        }
        "loess_dfit" => {
            if values.len() != 13 {
                return Err(EvalError::TypeError("loess_dfit expects 13 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let d = int_arg(heap, values, 9).max(1) as usize;
            let n = int_arg(heap, values, 10).max(0) as usize;
            let m = int_arg(heap, values, 11).max(0) as usize;
            let fit = r_stats::loess_native::dfit(&y, &x, &xe, &weights, span, degree, d, n, m);
            updates.push((12, replace_real_prefix(heap, values[12], &fit)));
        }
        "loess_dfitse" => {
            if values.len() != 16 {
                return Err(EvalError::TypeError("loess_dfitse expects 16 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let family = int_arg(heap, values, 5);
            let span = scalar_real_arg(heap, values, 6);
            let degree = int_arg(heap, values, 7).max(0) as usize;
            let d = int_arg(heap, values, 11).max(1) as usize;
            let n = int_arg(heap, values, 12).max(0) as usize;
            let m = int_arg(heap, values, 13).max(0) as usize;
            let (fit, l) = r_stats::loess_native::dfitse(
                &y, &x, &xe, &weights, &robust, family, span, degree, d, n, m,
            );
            updates.push((15, replace_real_prefix(heap, values[15], &fit)));
            // Wait — argument 15 is L; fit is argument 14 in GNU's arity-16
            // signature. Install fit after reading both positions exactly.
            updates.pop();
            updates.push((14, replace_real_prefix(heap, values[14], &fit)));
            updates.push((15, replace_real_prefix(heap, values[15], &l)));
        }
        "loess_ifit" => {
            if values.len() != 8 {
                return Err(EvalError::TypeError("loess_ifit expects 8 arguments").into());
            }
            let parameter: Vec<i32> = strict_integer_vector(heap, values[0]).unwrap_or_default();
            let a: Vec<i32> = strict_integer_vector(heap, values[1]).unwrap_or_default();
            let xi = real_arg(heap, values, 2);
            let vert = real_arg(heap, values, 3);
            let vval = real_arg(heap, values, 4);
            let m = int_arg(heap, values, 5).max(0) as usize;
            let xe = real_arg(heap, values, 6);
            let fit = r_stats::loess_native::ifit(&parameter, &a, &xi, &vert, &vval, &xe, m)
                .ok_or_else(|| {
                    EvalError::Condition("invalid or corrupted loess object".to_string())
                })?;
            updates.push((7, replace_real_prefix(heap, values[7], &fit)));
        }
        "loess_ise" => {
            if values.len() != 15 {
                return Err(EvalError::TypeError("loess_ise expects 15 arguments").into());
            }
            let y = real_arg(heap, values, 0);
            let x = real_arg(heap, values, 1);
            let xe = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let span = scalar_real_arg(heap, values, 4);
            let degree = int_arg(heap, values, 5).max(0) as usize;
            let cell_effective = scalar_real_arg(heap, values, 9);
            let d = int_arg(heap, values, 10).max(1) as usize;
            let n = int_arg(heap, values, 11).max(0) as usize;
            let m = int_arg(heap, values, 12).max(0) as usize;
            let cell = if span != 0.0 {
                cell_effective / span
            } else {
                cell_effective
            };
            let l = r_stats::loess_native::ise(&y, &x, &xe, &weights, span, degree, cell, d, n, m);
            // loess_ise leaves fit untouched and writes only L (argument 14).
            updates.push((14, replace_real_prefix(heap, values[14], &l)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

fn loess_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    let mut updates = Vec::new();
    match symbol {
        "lowesw" => {
            if values.len() != 4 {
                return Err(EvalError::TypeError("lowesw expects 4 arguments").into());
            }
            let resid = real_arg(heap, values, 0);
            let robust = r_stats::loessf::lowesw(&resid);
            updates.push((2, replace_real_prefix(heap, values[2], &robust)));
        }
        "lowesp" => {
            if values.len() != 7 {
                return Err(EvalError::TypeError("lowesp expects 7 arguments").into());
            }
            let y = real_arg(heap, values, 1);
            let fitted = real_arg(heap, values, 2);
            let weights = real_arg(heap, values, 3);
            let robust = real_arg(heap, values, 4);
            let pseudo = r_stats::loessf::lowesp(&y, &fitted, &weights, &robust);
            updates.push((6, replace_real_prefix(heap, values[6], &pseudo)));
        }
        _ => return Err(EvalError::TypeError("registered native routine is not wired").into()),
    }
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}


fn integrate_dqagi_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("call_dqagi expects 7 arguments").into());
    }
    let closure = values[0];
    let rho = values[1];
    let bound = scalar_numeric_value(heap, values[2]);
    let inf = first_as_integer(heap, values[3]);
    let epsabs = scalar_numeric_value(heap, values[4]);
    let epsrel = scalar_numeric_value(heap, values[5]);
    let limit = first_as_integer(heap, values[6]).max(0) as usize;

    let outcome = {
        let mut integrand = |xs: &mut [f64]| -> Result<(), String> {
            let xv = heap.alloc(RObject::Real(xs.to_vec()));
            let cell = heap.alloc(RObject::Pairlist {
                car: xv,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: closure,
                cdr: cell,
                tag: ValueId::NIL,
            });
            let result = eval(heap, interner, call, rho)
                .map_err(|_| "integrand evaluation error".to_string())?;
            let vals = reals_of_value(heap, result)
                .map_err(|_| "evaluation of function gave a result of wrong type".to_string())?;
            if vals.len() != xs.len() {
                return Err("evaluation of function gave a result of wrong length".to_string());
            }
            if vals.iter().any(|v| !v.is_finite()) {
                return Err("non-finite function value".to_string());
            }
            xs.copy_from_slice(&vals);
            Ok(())
        };
        match r_stats::integrate::rdqagi(&mut integrand, bound, inf, epsabs, epsrel, limit) {
            Ok(outcome) => outcome,
            Err(message) => return Err(EvalError::Condition(message).into()),
        }
    };

    let value = heap.alloc(RObject::Real(vec![outcome.value]));
    let abs_error = heap.alloc(RObject::Real(vec![outcome.abs_error]));
    let subdivisions = heap.alloc(RObject::Integer(vec![outcome.subdivisions]));
    let ierr = heap.alloc(RObject::Integer(vec![outcome.ierr]));
    named_list(
        heap,
        interner,
        vec![
            ("value", value),
            ("abs.error", abs_error),
            ("subdivisions", subdivisions),
            ("ierr", ierr),
        ],
    )
}

fn integrate_dqags_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("call_dqags expects 7 arguments").into());
    }
    let closure = values[0];
    let rho = values[1];
    let lower = scalar_numeric_value(heap, values[2]);
    let upper = scalar_numeric_value(heap, values[3]);
    let epsabs = scalar_numeric_value(heap, values[4]);
    let epsrel = scalar_numeric_value(heap, values[5]);
    let limit = first_as_integer(heap, values[6]).max(0) as usize;

    let outcome = {
        let mut integrand = |xs: &mut [f64]| -> Result<(), String> {
            let xv = heap.alloc(RObject::Real(xs.to_vec()));
            let cell = heap.alloc(RObject::Pairlist {
                car: xv,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: closure,
                cdr: cell,
                tag: ValueId::NIL,
            });
            let result = eval(heap, interner, call, rho)
                .map_err(|_| "integrand evaluation error".to_string())?;
            let vals = reals_of_value(heap, result)
                .map_err(|_| "evaluation of function gave a result of wrong type".to_string())?;
            if vals.len() != xs.len() {
                return Err("evaluation of function gave a result of wrong length".to_string());
            }
            if vals.iter().any(|v| !v.is_finite()) {
                return Err("non-finite function value".to_string());
            }
            xs.copy_from_slice(&vals);
            Ok(())
        };
        match r_stats::integrate::rdqags(&mut integrand, lower, upper, epsabs, epsrel, limit) {
            Ok(outcome) => outcome,
            Err(message) => return Err(EvalError::Condition(message).into()),
        }
    };

    let value = heap.alloc(RObject::Real(vec![outcome.value]));
    let abs_error = heap.alloc(RObject::Real(vec![outcome.abs_error]));
    let subdivisions = heap.alloc(RObject::Integer(vec![outcome.subdivisions]));
    let ierr = heap.alloc(RObject::Integer(vec![outcome.ierr]));
    named_list(
        heap,
        interner,
        vec![
            ("value", value),
            ("abs.error", abs_error),
            ("subdivisions", subdivisions),
            ("ierr", ierr),
        ],
    )
}

pub fn foreign_interface_stub(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    if primitive == DOT_EXTERNAL {
        let operands = raw_args(heap, args);
        if !operands.is_empty() {
            let routine_value = eval(heap, interner, operands[0], caller_env)?;
            let routine = force_if_promise(heap, interner, routine_value)?;
            if let Some(registration) = native_registration_of(heap, routine) {
                if registration.package == "grDevices"
                    && registration.symbol == "devcontrol"
                    && operands.len() == 2
                {
                    let flag = eval(heap, interner, operands[1], caller_env)?;
                    let flag = gnu_boolean_scalar(heap, interner, flag)?;
                    heap.graphics.set_display_list_recording(flag);
                    heap.eval.visible = false;
                    return Ok(ValueId::NIL);
                }
                if registration.package == "stats" && registration.symbol == "call_dqags" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqags_native_adapter(heap, interner, &values);
                }
                if registration.package == "stats" && registration.symbol == "call_dqagi" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqagi_native_adapter(heap, interner, &values);
                }
            }
        }
    }
    if primitive == DOT_EXTERNAL2 {
        let raw = raw_args(heap, args);
        if raw.is_empty() {
            return Err(EvalError::TypeError(".External2 requires a routine").into());
        }
        let first_value = eval(heap, interner, raw[0], caller_env)?;
        let first = force_if_promise(heap, interner, first_value)?;
        if let Some(registration) = native_registration_of(heap, first) {
            let mut values = Vec::new();
            for expr in &raw[1..] {
                let value = eval(heap, interner, *expr, caller_env)?;
                values.push(force_if_promise(heap, interner, value)?);
            }
            return match (registration.package, registration.symbol) {
                ("grDevices", "getSnapshot") if values.is_empty() => {
                    r_graphics::graphics_snapshot(heap, interner)
                }
                ("grDevices", "playSnapshot") if values.len() == 1 => {
                    r_graphics::play_graphics_snapshot(heap, interner, values[0])
                }
                ("stats", "nlm") if values.len() == 11 => {
                    let call_args = value_pairlist(heap, &values);
                    nlm_fit_primitive(heap, interner, call_args, caller_env)
                }
                ("stats", "optimhess") if values.len() == 4 => {
                    return optimhess_native_adapter(heap, interner, &values, caller_env);
                }
                ("stats", "optim") if values.len() == 7 => {
                    let method = match heap.object(values[3]) {
                        Some(RObject::String(names)) if !names.is_empty() => {
                            interner.string_text(names[0]).to_string()
                        }
                        _ => String::new(),
                    };
                    if method == "Nelder-Mead" {
                        return optim_nm_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "CG" {
                        return optim_cg_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "SANN" {
                        return optim_sann_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "BFGS" {
                        return optim_bfgs_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method != "L-BFGS-B" {
                        return Err(EvalError::TypeError(
                            "registered native routine is not wired for this optim method",
                        )
                        .into());
                    }
                    // GNU's external argument order is par/fn/gr/method/con/lower/upper;
                    // the L-BFGS-B driver consumes par/fn/gr/lower/upper/con.
                    let reordered = [
                        values[0], values[1], values[2], values[5], values[6], values[4],
                    ];
                    let call_args = value_pairlist(heap, &reordered);
                    r_stats::optimlbfgsb::primitive(heap, interner, call_args, caller_env)
                }
                _ => Err(EvalError::TypeError("registered native routine is not wired").into()),
            };
        }
    }
    if primitive == DOT_C {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if let Some(registration) = native_registration_of(heap, first)
                && registration.package == "stats"
                && matches!(
                    registration.symbol,
                    "loess_raw" | "loess_dfit" | "loess_dfitse" | "loess_ifit" | "loess_ise"
                )
            {
                let mut values = Vec::new();
                for (expr, _) in &raw_tagged[1..] {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    values.push(force_if_promise(heap, interner, value)?);
                }
                return loess_c_native_adapter(
                    heap,
                    interner,
                    &raw_tagged[1..],
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    if primitive == DOT_FORTRAN {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if native_registration_of(heap, first).is_some_and(|registration| {
                registration.package == "KernSmooth" && registration.symbol == "linbin"
            }) {
                let mut values = Vec::new();
                let roots = heap.eval.eval_roots.frame();
                for (expr, _) in &raw_tagged[1..] {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    let value = force_if_promise(heap, interner, value)?;
                    roots.protect(value);
                    values.push(value);
                }
                return kernsmooth_linbin(heap, interner, &raw_tagged[1..], &values);
            }
            if let Some(registration) = native_registration_of(heap, first)
                && registration.package == "stats"
                && matches!(registration.symbol, "stl" | "lowesw" | "lowesp")
            {
                let mut values = Vec::new();
                for (expr, _) in &raw_tagged[1..] {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    values.push(force_if_promise(heap, interner, value)?);
                }
                if registration.symbol == "stl" {
                    return stl_fortran_native_adapter(heap, interner, &raw_tagged[1..], &values);
                }
                return loess_fortran_native_adapter(
                    heap,
                    interner,
                    &raw_tagged[1..],
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let name = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let family = if primitive == DOT_FORTRAN {
        "Fortran"
    } else {
        "C"
    };
    Err(EvalError::Condition(format!("{family} symbol name \"{name}\" not in load table")).into())
}

fn kernsmooth_linbin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 7 {
        return Err(EvalError::TypeError("linbin expects 7 arguments").into());
    }
    let invalid = || EvalError::TypeError("invalid linbin input");
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid)?;
    let length = int_arg(heap, values, 1);
    let lower = scalar_real_arg(heap, values, 2);
    let upper = scalar_real_arg(heap, values, 3);
    let count = int_arg(heap, values, 4);
    let truncate = int_arg(heap, values, 5);
    if length < 0
        || length as usize != x.len()
        || count < 2
        || vector_length(heap, values[6]) != Some(count as usize)
        || !matches!(truncate, 0 | 1)
    {
        return Err(invalid().into());
    }
    heap.check_allocation(count as usize, size_of::<f64>())?;
    let mut result = vec![0.0; count as usize];
    r_system_math::kernsmooth_linbin(&x, lower, upper, truncate != 0, &mut result)
        .ok_or_else(invalid)?;
    let bins = heap.alloc(RObject::Real(result));
    foreign_copyback_result(heap, interner, tagged, values, &[(6, bins)])
}
