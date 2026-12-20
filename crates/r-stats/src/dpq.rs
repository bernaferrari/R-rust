//! Density, distribution, quantile, and selected special-function wrappers —
//! GNU's DPQ argument-resolution rules over the pure-Rust nmath cores.

use r_core::attrib::is_factor;
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_REAL_BITS, RObject};
use r_core::prim::{
    bind_formals, first_real, logical_or_na, match_raw_args_with_warnings, materialize_operand,
    numeric_vector, scalar_as_logical, vector_length,
};
use r_core::primitive_ids::*;
use r_core::roots::RootFrame;
use r_math::error::WarningSink;

#[derive(Clone, Copy)]
enum Parameter {
    Required(&'static str),
    Default(&'static str, f64),
    Rate,
}

impl Parameter {
    fn name(self) -> &'static str {
        match self {
            Self::Required(name) | Self::Default(name, _) => name,
            Self::Rate => "rate",
        }
    }

    fn values(
        self,
        heap: &mut Heap,
        interner: &SymbolInterner,
        value: Option<ValueId>,
    ) -> Result<Vec<f64>, RSignal> {
        match (value, self) {
            (_, Self::Rate) => rate_values(heap, interner, value),
            (Some(v), _) => numeric(heap, v),
            (None, Self::Default(_, x)) => Ok(vec![x]),
            (None, Self::Required(name)) => Err(missing(name)),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Extra {
    None,
    Noncentrality,
    GammaScale,
    NegativeBinomialMean,
}

struct Family {
    functions: [PrimitiveId; 3],
    first: Parameter,
    second: Option<Parameter>,
    extra: Extra,
}

// Density, CDF and quantile wrappers share the same family parameters.
// The extra formal precedes the flags even when it replaces another value.
const FAMILIES: &[Family] = {
    use Parameter::{Default, Required};
    const fn family(
        functions: [PrimitiveId; 3],
        first: Parameter,
        second: Option<Parameter>,
        extra: Extra,
    ) -> Family {
        Family {
            functions,
            first,
            second,
            extra,
        }
    }
    &[
        family(
            [DNORM, PNORM, QNORM],
            Default("mean", 0.),
            Some(Default("sd", 1.)),
            Extra::None,
        ),
        family([DPOIS, PPOIS, QPOIS], Required("lambda"), None, Extra::None),
        family(
            [DBINOM, PBINOM, QBINOM],
            Required("size"),
            Some(Required("prob")),
            Extra::None,
        ),
        family(
            [DBETA, PBETA, QBETA],
            Required("shape1"),
            Some(Required("shape2")),
            Extra::Noncentrality,
        ),
        family([DT, PT, QT], Required("df"), None, Extra::Noncentrality),
        family(
            [DF, PF, QF],
            Required("df1"),
            Some(Required("df2")),
            Extra::Noncentrality,
        ),
        family(
            [DCAUCHY, PCAUCHY, QCAUCHY],
            Default("location", 0.),
            Some(Default("scale", 1.)),
            Extra::None,
        ),
        family(
            [DCHISQ, PCHISQ, QCHISQ],
            Required("df"),
            None,
            Extra::Noncentrality,
        ),
        family([DEXP, PEXP, QEXP], Parameter::Rate, None, Extra::None),
        family(
            [DGAMMA, PGAMMA, QGAMMA],
            Required("shape"),
            Some(Parameter::Rate),
            Extra::GammaScale,
        ),
        family([DGEOM, PGEOM, QGEOM], Required("prob"), None, Extra::None),
        family(
            [DNBINOM, PNBINOM, QNBINOM],
            Required("size"),
            Some(Required("prob")),
            Extra::NegativeBinomialMean,
        ),
        family(
            [DWEIBULL, PWEIBULL, QWEIBULL],
            Required("shape"),
            Some(Default("scale", 1.)),
            Extra::None,
        ),
        family(
            [DUNIF, PUNIF, QUNIF],
            Default("min", 0.),
            Some(Default("max", 1.)),
            Extra::None,
        ),
    ]
};

fn missing(name: &str) -> RSignal {
    EvalError::Condition(format!("argument \"{name}\" is missing, with no default")).into()
}

fn numeric(heap: &Heap, value: ValueId) -> Result<Vec<f64>, RSignal> {
    heap.object(value)
        .and_then(r_core::altrep::numeric_elements_as_real)
        .ok_or_else(math_function_err)
}

fn math_function_err() -> RSignal {
    EvalError::TypeError("Non-numeric argument to mathematical function").into()
}

fn factor_arithmetic_warning(heap: &mut Heap, interner: &SymbolInterner, op: &str, call: &str) {
    let (open, close) = r_core::print::squote_marks(heap, interner);
    heap.defer_warning((
        format!("{open}{op}{close} not meaningful for factors"),
        Some(call.into()),
    ));
}

fn arithmetic_values(heap: &Heap, value: ValueId) -> Result<Vec<f64>, RSignal> {
    match heap.object(value) {
        None | Some(RObject::Nil) => Ok(Vec::new()),
        Some(RObject::Complex(_)) => Err(math_function_err()),
        _ => numeric(heap, value)
            .map_err(|_| EvalError::TypeError("non-numeric argument to binary operator").into()),
    }
}

fn rate_values(
    heap: &mut Heap,
    interner: &SymbolInterner,
    rate: Option<ValueId>,
) -> Result<Vec<f64>, RSignal> {
    let Some(rate) = rate else {
        return Ok(vec![1.0]);
    };
    if is_factor(heap, interner, rate) {
        factor_arithmetic_warning(heap, interner, "/", "Ops.factor(1, rate)");
        return Ok(vec![
            f64::from_bits(NA_REAL_BITS);
            vector_length(heap, rate).unwrap_or(0)
        ]);
    }
    arithmetic_values(heap, rate)
}

/// The R wrapper checks an explicit rate/scale pair before it calls the
/// math routine, so a conflict must not force x, shape or the flags.
fn checked_gamma_scale(
    heap: &mut Heap,
    interner: &SymbolInterner,
    rate: ValueId,
    scale: ValueId,
) -> Result<Vec<f64>, RSignal> {
    if is_factor(heap, interner, rate) || is_factor(heap, interner, scale) {
        factor_arithmetic_warning(heap, interner, "*", "Ops.factor(rate, scale)");
        return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
    }
    let rates = arithmetic_values(heap, rate)?;
    let scales = arithmetic_values(heap, scale)?;
    if rates.is_empty() || scales.is_empty() {
        return Err(EvalError::TypeError("argument is of length zero").into());
    }
    if rates.len() != 1 || scales.len() != 1 {
        return Err(EvalError::TypeError("the condition has length > 1").into());
    }
    let deviation = (rates[0] * scales[0] - 1.0).abs();
    if deviation.is_nan() {
        return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
    }
    const CONFLICT: &str = "specify 'rate' or 'scale' but not both";
    if deviation >= 1e-15 {
        return Err(EvalError::TypeError(CONFLICT).into());
    }
    let call = r_core::print::deparse(heap, interner, heap.eval.primitive_call);
    heap.defer_warning((CONFLICT.into(), Some(call)));
    Ok(scales)
}

struct DistributionArgs {
    xs: Vec<f64>,
    param1s: Vec<f64>,
    param2s: Vec<f64>,
    ncps: Vec<f64>,
    nbinom_use_mu: bool,
    lower_flag: bool,
    log_flag: bool,
}

impl Family {
    fn formals(&self, which: PrimitiveId) -> Vec<&'static str> {
        let [density, cdf, _] = self.functions;
        let input = if which == density {
            "x"
        } else if which == cdf {
            "q"
        } else {
            "p"
        };
        let mut names = vec![input, self.first.name()];
        if let Some(param) = self.second {
            names.push(param.name());
        }
        match self.extra {
            Extra::None => (),
            Extra::Noncentrality => names.push("ncp"),
            Extra::GammaScale => names.push("scale"),
            Extra::NegativeBinomialMean => names.push("mu"),
        }
        if which == density {
            names.push("log");
        } else {
            names.extend(["lower.tail", "log.p"]);
        }
        names
    }

    fn bind(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        which: PrimitiveId,
        args: ValueId,
        caller_env: ValueId,
        frame: &RootFrame,
    ) -> Result<DistributionArgs, RSignal> {
        let names = self.formals(which);
        let matched = match_raw_args_with_warnings(heap, interner, args, caller_env, &names)?;
        // An explicit blank occupies a slot but still selects its default.
        let mut slots = matched
            .into_iter()
            .map(|arg| arg.filter(|&v| v != ValueId::MISSING));
        let input = slots.next().flatten();
        let first = slots.next().flatten();
        let second = self.second.and_then(|_| slots.next().flatten());
        let extra = if self.extra == Extra::None {
            None
        } else {
            slots.next().flatten()
        };
        let mu = extra.filter(|_| self.extra == Extra::NegativeBinomialMean);
        if mu.is_some() && second.is_some() {
            return Err(EvalError::TypeError("'prob' and 'mu' both specified").into());
        }
        let force = |heap: &mut Heap, interner: &mut SymbolInterner, expr| {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = frame.protect(force_if_promise(heap, interner, value)?);
            materialize_operand(heap, value)
        };
        let checked_scale = match (self.extra, second, extra) {
            (Extra::GammaScale, Some(rate), Some(scale)) => {
                let rate = force(heap, interner, rate)?;
                let scale = force(heap, interner, scale)?;
                Some(checked_gamma_scale(heap, interner, rate, scale)?)
            }
            _ => None,
        };
        let xs = force(heap, interner, input.ok_or_else(|| missing(names[0]))?)?;
        let first = first.map(|expr| force(heap, interner, expr)).transpose()?;
        let param1s = self.first.values(heap, interner, first)?;
        let mut ncps = vec![0.0];
        let param2s = if let Some(scale) = checked_scale {
            scale
        } else {
            let second = second.map(|expr| force(heap, interner, expr)).transpose()?;
            let extra = extra.map(|expr| force(heap, interner, expr)).transpose()?;
            if self.extra == Extra::Noncentrality
                && let Some(ncp) = extra
            {
                ncps = numeric(heap, ncp)?;
            }
            match (self.extra, extra, self.second) {
                (Extra::GammaScale | Extra::NegativeBinomialMean, Some(value), _) => {
                    numeric(heap, value)?
                }
                (Extra::GammaScale, None, _) => {
                    let mut rates = rate_values(heap, interner, second)?;
                    for rate in &mut rates {
                        *rate = 1.0 / *rate;
                    }
                    rates
                }
                (_, _, Some(param)) => param.values(heap, interner, second)?,
                _ => vec![0.0],
            }
        };
        let mut next_flag = |default| -> Result<bool, RSignal> {
            let Some(expr) = slots.next().flatten() else {
                return Ok(default);
            };
            let value = force(heap, interner, expr)?;
            Ok(scalar_as_logical(heap, interner, value) != 0)
        };
        let lower_flag = which == self.functions[0] || next_flag(true)?;
        let log_flag = next_flag(false)?;
        let xs = numeric(heap, xs)?;
        let nbinom_use_mu = mu.is_some();
        Ok(DistributionArgs {
            xs,
            param1s,
            param2s,
            ncps,
            nbinom_use_mu,
            lower_flag,
            log_flag,
        })
    }
}

pub fn dpq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    which: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let family = FAMILIES
        .iter()
        .find(|f| f.functions.contains(&which))
        .ok_or(EvalError::TypeError("unknown distribution"))?;
    let roots = heap.eval.eval_roots.frame();
    let DistributionArgs {
        xs,
        param1s,
        param2s,
        ncps,
        nbinom_use_mu,
        lower_flag,
        log_flag,
    } = family.bind(heap, interner, which, args, caller_env, &roots)?;
    let lengths = [xs.len(), param1s.len(), param2s.len(), ncps.len()];
    if lengths.contains(&0) {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let n = lengths.into_iter().max().unwrap_or_default();
    heap.check_allocation(n, size_of::<f64>())?;
    let mut produced_nan = false;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let inputs = [
            xs[i % xs.len()],
            param1s[i % param1s.len()],
            param2s[i % param2s.len()],
            ncps[i % ncps.len()],
        ];
        let result = if inputs.into_iter().any(r_core::object::is_na_real) {
            f64::from_bits(NA_REAL_BITS)
        } else if inputs.into_iter().any(f64::is_nan) {
            f64::NAN
        } else {
            let value = kernel(
                which,
                inputs,
                lower_flag,
                log_flag,
                nbinom_use_mu,
                &mut heap.math.warnings,
            );
            produced_nan |= value.is_nan();
            value
        };
        out.push(result);
    }
    if produced_nan {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

fn kernel(
    which: PrimitiveId,
    [x, param1, param2, ncp]: [f64; 4],
    lower_flag: bool,
    log_flag: bool,
    nbinom_use_mu: bool,
    warnings: &mut WarningSink,
) -> f64 {
    match which {
        DNORM => r_math::dist::normal::dnorm4_inner(x, param1, param2, log_flag),
        PNORM => r_math::dist::normal::pnorm5_inner(x, param1, param2, lower_flag, log_flag),
        QNORM => r_math::dist::normal::qnorm5_inner(x, param1, param2, lower_flag, log_flag),
        DPOIS => r_math::dist::poisson::dpois_inner_with_warnings(x, param1, log_flag, warnings),
        PPOIS => r_math::dist::poisson::ppois_inner_with_warnings(
            x, param1, lower_flag, log_flag, warnings,
        ),
        DBINOM => r_math::dist::binomial::dbinom_inner_with_warnings(
            x, param1, param2, log_flag, warnings,
        ),
        PBINOM => r_math::dist::binomial::pbinom_inner_with_warnings(
            x, param1, param2, lower_flag, log_flag, warnings,
        ),
        DBETA => {
            if ncp != 0.0 {
                r_math::dist::nbeta::dnbeta_inner(x, param1, param2, ncp, log_flag)
            } else {
                r_math::dist::beta::dbeta_inner(x, param1, param2, log_flag)
            }
        }
        PBETA => {
            if ncp != 0.0 {
                r_math::dist::nbeta::pnbeta_inner_with_warnings(
                    x, param1, param2, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::beta::pbeta_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            }
        }
        QBETA => {
            if ncp != 0.0 {
                r_math::dist::nbeta::qnbeta_inner_with_warnings(
                    x, param1, param2, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::beta::qbeta_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            }
        }
        DT => {
            if ncp != 0.0 {
                r_math::dist::nt_dist::dnt_inner_with_warnings(x, param1, ncp, log_flag, warnings)
            } else {
                r_math::dist::t_dist::dt_inner(x, param1, log_flag)
            }
        }
        PT => {
            if ncp != 0.0 {
                r_math::dist::nt_dist::pnt_inner_with_warnings(
                    x, param1, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::t_dist::pt_inner_with_warnings(
                    x, param1, lower_flag, log_flag, warnings,
                )
            }
        }
        QT => {
            if ncp != 0.0 {
                r_math::dist::nt_dist::qnt_inner_with_warnings(
                    x, param1, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::t_dist::qt_inner_with_warnings(
                    x, param1, lower_flag, log_flag, warnings,
                )
            }
        }
        DF => {
            if ncp != 0.0 {
                r_math::dist::nf_dist::dnf_inner_with_warnings(
                    x, param1, param2, ncp, log_flag, warnings,
                )
            } else {
                r_math::dist::f_dist::df_inner(x, param1, param2, log_flag)
            }
        }
        PF => {
            if ncp != 0.0 {
                r_math::dist::nf_dist::pnf_inner_with_warnings(
                    x, param1, param2, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::f_dist::pf_inner(x, param1, param2, lower_flag, log_flag)
            }
        }
        QF => {
            if ncp != 0.0 {
                r_math::dist::nf_dist::qnf_inner_with_warnings(
                    x, param1, param2, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::f_dist::qf_inner(x, param1, param2, lower_flag, log_flag)
            }
        }
        DCAUCHY => r_math::dist::cauchy::dcauchy_inner(x, param1, param2, log_flag),
        PCAUCHY => r_math::dist::cauchy::pcauchy_inner(x, param1, param2, lower_flag, log_flag),
        QCAUCHY => r_math::dist::cauchy::qcauchy_inner(x, param1, param2, lower_flag, log_flag),
        DCHISQ => {
            if ncp != 0.0 {
                r_math::dist::nchisq::dnchisq_inner(x, param1, ncp, log_flag)
            } else {
                r_math::dist::chisq::dchisq_inner(x, param1, log_flag)
            }
        }
        PCHISQ => {
            if ncp != 0.0 {
                r_math::dist::nchisq::pnchisq_inner_with_warnings(
                    x, param1, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::chisq::pchisq_inner(x, param1, lower_flag, log_flag)
            }
        }
        QCHISQ => {
            if ncp != 0.0 {
                r_math::dist::nchisq::qnchisq_inner_with_warnings(
                    x, param1, ncp, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::chisq::qchisq_inner(x, param1, lower_flag, log_flag)
            }
        }
        DEXP => r_math::dist::exponential::dexp_inner(x, 1.0 / param1, log_flag),
        // rate inverts to the core's scale exactly as the d-variant.
        PEXP => r_math::dist::exponential::pexp_inner(x, 1.0 / param1, lower_flag, log_flag),
        QEXP => r_math::dist::exponential::qexp_inner(x, 1.0 / param1, lower_flag, log_flag),
        // GNU's gamma wrapper hands the kernels the scale
        // directly exactly as the .Call arranges — the reciprocal
        // already evaluated once at extraction when only rate
        // arrived, an explicit scale never inverting at all.
        DGAMMA => r_math::dist::gamma::dgamma_inner(x, param1, param2, log_flag),
        PGAMMA => r_math::dist::gamma::pgamma_inner(x, param1, param2, lower_flag, log_flag),
        QGAMMA => r_math::dist::gamma::qgamma_inner(x, param1, param2, lower_flag, log_flag),
        DGEOM => r_math::dist::geometric::dgeom_inner_with_warnings(x, param1, log_flag, warnings),
        PGEOM => r_math::dist::geometric::pgeom_inner(x, param1, lower_flag, log_flag),
        QGEOM => r_math::dist::geometric::qgeom_inner(x, param1, lower_flag, log_flag),
        DNBINOM => {
            if nbinom_use_mu {
                r_math::dist::nbinom::dnbinom_mu_inner_with_warnings(
                    x, param1, param2, log_flag, warnings,
                )
            } else {
                r_math::dist::nbinom::dnbinom_inner_with_warnings(
                    x, param1, param2, log_flag, warnings,
                )
            }
        }
        PNBINOM => {
            if nbinom_use_mu {
                r_math::dist::nbinom::pnbinom_mu_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::nbinom::pnbinom_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            }
        }
        QNBINOM => {
            if nbinom_use_mu {
                r_math::dist::nbinom::qnbinom_mu_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            } else {
                r_math::dist::nbinom::qnbinom_inner_with_warnings(
                    x, param1, param2, lower_flag, log_flag, warnings,
                )
            }
        }
        DWEIBULL => r_math::dist::weibull::dweibull_inner(x, param1, param2, log_flag),
        PWEIBULL => r_math::dist::weibull::pweibull_inner(x, param1, param2, lower_flag, log_flag),
        QWEIBULL => r_math::dist::weibull::qweibull_inner(x, param1, param2, lower_flag, log_flag),
        QPOIS => r_math::dist::poisson::qpois_inner_with_warnings(
            x, param1, lower_flag, log_flag, warnings,
        ),
        QBINOM => r_math::dist::binomial::qbinom_inner_with_warnings(
            x, param1, param2, lower_flag, log_flag, warnings,
        ),
        DUNIF => r_math::dist::uniform::dunif_inner(x, param1, param2, log_flag),
        PUNIF => r_math::dist::uniform::punif_inner(x, param1, param2, lower_flag, log_flag),
        QUNIF => r_math::dist::uniform::qunif_inner(x, param1, param2, lower_flag, log_flag),
        _ => unreachable!(),
    }
}

/// besselJ(x, nu) — GNU's vector-recycled wrapper exactly: inputs recycle
/// against the longer extent, incoming NA/NaN propagating silently, empty
/// input answering empty. Domain failures surface through the mathlib
/// queue per element with the produced-NaN aggregate emitted once after.
pub fn bessel_j_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::J)
}

#[derive(Clone, Copy)]
enum BesselKind {
    I,
    K,
    J,
    Y,
}

/// Shared GNU math2b/math3 vector helper for the four Bessel primitives.
/// x and nu recycle pairwise, incoming NA/NaN propagates silently, and a
/// domain-produced NaN queues GNU's one aggregate warning after the scalar
/// mathlib warnings exactly as bessel_j_primitive arranges.
fn bessel_vector_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    kind: BesselKind,
) -> EvalResult {
    let names: &[&str] = match kind {
        BesselKind::I | BesselKind::K => &["x", "nu", "expo"],
        BesselKind::J | BesselKind::Y => &["x", "nu"],
    };
    let bound = bind_formals(heap, interner, args, caller_env, names)?;
    let vec_of = |heap: &mut Heap, v: Option<&ValueId>| -> Result<Vec<f64>, RSignal> {
        match v {
            Some(id) => {
                let id = r_core::prim::materialize_operand(heap, *id)?;
                Ok(match heap.object(id) {
                    Some(RObject::Real(vals)) => vals.clone(),
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
                        .iter()
                        .map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 })
                        .collect(),
                    _ => Vec::new(),
                })
            }
            None => Ok(Vec::new()),
        }
    };
    let xs = vec_of(heap, bound[0].as_ref())?;
    let nus = vec_of(heap, bound[1].as_ref())?;
    if xs.is_empty() || nus.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let expo = match kind {
        BesselKind::I | BesselKind::K => vec_of(heap, bound[2].as_ref())?
            .first()
            .copied()
            .unwrap_or(1.0),
        BesselKind::J | BesselKind::Y => 1.0,
    };
    let n = xs.len().max(nus.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = xs[i % xs.len()];
        let nu = nus[i % nus.len()];
        if x.is_nan() || nu.is_nan() {
            out.push(f64::NAN);
            continue;
        }
        out.push(match kind {
            BesselKind::I => r_math::special::bessel_i::bessel_i_with_warnings(
                x,
                nu,
                expo,
                &mut heap.math.warnings,
            ),
            BesselKind::K => r_math::special::bessel_k::bessel_k_with_warnings(
                x,
                nu,
                expo,
                &mut heap.math.warnings,
            ),
            BesselKind::J => {
                // GNU math2B routes every R-level besselJ through the
                // workspace variant exactly — the order-cap warning
                // carrying its `> 1e7;` clause.
                let nb = if nu.is_finite() {
                    // GNU math2B sizes the workspace off the absolute
                    // order exactly — negative orders recurring into
                    // their positive reflection inside the workspace.
                    (nu.abs().min(1e7) as usize) + 1
                } else {
                    1
                };
                let mut work = vec![0.0; nb];
                r_math::special::bessel_j::bessel_j_ex_with_warnings(
                    x,
                    nu,
                    &mut work,
                    &mut heap.math.warnings,
                )
            }
            BesselKind::Y => {
                r_math::special::bessel_y::bessel_y_with_warnings(x, nu, &mut heap.math.warnings)
            }
        });
    }
    let produced = out
        .iter()
        .enumerate()
        .any(|(i, v)| v.is_nan() && !xs[i % xs.len()].is_nan() && !nus[i % nus.len()].is_nan());
    if produced {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub fn bessel_i_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::I)
}

pub fn bessel_k_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::K)
}

pub fn bessel_y_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::Y)
}

/// ptukey(q, nmeans, df, nranges) — the studentized range CDF; the core
/// takes nranges ahead of nmeans, inverted at this boundary.
pub fn ptukey_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["q", "nmeans", "df", "nranges", "lower.tail", "log.p"],
    )?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("ptukey requires input"))?;
    let xs = numeric_vector(heap, x);
    let nmeans = positional
        .get(1)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let df = positional
        .get(2)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let nranges = positional
        .get(3)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(1.0);
    let present = |v: &ValueId| {
        if *v == ValueId::NIL {
            None
        } else {
            logical_or_na(heap, *v)
        }
    };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| {
            r_math::dist::tukey::ptukey_inner_with_warnings(
                v,
                nranges,
                nmeans,
                df,
                lower,
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}
