//! The `.arima0_eval` value primitive exactly as stats/src/pacf.c's
//! arma0fa arranges — a local StarmaModel per call, the parameter
//! transform, seasonal expansion, regression subtraction and the CSS/ML
//! objective lattice verbatim, no external-pointer state anywhere.

use crate::starma::{StarmaModel, karma, starma};
use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, first_real, logical_or_na, named_list, reals_of_value};

/// partrans exactly as pacf.c arranges — tanh mapping onto the PACF
/// lattice then the Durbin-Levinson recursion recovering the
/// autoregression coefficients.
pub fn partrans(raw: &[f64], new: &mut [f64]) -> Result<(), EvalError> {
    let p = raw.len();
    if p > 100 {
        return Err(EvalError::Condition(
            "can only transform 100 pars in arima0".to_string(),
        ));
    }
    let mut work = [0.0f64; 100];
    for j in 0..p {
        let mapped = raw[j].tanh();
        work[j] = mapped;
        new[j] = mapped;
    }
    for j in 1..p {
        let a = new[j];
        for k in 0..j {
            work[k] -= a * new[j - k - 1];
        }
        new[..j].copy_from_slice(&work[..j]);
    }
    Ok(())
}

/// invpartrans exactly — the recursion reversed then atanh, the R side
/// needing it once per fit for user-supplied initial values.
pub fn invpartrans(raw: &[f64], new: &mut [f64]) -> Result<(), EvalError> {
    let p = raw.len();
    if p > 100 {
        return Err(EvalError::Condition(
            "can only transform 100 pars in arima0".to_string(),
        ));
    }
    let mut work = [0.0f64; 100];
    work[..p].copy_from_slice(raw);
    new[..p].copy_from_slice(raw);
    for j in (1..p).rev() {
        let a = new[j];
        let denom = 1.0 - a * a;
        for k in 0..j {
            work[k] = (new[k] + a * new[j - k - 1]) / denom;
        }
        new[..j].copy_from_slice(&work[..j]);
    }
    for value in new.iter_mut() {
        *value = value.atanh();
    }
    Ok(())
}

/// dotrans exactly — every parameter group transforming independently,
/// regression coefficients passing through untouched.
pub fn dotrans(
    orders: [usize; 4],
    m: usize,
    raw: &[f64],
    new: &mut [f64],
    trans: bool,
) -> Result<(), EvalError> {
    let n = orders.iter().sum::<usize>() + m;
    new[..n].copy_from_slice(&raw[..n]);
    if !trans {
        return Ok(());
    }
    let mut start = 0;
    for order in orders {
        let end = start + order;
        partrans(&raw[start..end], &mut new[start..end])?;
        start = end;
    }
    Ok(())
}

fn ints_of(heap: &Heap, v: ValueId) -> Result<Vec<i32>, EvalError> {
    match heap.object(v) {
        Some(RObject::Integer(x)) => Ok(x.clone()),
        Some(RObject::Real(x)) => Ok(x.iter().map(|&v| v as i32).collect()),
        Some(RObject::Logical(x)) => Ok(x.clone()),
        _ => Err(EvalError::Condition("integer vector expected".to_string())),
    }
}

/// `.arima0_eval(arma, x, xreg, par, delta, transform, css, ncond)` —
/// one full objective evaluation exactly as arma0fa arranges, answering
/// list(value, sigma2, resid).
pub fn primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, args, env, 8)?;
    let arma = ints_of(heap, v[0])?;
    if arma.len() < 5 {
        return Err(
            EvalError::Condition("'arma' must have at least five entries".to_string()).into(),
        );
    }
    let orders5: [i32; 5] = [arma[0], arma[1], arma[2], arma[3], arma[4]];
    // Every shape validated before any narrowing cast — negative orders,
    // a zero seasonal period carrying seasonal orders, empty series and
    // oversized packed dimensions all refuse exactly as the checked
    // dimension lattice arranges rather than panicking in arithmetic.
    let x = reals_of_value(heap, v[1])?;
    let n = x.len();
    if n == 0 {
        return Err(EvalError::Condition("invalid series length".to_string()).into());
    }
    let ni32 = i32::try_from(n)
        .map_err(|_| EvalError::Condition("series too long in arima0".to_string()))?;
    let (xreg, m) = if v[2] == ValueId::NIL {
        (Vec::new(), 0usize)
    } else {
        let flat = reals_of_value(heap, v[2])?;
        if flat.len() % n != 0 {
            return Err(EvalError::Condition("conflicting xreg length".to_string()).into());
        }
        let cols = flat.len() / n;
        (flat, cols)
    };
    let mi32 = i32::try_from(m)
        .map_err(|_| EvalError::Condition("too many regressors in arima0".to_string()))?;
    let raw = reals_of_value(heap, v[3])?;
    let delta = first_real(heap, v[4])?;
    if !delta.is_finite() {
        return Err(EvalError::Condition("invalid 'delta' in arima0".to_string()).into());
    }
    let trans = logical_or_na(heap, v[5]).unwrap_or(false);
    let css = logical_or_na(heap, v[6]).unwrap_or(false);
    let ncond_raw = first_real(heap, v[7])?;
    if !ncond_raw.is_finite() || ncond_raw.fract() != 0.0 || ncond_raw < 0.0 || ncond_raw > n as f64
    {
        return Err(EvalError::Condition("invalid 'ncond'".to_string()).into());
    }
    let ncond = ncond_raw as i32;
    if orders5.iter().any(|&order| order < 0) {
        return Err(EvalError::Condition("negative arima0 order".to_string()).into());
    }
    let narma64 = orders5[..4].iter().map(|&o| i64::from(o)).sum::<i64>();
    let narma = usize::try_from(narma64)
        .map_err(|_| EvalError::Condition("dimensions too large in arima0".to_string()))?;
    if raw.len() != narma + m {
        return Err(EvalError::Condition("wrong parameter length".to_string()).into());
    }

    // The dimension lattice and memory admission share the model's own
    // checked computation — no parallel estimates, every packed buffer
    // accounted before any allocation.
    let dims = crate::starma::compute_dims(orders5, ni32, mi32, ncond)
        .map_err(|e| EvalError::Condition(format!("invalid arima0 dimensions: {e}")))?;
    let cap = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);
    if dims.total_bytes > cap {
        return Err(EvalError::Condition("dimensions too large in arima0".to_string()).into());
    }

    let mut g = StarmaModel::new(orders5, ni32, mi32, ncond, if trans { 1 } else { 0 }, delta)
        .map_err(|e| EvalError::Condition(format!("starma setup failed: {e}")))?;
    g.w[..n].copy_from_slice(&x);
    g.wkeep[..n].copy_from_slice(&x);
    g.reg[..xreg.len()].copy_from_slice(&xreg);
    let npar_total = narma + m;
    let mut params = vec![0.0f64; npar_total.max(1)];
    dotrans(
        [
            orders5[0] as usize,
            orders5[1] as usize,
            orders5[2] as usize,
            orders5[3] as usize,
        ],
        m,
        &raw,
        &mut params,
        trans,
    )?;
    g.params[..npar_total].copy_from_slice(&params[..npar_total]);

    let mp = g.mp;
    let mq = g.mq;
    let msp = g.msp;
    let msq = g.msq;
    let ns = g.ns;
    let p = g.p;
    let q = g.q;
    if ns > 0 {
        // The seasonal expansion exactly as pacf.c arranges.
        for i in 0..mp as usize {
            g.phi[i] = g.params[i];
        }
        for i in 0..mq as usize {
            g.theta[i] = g.params[i + mp as usize];
        }
        for i in mp..p {
            g.phi[i as usize] = 0.0;
        }
        for i in mq..q {
            g.theta[i as usize] = 0.0;
        }
        for j in 0..msp {
            let idx = ((j + 1) * ns - 1) as usize;
            g.phi[idx] += g.params[(j + mp + mq) as usize];
            for i in 0..mp {
                let idx2 = ((j + 1) * ns + i) as usize;
                g.phi[idx2] -= g.params[i as usize] * g.params[(j + mp + mq) as usize];
            }
        }
        for j in 0..msq {
            let idx = ((j + 1) * ns - 1) as usize;
            g.theta[idx] += g.params[(j + mp + mq + msp) as usize];
            for i in 0..mq {
                let idx2 = ((j + 1) * ns + i) as usize;
                g.theta[idx2] +=
                    g.params[(i + mp) as usize] * g.params[(j + mp + mq + msp) as usize];
            }
        }
    } else {
        for i in 0..mp as usize {
            g.phi[i] = g.params[i];
        }
        for i in 0..mq as usize {
            g.theta[i] = g.params[i + mp as usize];
        }
    }

    let streg = (mp + mq + msp + msq) as usize;
    if m > 0 {
        for i in 0..n {
            let mut tmp = g.wkeep[i];
            for j in 0..m {
                tmp -= g.reg[i + n * j] * g.params[streg + j];
            }
            g.w[i] = tmp;
        }
    }

    let ans = if css {
        // The CSS recursion exactly — AR and MA lags bounded by the
        // conditioned lattice, non-NaN residuals alone contributing.
        let cp = mp + ns * msp;
        let cq = mq + ns * msq;
        let mut nu = 0i64;
        let mut ssq = 0.0f64;
        for i in 0..g.ncond as usize {
            g.resid[i] = 0.0;
        }
        for i in g.ncond as usize..n {
            let mut tmp = g.w[i];
            let jbound_ar = ((i as i32 - g.ncond).min(cp)) as usize;
            for j in 0..jbound_ar {
                tmp -= g.phi[j] * g.w[i - j - 1];
            }
            let jbound_ma = ((i as i32 - g.ncond).min(cq)) as usize;
            for j in 0..jbound_ma {
                tmp -= g.theta[j] * g.resid[i - j - 1];
            }
            g.resid[i] = tmp;
            if !tmp.is_nan() {
                nu += 1;
                ssq += tmp * tmp;
            }
        }
        g.s2 = ssq / nu as f64;
        0.5 * g.s2.ln()
    } else {
        let mut ifault = 0i32;
        starma(&mut g, &mut ifault);
        if ifault != 0 {
            return Err(EvalError::Condition(format!("starma error code {ifault}")).into());
        }
        let mut sumlog = 0.0f64;
        let mut ssq = 0.0f64;
        let mut it = 0i32;
        karma(&mut g, &mut sumlog, &mut ssq, 1, &mut it);
        g.s2 = ssq / g.nused as f64;
        0.5 * ((ssq / g.nused as f64).ln() + sumlog / g.nused as f64)
    };

    let value_id = heap.alloc(RObject::Real(vec![ans]));
    let s2_id = heap.alloc(RObject::Real(vec![g.s2]));
    let resid_id = heap.alloc(RObject::Real(g.resid[..n].to_vec()));
    named_list(
        heap,
        interner,
        vec![("value", value_id), ("sigma2", s2_id), ("resid", resid_id)],
    )
}
