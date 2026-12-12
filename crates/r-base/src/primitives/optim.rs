use super::*;

/// Foreign-interface entries diagnose the absent native routine exactly as
/// GNU's registration lookup does in a session with no loaded DLL symbol.
struct OptimBfgsEnv<'x> {
    heap: &'x mut Heap,
    interner: &'x mut SymbolInterner,
    env: ValueId,
    f_closure: ValueId,
    g_closure: ValueId,
    names: Option<ValueId>,
    parscale: Vec<f64>,
    fnscale: f64,
    ndeps: Vec<f64>,
}

impl<'x> OptimBfgsEnv<'x> {
    fn call_closure(&mut self, closure: ValueId, user_pars: &[f64]) -> Result<ValueId, RSignal> {
        for &xi in user_pars {
            if !xi.is_finite() {
                return Err(
                    EvalError::Condition("non-finite value supplied by optim".to_string()).into(),
                );
            }
        }
        let xv = self.heap.alloc(RObject::Real(user_pars.to_vec()));
        let xv = if let Some(names) = self.names {
            copy_with_attrib(self.heap, self.interner, xv, "names", names).unwrap_or(xv)
        } else {
            xv
        };
        let cell = self.heap.alloc(RObject::Pairlist {
            car: xv,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = self.heap.alloc(RObject::Language {
            car: closure,
            cdr: cell,
            tag: ValueId::NIL,
        });
        eval(self.heap, self.interner, call, self.env)
    }

    fn objective_user(&mut self, user_pars: &[f64]) -> Result<f64, RSignal> {
        let result = self.call_closure(self.f_closure, user_pars)?;
        let vals = reals_of_value(self.heap, result)?;
        if vals.len() != 1 {
            return Err(EvalError::Condition(format!(
                "objective function in optim evaluates to length {} not 1",
                vals.len()
            ))
            .into());
        }
        Ok(vals[0] / self.fnscale)
    }
}

impl<'x> r_stats::optimbfgs::BfgsCallback for OptimBfgsEnv<'x> {
    type Error = RSignal;

    fn fn_value(&mut self, p: &[f64]) -> Result<f64, RSignal> {
        let user: Vec<f64> = p
            .iter()
            .zip(&self.parscale)
            .map(|(x, scale)| x * scale)
            .collect();
        self.objective_user(&user)
    }

    fn gr_value(&mut self, p: &[f64], out: &mut [f64]) -> Result<(), RSignal> {
        if self.g_closure != ValueId::NIL {
            let user: Vec<f64> = p
                .iter()
                .zip(&self.parscale)
                .map(|(x, scale)| x * scale)
                .collect();
            let result = self.call_closure(self.g_closure, &user)?;
            let vals = reals_of_value(self.heap, result)?;
            if vals.len() != p.len() {
                return Err(EvalError::Condition(format!(
                    "gradient in optim evaluated to length {} not {}",
                    vals.len(),
                    p.len()
                ))
                .into());
            }
            for i in 0..p.len() {
                out[i] = vals[i] * self.parscale[i] / self.fnscale;
            }
            return Ok(());
        }
        for i in 0..p.len() {
            let eps = self.ndeps[i];
            let mut xp = p.to_vec();
            let mut xm = p.to_vec();
            xp[i] += eps;
            xm[i] -= eps;
            let val1 = self.fn_value(&xp)?;
            let val2 = self.fn_value(&xm)?;
            out[i] = (val1 - val2) / (2.0 * eps);
            if !out[i].is_finite() {
                return Err(EvalError::Condition(format!(
                    "non-finite finite-difference value [{}]",
                    i + 1
                ))
                .into());
            }
        }
        Ok(())
    }
}

fn optim_control_real(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
    name: &str,
    default: f64,
) -> Result<f64, RSignal> {
    match named_list_element(heap, interner, control, name) {
        Some(value) => Ok(first_real(heap, value)?),
        None => Ok(default),
    }
}

fn optim_control_int(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
    name: &str,
    default: i32,
) -> Result<i32, RSignal> {
    match named_list_element(heap, interner, control, name) {
        Some(value) => Ok(first_real(heap, value)? as i32),
        None => Ok(default),
    }
}

fn optim_control_vector(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
    name: &str,
    n: usize,
    default: f64,
) -> Result<Vec<f64>, RSignal> {
    match named_list_element(heap, interner, control, name) {
        Some(value) => reals_of_value(heap, value).map_err(RSignal::from),
        None => Ok(vec![default; n]),
    }
}

/// The BFGS branch of GNU stats' registered C_optim external exactly:
/// scaled parameters enter vmmin, callbacks receive unscaled parameters,
/// and the public answer multiplies the internal value back by fnscale.
pub(super) fn optim_bfgs_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let user_par = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let n = user_par.len();
    let f_closure = values[1];
    if !matches!(
        heap.object(f_closure),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        return Err(EvalError::Condition("'fn' is not a function".to_string()).into());
    }
    let g_closure = values[2];
    if g_closure != ValueId::NIL
        && !matches!(
            heap.object(g_closure),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        )
    {
        return Err(EvalError::Condition("'gr' is not a function".to_string()).into());
    }
    let control = values[4];
    let fnscale = optim_control_real(heap, interner, control, "fnscale", 1.0)?;
    let parscale = optim_control_vector(heap, interner, control, "parscale", n, 1.0)?;
    if parscale.len() != n {
        return Err(EvalError::Condition("'parscale' is of the wrong length".to_string()).into());
    }
    let ndeps = optim_control_vector(heap, interner, control, "ndeps", n, 1e-3)?;
    if ndeps.len() != n {
        return Err(EvalError::Condition("'ndeps' is of the wrong length".to_string()).into());
    }
    let abstol = optim_control_real(heap, interner, control, "abstol", f64::NEG_INFINITY)?;
    let reltol = optim_control_real(heap, interner, control, "reltol", f64::EPSILON.sqrt())?;
    let maxit = optim_control_int(heap, interner, control, "maxit", 100)?;
    let trace = optim_control_int(heap, interner, control, "trace", 0)? != 0;
    let nreport = optim_control_int(heap, interner, control, "REPORT", 10)?;
    let names = get_attrib(heap, interner, values[0], "names");
    let mut scaled: Vec<f64> = user_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x / scale)
        .collect();
    let mask = vec![true; n];
    let outcome = {
        let mut callback = OptimBfgsEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
            parscale: parscale.clone(),
            fnscale,
            ndeps,
        };
        match r_stats::optimbfgs::vmmin(
            n,
            &mut scaled,
            &mut callback,
            maxit,
            trace,
            &mask,
            abstol,
            reltol,
            nreport,
        ) {
            Ok(outcome) => outcome,
            Err(r_stats::optimbfgs::BfgsError::Config(message)) => {
                return Err(EvalError::Condition(message).into());
            }
            Err(r_stats::optimbfgs::BfgsError::Callback(signal)) => return Err(signal),
        }
    };
    let final_user: Vec<f64> = outcome
        .scaled_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x * scale)
        .collect();
    let par_id = heap.alloc(RObject::Real(final_user));
    let par_id = if let Some(nm) = names {
        copy_with_attrib(heap, interner, par_id, "names", nm).unwrap_or(par_id)
    } else {
        par_id
    };
    let value_id = heap.alloc(RObject::Real(vec![outcome.scaled_value * fnscale]));
    let counts_id = heap.alloc(RObject::Integer(vec![outcome.fncount, outcome.grcount]));
    let count_names: Vec<_> = ["function", "gradient"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let count_names_id = heap.alloc(RObject::String(count_names));
    let counts_id =
        copy_with_attrib(heap, interner, counts_id, "names", count_names_id).unwrap_or(counts_id);
    let conv_id = heap.alloc(RObject::Integer(vec![outcome.convergence]));
    named_list(
        heap,
        interner,
        vec![
            ("par", par_id),
            ("value", value_id),
            ("counts", counts_id),
            ("convergence", conv_id),
            ("message", ValueId::NIL),
        ],
    )
}

/// GNU's registered C_optimhess exactly — central differences of the
/// scaled gradient lattice, fnscale/parscale unscaling, and final symmetry.
pub(super) fn optimhess_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let user_par = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let n = user_par.len();
    let f_closure = values[1];
    let g_closure = values[2];
    let control = values[3];
    let fnscale = optim_control_real(heap, interner, control, "fnscale", 1.0)?;
    let parscale = optim_control_vector(heap, interner, control, "parscale", n, 1.0)?;
    if parscale.len() != n {
        return Err(EvalError::Condition("'parscale' is of the wrong length".to_string()).into());
    }
    let ndeps = optim_control_vector(heap, interner, control, "ndeps", n, 1e-3)?;
    if ndeps.len() != n {
        return Err(EvalError::Condition("'ndeps' is of the wrong length".to_string()).into());
    }
    let names = get_attrib(heap, interner, values[0], "names");
    let mut dpar: Vec<f64> = user_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x / scale)
        .collect();
    let mut ans = vec![0.0f64; n * n];
    {
        let mut callback = OptimBfgsEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
            parscale: parscale.clone(),
            fnscale,
            ndeps: ndeps.clone(),
        };
        let mut df1 = vec![0.0f64; n];
        let mut df2 = vec![0.0f64; n];
        for i in 0..n {
            let eps = ndeps[i] / parscale[i];
            dpar[i] += eps;
            r_stats::optimbfgs::BfgsCallback::gr_value(&mut callback, &dpar, &mut df1)?;
            dpar[i] -= 2.0 * eps;
            r_stats::optimbfgs::BfgsCallback::gr_value(&mut callback, &dpar, &mut df2)?;
            for j in 0..n {
                ans[i * n + j] =
                    fnscale * (df1[j] - df2[j]) / (2.0 * eps * parscale[i] * parscale[j]);
            }
            dpar[i] += eps;
        }
    }
    for i in 0..n {
        for j in 0..i {
            let tmp = 0.5 * (ans[i * n + j] + ans[j * n + i]);
            ans[i * n + j] = tmp;
            ans[j * n + i] = tmp;
        }
    }
    let out = heap.alloc(RObject::Real(ans));
    let dim = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
    let out = copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)?;
    if let Some(nm) = names {
        let dimnames = heap.alloc(RObject::List(vec![nm, nm]));
        copy_with_attrib(heap, interner, out, "dimnames", dimnames).map_err(RSignal::from)
    } else {
        Ok(out)
    }
}

struct OptimNmEnv<'a, 'x> {
    inner: &'a mut OptimBfgsEnv<'x>,
}

impl r_stats::optimnm::NmCallback for OptimNmEnv<'_, '_> {
    type Error = RSignal;

    fn fn_value(&mut self, p: &[f64]) -> Result<f64, RSignal> {
        r_stats::optimbfgs::BfgsCallback::fn_value(self.inner, p)
    }
}

struct OptimCgEnv<'a, 'x> {
    inner: &'a mut OptimBfgsEnv<'x>,
}

impl r_stats::optimcg::CgCallback for OptimCgEnv<'_, '_> {
    type Error = RSignal;

    fn fn_value(&mut self, p: &[f64]) -> Result<f64, RSignal> {
        r_stats::optimbfgs::BfgsCallback::fn_value(self.inner, p)
    }

    fn gr_value(&mut self, p: &[f64], out: &mut [f64]) -> Result<(), RSignal> {
        r_stats::optimbfgs::BfgsCallback::gr_value(self.inner, p, out)
    }
}

impl r_stats::optimsann::SannCallback for OptimBfgsEnv<'_> {
    type Error = RSignal;

    fn fn_value(&mut self, p: &[f64]) -> Result<f64, RSignal> {
        r_stats::optimbfgs::BfgsCallback::fn_value(self, p)
    }

    fn candidate(&mut self, p: &[f64], scale: f64, out: &mut [f64]) -> Result<(), RSignal> {
        if self.g_closure != ValueId::NIL {
            let user: Vec<f64> = p
                .iter()
                .zip(&self.parscale)
                .map(|(x, scale)| x * scale)
                .collect();
            let result = self.call_closure(self.g_closure, &user)?;
            let vals = reals_of_value(self.heap, result)?;
            if vals.len() != p.len() {
                return Err(EvalError::Condition(format!(
                    "candidate point in 'optim' evaluated to length {} not {}",
                    vals.len(),
                    p.len()
                ))
                .into());
            }
            for i in 0..p.len() {
                out[i] = vals[i] / self.parscale[i];
            }
        } else {
            for i in 0..p.len() {
                out[i] = r_stats::blas_madd(scale, self.heap.rng.norm(), p[i]);
            }
        }
        Ok(())
    }

    fn unif(&mut self) -> f64 {
        self.heap.rng.unif()
    }
}

struct OptimResultParts {
    names: Option<ValueId>,
    final_user: Vec<f64>,
    value: f64,
    fncount: i32,
    grcount: i32,
    convergence: i32,
}

fn optim_result_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    parts: OptimResultParts,
) -> EvalResult {
    let par_id = heap.alloc(RObject::Real(parts.final_user));
    let par_id = if let Some(nm) = parts.names {
        copy_with_attrib(heap, interner, par_id, "names", nm).unwrap_or(par_id)
    } else {
        par_id
    };
    let value_id = heap.alloc(RObject::Real(vec![parts.value]));
    let counts_id = heap.alloc(RObject::Integer(vec![parts.fncount, parts.grcount]));
    let count_names: Vec<_> = ["function", "gradient"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let count_names_id = heap.alloc(RObject::String(count_names));
    let counts_id =
        copy_with_attrib(heap, interner, counts_id, "names", count_names_id).unwrap_or(counts_id);
    let conv_id = heap.alloc(RObject::Integer(vec![parts.convergence]));
    named_list(
        heap,
        interner,
        vec![
            ("par", par_id),
            ("value", value_id),
            ("counts", counts_id),
            ("convergence", conv_id),
            ("message", ValueId::NIL),
        ],
    )
}

struct OptimScaledAdmission {
    user_par: Vec<f64>,
    fnscale: f64,
    parscale: Vec<f64>,
    ndeps: Vec<f64>,
    abstol: f64,
    reltol: f64,
    maxit: i32,
    names: Option<ValueId>,
}

/// Shared GNU optim control admission for the deterministic appl kernels.
fn optim_scaled_admission(
    heap: &Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> Result<OptimScaledAdmission, RSignal> {
    let user_par = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let n = user_par.len();
    let control = values[4];
    let fnscale = optim_control_real(heap, interner, control, "fnscale", 1.0)?;
    let parscale = optim_control_vector(heap, interner, control, "parscale", n, 1.0)?;
    if parscale.len() != n {
        return Err(EvalError::Condition("'parscale' is of the wrong length".to_string()).into());
    }
    let ndeps = optim_control_vector(heap, interner, control, "ndeps", n, 1e-3)?;
    if ndeps.len() != n {
        return Err(EvalError::Condition("'ndeps' is of the wrong length".to_string()).into());
    }
    let abstol = optim_control_real(heap, interner, control, "abstol", f64::NEG_INFINITY)?;
    let reltol = optim_control_real(heap, interner, control, "reltol", f64::EPSILON.sqrt())?;
    let maxit = optim_control_int(heap, interner, control, "maxit", 100)?;
    let names = get_attrib(heap, interner, values[0], "names");
    Ok(OptimScaledAdmission {
        user_par,
        fnscale,
        parscale,
        ndeps,
        abstol,
        reltol,
        maxit,
        names,
    })
}

fn optim_function_admission(
    heap: &Heap,
    values: &[ValueId],
) -> Result<(ValueId, ValueId), RSignal> {
    let f_closure = values[1];
    if !matches!(
        heap.object(f_closure),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        return Err(EvalError::Condition("'fn' is not a function".to_string()).into());
    }
    let g_closure = values[2];
    if g_closure != ValueId::NIL
        && !matches!(
            heap.object(g_closure),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        )
    {
        return Err(EvalError::Condition("'gr' is not a function".to_string()).into());
    }
    Ok((f_closure, g_closure))
}

/// The Nelder-Mead branch of GNU stats' registered C_optim external.
pub(super) fn optim_nm_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let OptimScaledAdmission {
        user_par,
        fnscale,
        parscale,
        ndeps,
        abstol,
        reltol,
        maxit,
        names,
    } = optim_scaled_admission(heap, interner, values)?;
    let (f_closure, g_closure) = optim_function_admission(heap, values)?;
    let control = values[4];
    let alpha = optim_control_real(heap, interner, control, "alpha", 1.0)?;
    let beta = optim_control_real(heap, interner, control, "beta", 0.5)?;
    let gamma = optim_control_real(heap, interner, control, "gamma", 2.0)?;
    let n = user_par.len();
    let mut scaled: Vec<f64> = user_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x / scale)
        .collect();
    let outcome = {
        let mut base = OptimBfgsEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
            parscale: parscale.clone(),
            fnscale,
            ndeps,
        };
        let mut callback = OptimNmEnv { inner: &mut base };
        match r_stats::optimnm::nmmin(
            n,
            &mut scaled,
            &mut callback,
            abstol,
            reltol,
            alpha,
            beta,
            gamma,
            maxit,
        ) {
            Ok(outcome) => outcome,
            Err(r_stats::optimnm::NmError::Config(message)) => {
                return Err(EvalError::Condition(message).into());
            }
            Err(r_stats::optimnm::NmError::Callback(signal)) => return Err(signal),
        }
    };
    let final_user: Vec<f64> = outcome
        .scaled_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x * scale)
        .collect();
    optim_result_list(
        heap,
        interner,
        OptimResultParts {
            names,
            final_user,
            value: outcome.scaled_value * fnscale,
            fncount: outcome.fncount,
            grcount: r_core::object::NA_INTEGER,
            convergence: outcome.convergence,
        },
    )
}

/// The conjugate-gradient branch of GNU stats' registered C_optim external.
pub(super) fn optim_cg_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let OptimScaledAdmission {
        user_par,
        fnscale,
        parscale,
        ndeps,
        abstol,
        reltol,
        maxit,
        names,
    } = optim_scaled_admission(heap, interner, values)?;
    let (f_closure, g_closure) = optim_function_admission(heap, values)?;
    let cg_type = optim_control_int(heap, interner, values[4], "type", 1)?;
    let n = user_par.len();
    let mut scaled: Vec<f64> = user_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x / scale)
        .collect();
    let outcome = {
        let mut base = OptimBfgsEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
            parscale: parscale.clone(),
            fnscale,
            ndeps,
        };
        let mut callback = OptimCgEnv { inner: &mut base };
        match r_stats::optimcg::cgmin(
            n,
            &mut scaled,
            &mut callback,
            abstol,
            reltol,
            cg_type,
            maxit,
        ) {
            Ok(outcome) => outcome,
            Err(r_stats::optimcg::CgError::Config(message)) => {
                return Err(EvalError::Condition(message).into());
            }
            Err(r_stats::optimcg::CgError::Callback(signal)) => return Err(signal),
        }
    };
    let final_user: Vec<f64> = outcome
        .scaled_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x * scale)
        .collect();
    optim_result_list(
        heap,
        interner,
        OptimResultParts {
            names,
            final_user,
            value: outcome.scaled_value * fnscale,
            fncount: outcome.fncount,
            grcount: outcome.grcount,
            convergence: outcome.convergence,
        },
    )
}

/// The simulated-annealing branch of GNU stats' registered C_optim
/// external. `gr` is the candidate generator in this branch exactly as
/// GNU arranges; absent, the Gaussian Markov kernel consumes the session
/// normal stream.
pub(super) fn optim_sann_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let OptimScaledAdmission {
        user_par,
        fnscale,
        parscale,
        ndeps,
        abstol: _,
        reltol: _,
        maxit,
        names,
    } = optim_scaled_admission(heap, interner, values)?;
    let (f_closure, g_closure) = optim_function_admission(heap, values)?;
    let control = values[4];
    let tmax = optim_control_int(heap, interner, control, "tmax", 10)?;
    let temp = optim_control_real(heap, interner, control, "temp", 10.0)?;
    if tmax < 1 {
        return Err(EvalError::Condition("'tmax' is not a positive integer".to_string()).into());
    }
    let n = user_par.len();
    let mut scaled: Vec<f64> = user_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x / scale)
        .collect();
    r_core::rng::import_random_seed(heap, interner)?;
    let outcome = {
        let mut callback = OptimBfgsEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
            parscale: parscale.clone(),
            fnscale,
            ndeps,
        };
        match r_stats::optimsann::samin(n, &mut scaled, &mut callback, maxit, tmax, temp) {
            Ok(outcome) => outcome,
            Err(r_stats::optimsann::SannError::Config(message)) => {
                return Err(EvalError::Condition(message).into());
            }
            Err(r_stats::optimsann::SannError::Callback(signal)) => return Err(signal),
        }
    };
    r_core::rng::sync_random_seed(heap, interner);
    let final_user: Vec<f64> = outcome
        .scaled_par
        .iter()
        .zip(&parscale)
        .map(|(x, scale)| x * scale)
        .collect();
    optim_result_list(
        heap,
        interner,
        OptimResultParts {
            names,
            final_user,
            value: outcome.scaled_value * fnscale,
            fncount: if n > 0 { maxit } else { 1 },
            grcount: r_core::object::NA_INTEGER,
            convergence: 0,
        },
    )
}

type NlmCacheEntry = (Vec<f64>, f64, Vec<f64>, Vec<f64>);

/// GNU's nlm optimizer bridge exactly as optimize.c arranges — the
/// closure invoked through a synthetic call, the last five evaluations
/// cached, derivative attributes arming the analytic lattice.
struct NlmObjective<'x> {
    heap: &'x mut Heap,
    interner: &'x mut SymbolInterner,
    env: ValueId,
    closure: ValueId,
    have_gradient: bool,
    have_hessian: bool,
    ft: Vec<NlmCacheEntry>,
}

impl<'x> NlmObjective<'x> {
    fn ft_lookup(&self, x: &[f64]) -> Option<usize> {
        self.ft
            .iter()
            .position(|(fx, _, _, _)| fx.len() == x.len() && fx.iter().zip(x).all(|(a, b)| a == b))
    }

    fn evaluate(&mut self, x: &[f64]) -> Result<(f64, Vec<f64>, Vec<f64>), RSignal> {
        for &xi in x {
            if !xi.is_finite() {
                return Err(
                    EvalError::Condition("non-finite value supplied by 'nlm'".to_string()).into(),
                );
            }
        }
        let xv = self.heap.alloc(RObject::Real(x.to_vec()));
        let cell = self.heap.alloc(RObject::Pairlist {
            car: xv,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = self.heap.alloc(RObject::Language {
            car: self.closure,
            cdr: cell,
            tag: ValueId::NIL,
        });
        let result = eval(self.heap, self.interner, call, self.env)?;
        let f = match self.heap.object(result) {
            Some(RObject::Real(v)) if v.len() == 1 => {
                let val = v[0];
                if val.is_finite() {
                    val
                } else if val == f64::NEG_INFINITY {
                    signal_warning(
                        self.heap,
                        self.interner,
                        "-Inf replaced by maximally negative value",
                        self.env,
                    )?;
                    -f64::MAX
                } else {
                    let what = if val.is_nan() { "NA/NaN" } else { "Inf" };
                    signal_warning(
                        self.heap,
                        self.interner,
                        &format!("{what} replaced by maximum positive value"),
                        self.env,
                    )?;
                    f64::MAX
                }
            }
            Some(RObject::Integer(v)) if v.len() == 1 => {
                if v[0] == i32::MIN {
                    signal_warning(
                        self.heap,
                        self.interner,
                        "NA replaced by maximum positive value",
                        self.env,
                    )?;
                    f64::MAX
                } else {
                    v[0] as f64
                }
            }
            _ => {
                return Err(EvalError::Condition(
                    "invalid function value in 'nlm' optimizer".to_string(),
                )
                .into());
            }
        };
        let mut grad = Vec::new();
        let mut hess = Vec::new();
        if self.have_gradient {
            // the analytic contract exactly as optimize.c's lattice arranges —
            // once the first evaluation arms the gradient every evaluation
            // must supply it at shape, anything less is a coding error
            let n = x.len();
            match get_attrib(self.heap, self.interner, result, "gradient") {
                Some(g)
                    if matches!(
                        self.heap.object(g),
                        Some(RObject::Real(_)) | Some(RObject::Integer(_))
                    ) =>
                {
                    grad = real_values(self.heap, g);
                    if grad.len() != n {
                        return Err(EvalError::Condition(
                            "invalid gradient length in 'nlm' optimizer".to_string(),
                        )
                        .into());
                    }
                }
                _ => {
                    return Err(EvalError::Condition(
                        "invalid gradient length in 'nlm' optimizer".to_string(),
                    )
                    .into());
                }
            }
            if self.have_hessian {
                match get_attrib(self.heap, self.interner, result, "hessian") {
                    Some(h)
                        if matches!(
                            self.heap.object(h),
                            Some(RObject::Real(_)) | Some(RObject::Integer(_))
                        ) =>
                    {
                        hess = real_values(self.heap, h);
                        if hess.len() != n * n {
                            return Err(EvalError::Condition(
                                "invalid hessian length in 'nlm' optimizer".to_string(),
                            )
                            .into());
                        }
                    }
                    _ => {
                        return Err(EvalError::Condition(
                            "invalid hessian length in 'nlm' optimizer".to_string(),
                        )
                        .into());
                    }
                }
            }
        }
        Ok((f, grad, hess))
    }

    fn value_impl(&mut self, x: &[f64]) -> Result<f64, RSignal> {
        if let Some(i) = self.ft_lookup(x) {
            return Ok(self.ft[i].1);
        }
        let (f, grad, hess) = self.evaluate(x)?;
        if self.ft.len() >= 5 {
            self.ft.remove(0);
        }
        self.ft.push((x.to_vec(), f, grad, hess));
        Ok(f)
    }

    fn lookup_or_eval(&mut self, x: &[f64]) -> Result<usize, RSignal> {
        if let Some(i) = self.ft_lookup(x) {
            return Ok(i);
        }
        let _ = self.value_impl(x)?;
        self.ft_lookup(x).ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "function value caching for optimization is seriously confused".to_string(),
            ))
        })
    }
}

impl<'x> r_stats::nlm::Objective for NlmObjective<'x> {
    fn value(&mut self, x: &[f64]) -> Result<f64, RSignal> {
        self.value_impl(x)
    }
    fn gradient(&mut self, x: &[f64], dst: &mut [f64]) -> Result<(), RSignal> {
        let i = self.lookup_or_eval(x)?;
        let stored = self.ft[i].2.clone();
        if stored.len() < dst.len() {
            return Err(EvalError::Condition(
                "invalid gradient length in 'nlm' optimizer".to_string(),
            )
            .into());
        }
        dst.copy_from_slice(&stored[..dst.len()]);
        Ok(())
    }
    fn hessian(&mut self, x: &[f64], dst: &mut [f64]) -> Result<(), RSignal> {
        let i = self.lookup_or_eval(x)?;
        // integer square root exactly as the n*n arrangement arranges — no
        // floating point in the dimension recovery
        let mut n = 0usize;
        while n.checked_mul(n).is_some_and(|v| v < dst.len()) {
            n += 1;
        }
        let stored = self.ft[i].3.clone();
        if stored.len() < n * n {
            return Err(EvalError::Condition(
                "invalid hessian length in 'nlm' optimizer".to_string(),
            )
            .into());
        }
        for j in 0..n {
            for k in j..n {
                dst[k + j * n] = stored[k + j * n];
            }
        }
        Ok(())
    }
}

pub(super) fn real_values(heap: &Heap, v: ValueId) -> Vec<f64> {
    match heap.object(v) {
        Some(RObject::Real(vv)) => vv.clone(),
        Some(RObject::Integer(vv)) => vv
            .iter()
            .map(|x| if *x == i32::MIN { f64::NAN } else { *x as f64 })
            .collect(),
        Some(RObject::Logical(vv)) => vv
            .iter()
            .map(|x| if *x == i32::MIN { f64::NAN } else { *x as f64 })
            .collect(),
        _ => Vec::new(),
    }
}

/// The `.nlm_fit` primitive exactly as optimize.c's nlm entry arranges.
pub(super) fn nlm_fit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 11)?;
    let closure = operands[0];
    if !matches!(
        heap.object(closure),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        return Err(EvalError::Condition("attempt to minimize non-function".to_string()).into());
    }
    let fixparam = |heap: &Heap,
                    interner: &SymbolInterner,
                    v: ValueId,
                    n: usize|
     -> Result<Vec<f64>, RSignal> {
        let numeric = matches!(
            heap.object(v),
            Some(RObject::Real(_)) | Some(RObject::Integer(_)) | Some(RObject::Logical(_))
        );
        if !numeric {
            return Err(EvalError::Condition("numeric parameter expected".to_string()).into());
        }
        let vals = real_values(heap, v);
        if n == 0 {
            if vals.is_empty() {
                return Err(EvalError::Condition("invalid parameter length".to_string()).into());
            }
        } else if vals.len() != n {
            return Err(EvalError::Condition("conflicting parameter lengths".to_string()).into());
        }
        // optimize.c's fixparam exactly — nonfinite or missing entries
        // reject before the objective ever runs
        if vals.iter().any(|v| !v.is_finite()) {
            return Err(EvalError::Condition("missing value in parameter".to_string()).into());
        }
        let _ = interner;
        Ok(vals)
    };
    let mut x = fixparam(heap, interner, operands[1], 0)?;
    let n = x.len();
    let want_hessian = logical_scalar(heap, operands[2]);
    let typsiz = fixparam(heap, interner, operands[3], n)?;
    let scalar = |heap: &Heap, v: ValueId| -> Result<f64, RSignal> {
        let vals = real_values(heap, v);
        let val = vals.first().copied().unwrap_or(f64::NAN);
        if val.is_nan() {
            return Err(EvalError::Condition("invalid NA value in parameter".to_string()).into());
        }
        Ok(val)
    };
    let scalar_int = |heap: &Heap, v: ValueId| -> Result<i32, RSignal> {
        let vals = real_values(heap, v);
        let val = vals.first().copied().unwrap_or(f64::NAN);
        if val.is_nan() {
            return Err(EvalError::Condition("invalid NA value in parameter".to_string()).into());
        }
        Ok(val as i32)
    };
    let fscale = scalar(heap, operands[4])?;
    let omsg = scalar_int(heap, operands[5])?;
    let mut msg = omsg;
    let ndigit = scalar_int(heap, operands[6])?;
    let gradtol = scalar(heap, operands[7])?;
    let stepmax = scalar(heap, operands[8])?;
    let steptol = scalar(heap, operands[9])?;
    let iterlim = scalar_int(heap, operands[10])?;

    // the scratch admission exactly as the uncmin workspace arranges —
    // the driver lattice rides a, udiag, g, p, xpls, fpls plus the
    // fdhess lattice and the five-slot derivative cache, every byte
    // accounted before the objective evaluates once
    {
        let nn = n.checked_mul(n).ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "dimensions too large in nlm".to_string(),
            ))
        })?;
        let cache_slot = 1usize
            .checked_add(2 * n)
            .and_then(|v| v.checked_add(nn))
            .ok_or_else(|| {
                RSignal::from(EvalError::Condition(
                    "dimensions too large in nlm".to_string(),
                ))
            })?;
        let elems = 3usize
            .checked_mul(nn)
            .and_then(|v| v.checked_add(8 * n))
            .and_then(|v| v.checked_add(5 * cache_slot))
            .ok_or_else(|| {
                RSignal::from(EvalError::Condition(
                    "dimensions too large in nlm".to_string(),
                ))
            })?;
        let bytes = elems.checked_mul(8).ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "dimensions too large in nlm".to_string(),
            ))
        })?;
        let cap = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);
        if bytes > cap {
            return Err(EvalError::Condition("dimensions too large in nlm".to_string()).into());
        }
    }

    // the first evaluation probing derivative attributes exactly as
    // optimize.c arranges — analytic lattices arming on length and mode.
    let mut have_gradient = false;
    let mut have_hessian = false;
    let mut iagflg = 0;
    let mut iahflg = 0;
    {
        let xv = heap.alloc(RObject::Real(x.clone()));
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
        let value = eval(heap, interner, call, caller_env)?;
        if let Some(g) = get_attrib(heap, interner, value, "gradient") {
            let glen = vector_length(heap, g).unwrap_or(0);
            let numeric = matches!(
                heap.object(g),
                Some(RObject::Real(_)) | Some(RObject::Integer(_))
            );
            if glen == n && numeric {
                iagflg = 1;
                have_gradient = true;
                if let Some(h) = get_attrib(heap, interner, value, "hessian") {
                    let hlen = vector_length(heap, h).unwrap_or(0);
                    let hnumeric = matches!(
                        heap.object(h),
                        Some(RObject::Real(_)) | Some(RObject::Integer(_))
                    );
                    if hlen == n * n && hnumeric {
                        iahflg = 1;
                        have_hessian = true;
                    } else {
                        signal_warning(
                            heap,
                            interner,
                            "hessian supplied is of the wrong length or mode, so ignored",
                            caller_env,
                        )?;
                    }
                }
            } else {
                signal_warning(
                    heap,
                    interner,
                    "gradient supplied is of the wrong length or mode, so ignored",
                    caller_env,
                )?;
            }
        }
    }
    if (msg / 4) % 2 == 1 && iahflg == 0 {
        msg -= 4;
    }
    if (msg / 2) % 2 == 1 && iagflg == 0 {
        msg -= 2;
    }

    let outcome = {
        let mut obj = NlmObjective {
            heap,
            interner,
            env: caller_env,
            closure,
            have_gradient,
            have_hessian,
            ft: Vec::new(),
        };
        r_stats::nlm::nlm_fit(
            &mut obj,
            &mut x,
            &typsiz,
            fscale,
            msg,
            ndigit,
            iterlim,
            iagflg,
            iahflg,
            gradtol,
            stepmax,
            steptol,
            want_hessian,
        )?
    };
    let code_out = outcome.code;

    if outcome.msg < 0 {
        let text = match outcome.msg {
            -1 => "non-positive number of parameters in nlm".to_string(),
            -2 => "nlm is inefficient for 1-d problems".to_string(),
            -3 => "invalid gradient tolerance in nlm".to_string(),
            -4 => "invalid iteration limit in nlm".to_string(),
            -5 => "minimization function has no good digits in nlm".to_string(),
            -6 => "no analytic gradient to check in nlm!".to_string(),
            -7 => "no analytic Hessian to check in nlm!".to_string(),
            -21 => "probable coding error in analytic gradient".to_string(),
            -22 => "probable coding error in analytic Hessian".to_string(),
            other => format!(
                "*** unknown error message (msg = {other}) in nlm()\n*** should not happen!"
            ),
        };
        return Err(EvalError::Condition(text).into());
    }
    if code_out != 0 && (omsg & 8) == 0 {
        let text = match code_out {
            1 => "Relative gradient close to zero.\nCurrent iterate is probably solution.\n",
            2 => "Successive iterates within tolerance.\nCurrent iterate is probably solution.\n",
            3 => {
                "Last global step failed to locate a point lower than x.\nEither x is an approximate local minimum of the function,\nthe function is too non-linear for this algorithm,\nor steptol is too large.\n"
            }
            4 => "Iteration limit exceeded.  Algorithm failed.\n",
            5 => {
                "Maximum step size exceeded 5 consecutive times.\nEither the function is unbounded below,\nbecomes asymptotic to a finite value\nfrom above in some direction,\nor stepmx is too small.\n"
            }
            _ => "",
        };
        heap.io.output.push_str(text);
        heap.io.output.push('\n');
    }

    let mut names = Vec::new();
    let mut values = Vec::new();
    let push = |heap: &mut Heap,
                interner: &mut SymbolInterner,
                names: &mut Vec<ValueId>,
                values: &mut Vec<ValueId>,
                name: &str,
                value: RObject| {
        names.push(heap.alloc(RObject::String(vec![interner.intern_string(name)])));
        values.push(heap.alloc(value));
    };
    push(
        heap,
        interner,
        &mut names,
        &mut values,
        "minimum",
        RObject::Real(vec![outcome.minimum]),
    );
    push(
        heap,
        interner,
        &mut names,
        &mut values,
        "estimate",
        RObject::Real(outcome.estimate),
    );
    push(
        heap,
        interner,
        &mut names,
        &mut values,
        "gradient",
        RObject::Real(outcome.gradient),
    );
    if want_hessian && let Some(h) = outcome.hessian {
        let hid = heap.alloc(RObject::Real(h));
        let dims = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
        let hid = copy_with_attrib(heap, interner, hid, "dim", dims).unwrap_or(hid);
        names.push(heap.alloc(RObject::String(vec![interner.intern_string("hessian")])));
        values.push(hid);
    }
    push(
        heap,
        interner,
        &mut names,
        &mut values,
        "code",
        RObject::Integer(vec![code_out]),
    );
    push(
        heap,
        interner,
        &mut names,
        &mut values,
        "iterations",
        RObject::Integer(vec![outcome.iterations]),
    );

    let list = heap.alloc(RObject::List(values));
    let names_id = heap.alloc(RObject::List(names));
    // the names lattice rides as a character vector exactly as the
    // attribute arrangement arranges
    let name_strings: Vec<_> = ["minimum", "estimate", "gradient"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let _ = (names_id, name_strings);
    let count = if let Some(RObject::List(v)) = heap.object(list) {
        v.len()
    } else {
        0
    };
    let all_names: Vec<&str> = if want_hessian && count == 6 {
        vec![
            "minimum",
            "estimate",
            "gradient",
            "hessian",
            "code",
            "iterations",
        ]
    } else {
        vec!["minimum", "estimate", "gradient", "code", "iterations"]
    };
    let ids: Vec<_> = all_names
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_vec = heap.alloc(RObject::String(ids));
    copy_with_attrib(heap, interner, list, "names", names_vec).map_err(RSignal::from)
}
