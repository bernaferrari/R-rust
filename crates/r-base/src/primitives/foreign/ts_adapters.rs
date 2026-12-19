use super::marshal::foreign_scalar_real;
use super::smooth::format_c_g;
use super::*;

pub(super) fn stl_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "stl";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }
    // Pinned stl.c's actual ABI is one double series, thirteen integer
    // control scalars, and three double output vectors. The registration
    // metadata has no parameterTypes, so reject every other shape before
    // numerical invocation rather than projecting caller memory unsafely.
    let x = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let n = foreign_dimension(heap, values, 1, SYMBOL, 1)?;
    require_foreign_length(SYMBOL, 0, x.len(), n)?;
    let scalar = |index: usize| foreign_scalar_integer(heap, values, index, SYMBOL);
    let np = scalar(2)?.max(0) as usize;
    let ns = scalar(3)?.max(0) as usize;
    let nt = scalar(4)?.max(0) as usize;
    let nl = scalar(5)?.max(0) as usize;
    let isdeg = scalar(6)?;
    let itdeg = scalar(7)?;
    let ildeg = scalar(8)?;
    for index in [9, 10, 11] {
        if scalar(index)? < 1 {
            return Err(EvalError::Condition(format!(
                "stl argument {} dimension must be at least 1",
                index + 1
            ))
            .into());
        }
    }
    let nsjump = scalar(9)? as usize;
    let ntjump = scalar(10)? as usize;
    let nljump = scalar(11)? as usize;
    let ni = foreign_dimension(heap, values, 12, SYMBOL, 0)?;
    let no = foreign_dimension(heap, values, 13, SYMBOL, 0)?;
    let mut rw = foreign_real_arg(heap, values, 14, SYMBOL)?;
    let mut seasonal = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut trend = foreign_real_arg(heap, values, 16, SYMBOL)?;
    for (index, actual) in [(14, rw.len()), (15, seasonal.len()), (16, trend.len())] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    let (weights, season_out, trend_out) = r_stats::stl::stl(
        &x[..n],
        np,
        ns,
        nt,
        nl,
        isdeg,
        itdeg,
        ildeg,
        nsjump,
        ntjump,
        nljump,
        ni,
        no,
    );
    rw[..n].copy_from_slice(&weights);
    seasonal[..n].copy_from_slice(&season_out[..n]);
    trend[..n].copy_from_slice(&trend_out[..n]);
    let updates = [
        (14, real_copyback(heap, values[14], rw)),
        (15, real_copyback(heap, values[15], seasonal)),
        (16, real_copyback(heap, values[16], trend)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

// stats/src/family.c. All three transformations return a shallow duplicate
// of the numeric input, including the row names used by predict.glm.
pub(in crate::primitives) fn logit(
    heap: &mut Heap,
    interner: &SymbolInterner,
    symbol: &str,
    values: &[ValueId],
) -> EvalResult {
    let &[input] = values else {
        return Err(incorrect_foreign_count(symbol, values.len(), 1));
    };
    let input = r_core::prim::materialize_operand(heap, input)?;
    let forward = symbol == "logit_link";
    let invalid = || {
        let name = if forward { "mu" } else { "eta" };
        EvalError::Condition(format!("Argument {name} must be a nonempty numeric vector"))
    };
    let n = vector_length(heap, input)
        .filter(|&n| n > 0)
        .ok_or_else(invalid)?;
    heap.check_allocation(n, size_of::<f64>())?;
    let mut data = match heap.object(input) {
        Some(RObject::Real(v)) => v.clone(),
        Some(RObject::Integer(v) | RObject::Logical(v))
            if !forward && !types::is_factor(heap, interner, input) =>
        {
            v.iter()
                .map(|&x| {
                    if x == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        f64::from(x)
                    }
                })
                .collect()
        }
        _ => return Err(invalid().into()),
    };
    for (i, value) in data.iter_mut().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let x = *value;
        *value = match symbol {
            "logit_link" => {
                if !x.is_nan() && !(0.0..=1.0).contains(&x) {
                    return Err(EvalError::Condition(format!(
                        "Value {} out of range (0, 1)",
                        format_c_g(x, 6)
                    ))
                    .into());
                }
                (x / (1.0 - x)).ln()
            }
            "logit_linkinv" => {
                let e = if x < -30.0 {
                    f64::EPSILON
                } else if x > 30.0 {
                    f64::EPSILON.recip()
                } else {
                    x.exp()
                };
                e / (1.0 + e)
            }
            "logit_mu_eta" if x.abs() > 30.0 => f64::EPSILON,
            "logit_mu_eta" => {
                let e = x.exp();
                let denom = 1.0 + e;
                e / (denom * denom)
            }
            _ => return Err(EvalError::TypeError("invalid logit routine").into()),
        };
    }
    let result = heap.alloc(RObject::Real(data));
    copy_shallow_attributes(heap, input, result);
    Ok(result)
}

pub(super) fn holtwinters_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "HoltWinters";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }

    // Check the complete ABI shape before constructing any output. GNU's
    // registration exposes no parameterTypes, so these types come from the
    // pinned HoltWinters.c definition rather than caller conventions.
    let x = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let xl = foreign_dimension(heap, values, 1, SYMBOL, 0)?;
    require_foreign_length(SYMBOL, 0, x.len(), xl)?;
    let alpha = foreign_scalar_real(heap, values, 2, SYMBOL)?;
    let beta = foreign_scalar_real(heap, values, 3, SYMBOL)?;
    let gamma = foreign_scalar_real(heap, values, 4, SYMBOL)?;
    let start_time = foreign_dimension(heap, values, 5, SYMBOL, 1)?;
    let additive = foreign_scalar_integer(heap, values, 6, SYMBOL)? == 1;
    let period = foreign_dimension(heap, values, 7, SYMBOL, 0)?;
    let trend = foreign_scalar_integer(heap, values, 8, SYMBOL)? == 1;
    let seasonal = foreign_scalar_integer(heap, values, 9, SYMBOL)? == 1;
    let initial_level = foreign_scalar_real(heap, values, 10, SYMBOL)?;
    // With beta = FALSE, the stock R wrapper passes as.double(NULL).
    // HoltWinters.c reads *b only when dotrend is set.
    let initial_trend = if trend {
        foreign_scalar_real(heap, values, 11, SYMBOL)?
    } else {
        foreign_real_arg(heap, values, 11, SYMBOL)?;
        0.0
    };
    let seed = foreign_real_arg(heap, values, 12, SYMBOL)?;
    let mut sse_values = foreign_real_arg(heap, values, 13, SYMBOL)?;
    require_foreign_length(SYMBOL, 13, sse_values.len(), 1)?;
    let mut level_values = foreign_real_arg(heap, values, 14, SYMBOL)?;
    let mut trend_values = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut season_values = foreign_real_arg(heap, values, 16, SYMBOL)?;

    let parameters = r_stats::holtwinters::Parameters {
        alpha,
        beta,
        gamma,
        start_time,
        period,
        additive,
        trend,
        seasonal,
    };
    parameters
        .validate(r_stats::holtwinters::Lengths {
            x: xl,
            seed: seed.len(),
            level: level_values.len(),
            trend: trend_values.len(),
            season: season_values.len(),
        })
        .map_err(|error| EvalError::Condition(error.to_string()))?;

    r_stats::holtwinters::filter(
        &x[..xl],
        parameters,
        r_stats::holtwinters::Initial {
            level: initial_level,
            trend: initial_trend,
            season: &seed,
        },
        r_stats::holtwinters::Output {
            sse: &mut sse_values[0],
            level: &mut level_values,
            trend: &mut trend_values,
            season: &mut season_values,
        },
    )
    .map_err(|error| EvalError::Condition(error.to_string()))?;

    let updates = [
        (13, real_copyback(heap, values[13], sse_values)),
        (14, real_copyback(heap, values[14], level_values)),
        (15, real_copyback(heap, values[15], trend_values)),
        (16, real_copyback(heap, values[16], season_values)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn multi_burg_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "multi_burg";
    if values.len() != 11 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 11));
    }

    // The registration object carries no parameterTypes; every type and
    // dimension below is taken from pinned mAR.c's actual definition.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 1)?;
    let mut x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    let max_order = foreign_dimension(heap, values, 2, SYMBOL, 0)?;
    let series = foreign_dimension(heap, values, 3, SYMBOL, 1)?;
    let mut coef = foreign_real_arg(heap, values, 4, SYMBOL)?;
    let mut pacf = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut var = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let mut aic = foreign_real_arg(heap, values, 7, SYMBOL)?;
    let mut order = foreign_integer_arg(heap, values, 8, SYMBOL)?;
    require_foreign_length(SYMBOL, 8, order.len(), 1)?;
    let use_aic = foreign_scalar_integer(heap, values, 9, SYMBOL)? != 0;
    let vmethod = foreign_scalar_integer(heap, values, 10, SYMBOL)?;
    // GNU passes *vmethod into burg0 even for order zero, but burg0 reads the
    // value only inside the partial-correlation loop. Preserve that edge.
    let method = if max_order > 0 { vmethod } else { 0 };
    let parameters = r_stats::mar_multi_burg::Parameters {
        n,
        series,
        max_order,
        use_aic,
        method,
    };
    let (data, cube, lags) = parameters
        .lengths()
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    require_foreign_length(SYMBOL, 1, x.len(), data)?;
    for index in [4, 5, 6] {
        let actual = match index {
            4 => coef.len(),
            5 => pacf.len(),
            _ => var.len(),
        };
        require_foreign_length(SYMBOL, index, actual, cube)?;
    }
    require_foreign_length(SYMBOL, 7, aic.len(), lags)?;

    let output = r_stats::mar_multi_burg::fit(parameters, &x[..data], &pacf[..cube])
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    x[..output.residuals.len()].copy_from_slice(&output.residuals);
    coef[..output.coefficients.len()].copy_from_slice(&output.coefficients);
    pacf[..output.partial.len()].copy_from_slice(&output.partial);
    var[..output.variance.len()].copy_from_slice(&output.variance);
    aic[..output.aic.len()].copy_from_slice(&output.aic);
    order[0] = output.order;

    let updates = [
        (1, real_copyback(heap, values[1], x)),
        (4, real_copyback(heap, values[4], coef)),
        (5, real_copyback(heap, values[5], pacf)),
        (6, real_copyback(heap, values[6], var)),
        (7, real_copyback(heap, values[7], aic)),
        (8, integer_copyback(heap, values[8], order)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn pppred_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "pppred";
    if values.len() != 5 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 5));
    }

    // ppr.f's actual ABI is an integer prediction count followed by four
    // double vectors. Registration metadata carries no parameterTypes, so
    // enforce the source-derived types before any slice can be projected.
    let np = foreign_dimension(heap, values, 0, SYMBOL, 0)?;
    let x = foreign_real_arg(heap, values, 1, SYMBOL)?;
    let mut model = foreign_real_arg(heap, values, 2, SYMBOL)?;
    let mut y = foreign_real_arg(heap, values, 3, SYMBOL)?;
    let mut scratch = foreign_real_arg(heap, values, 4, SYMBOL)?;

    let shape = r_stats::ppr_predict::Shape::read(&model)
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    let multiply = |left: usize, right: usize| {
        left.checked_mul(right)
            .ok_or_else(|| EvalError::Condition("packed PPR model extent overflow".to_string()))
    };
    require_foreign_length(SYMBOL, 3, y.len(), multiply(np, shape.responses)?)?;
    if shape.used > 0 {
        require_foreign_length(SYMBOL, 1, x.len(), multiply(np, shape.predictors)?)?;
        require_foreign_length(SYMBOL, 4, scratch.len(), multiply(2, shape.observations)?)?;
    }

    r_stats::ppr_predict::predict(np, &x, &mut model, &mut y, &mut scratch)
        .map_err(|error| EvalError::Condition(error.to_string()))?;

    let updates = [
        (2, real_copyback(heap, values[2], model)),
        (3, real_copyback(heap, values[3], y)),
        (4, real_copyback(heap, values[4], scratch)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn integrate_dqagi_native_adapter(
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

pub(super) fn integrate_dqags_native_adapter(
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
