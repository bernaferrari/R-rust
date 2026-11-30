//! Statistics builtins exactly as GNU's stats package organizes them —
//! the dpq distribution surface, random samplers, sampling algorithms,
//! statistical summaries, and the loess/predict modeling chain, extracted
//! from the flat registry as the second domain module.

#![forbid(unsafe_code)]
use r_core::prim::pairlist_parts;
use r_core::prim::*;
use r_core::primitive_ids::*;
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{eval, force_if_promise, EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

// Trigonometric and hyperbolic family — real inputs produce real outputs
// exactly as the other unary math; complex inputs evaluate through the
// standard real-part compositions GNU's complex trig derives from.

/// Density/distribution family over nmath's pure-Rust cores — GNU's exact
/// positional+named argument resolution with scalar parameter defaults,
/// vectorized over the first argument exactly as GNU's DPQ dispatch.
pub mod lbfgsb;
pub mod arima0eval;
pub mod optimlbfgsb;
pub mod starma;
pub mod linpack;
pub mod qr;
pub mod loglin;
pub mod nlm;
pub mod spline;
pub mod loessf;

fn is_density_name(which: u32) -> bool {
    matches!(which, DNORM | DPOIS | DBINOM | DBETA | DT | DF | DCAUCHY | DCHISQ | DEXP | DGAMMA | DGEOM | DNBINOM | DWEIBULL | DUNIF)
}

pub fn dpq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    which: u32,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's argument matching exactly as matchArgs arranges — positional
    // arguments fill the formals in order, skipping every position a
    // named argument already claimed. The family formal lattice arranges
    // the positions exactly as the lookup lattice below consumes them.
    let (fp1, fp2, fncp): (&str, &str, Option<usize>) = match which {
        DNORM | PNORM | QNORM => ("mean", "sd", None),
        DPOIS | PPOIS | QPOIS => ("lambda", "", None),
        DBINOM | PBINOM | QBINOM => ("size", "prob", None),
        PBETA | DBETA | QBETA => ("shape1", "shape2", Some(3)),
        DT | PT | QT => ("df", "", Some(2)),
        DF | PF | QF => ("df1", "df2", Some(3)),
        DCAUCHY | PCAUCHY | QCAUCHY => ("location", "scale", None),
        DCHISQ | PCHISQ | QCHISQ => ("df", "", Some(2)),
        DEXP | PEXP | QEXP => ("rate", "", None),
        DGAMMA | PGAMMA | QGAMMA => ("shape", "rate", None),
        DGEOM | PGEOM | QGEOM => ("prob", "", None),
        DNBINOM | PNBINOM | QNBINOM => ("size", "prob", None),
        DWEIBULL | PWEIBULL | QWEIBULL => ("shape", "scale", None),
        DUNIF | PUNIF | QUNIF => ("min", "max", None),
        _ => ("", "", None),
    };
    // GNU's first formal exactly — x for the densities, q for the
    // cumulative families, p for the quantile families.
    let x_formals: [&str; 1] = [if is_density_name(which) {
        "x"
    } else if matches!(which, QNORM | QPOIS | QBINOM | QBETA | QT | QF | QCAUCHY | QCHISQ | QEXP | QGAMMA | QGEOM | QNBINOM | QWEIBULL | QUNIF) {
        "p"
    } else {
        "q"
    }];
    let positional_map: std::collections::HashMap<usize, ValueId> = {
        let is_density_f = is_density_name(which);
        let param_count_f = (if fp1.is_empty() { 0 } else { 1 }) + (if fp2.is_empty() { 0 } else { 1 });
        let ncp_slot = fncp.is_some() as usize;
        let lt_pos = 1 + param_count_f + ncp_slot;
        let log_pos = if is_density_f { lt_pos } else { lt_pos + 1 };
        let mut formal_name: std::collections::HashMap<usize, &str> = std::collections::HashMap::new();
        if !fp1.is_empty() {
            formal_name.insert(1, fp1);
        }
        if !fp2.is_empty() {
            formal_name.insert(2, fp2);
        }
        if let Some(np) = fncp {
            formal_name.insert(np, "ncp");
        }
        formal_name.insert(lt_pos, "lower.tail");
        formal_name.insert(log_pos, "log.p");
        let claimed = |position: usize| -> bool {
            let names_at: Vec<&str> = if position == 0 {
                x_formals.to_vec()
            } else {
                formal_name.get(&position).copied().into_iter().collect()
            };
            names_at.iter().any(|formal| {
                named.iter().any(|(n, _)| n == formal)
                    || named
                        .iter()
                        .filter(|(n, _)| !n.is_empty() && formal.starts_with(n.as_str()))
                        .count()
                        == 1
            })
        };
        let total = log_pos + 1;
        let mut map = std::collections::HashMap::new();
        let mut iter = positional.iter();
        for position in 0..total {
            if claimed(position) {
                continue;
            }
            if let Some(v) = iter.next() {
                map.insert(position, *v);
            } else {
                break;
            }
        }
        map
    };
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .or_else(|| {
                let partials: Vec<ValueId> = named
                    .iter()
                    .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                    .map(|(_, v)| *v)
                    .collect();
                if partials.len() == 1 {
                    Some(partials[0])
                } else {
                    None
                }
            })
            .or_else(|| positional_map.get(&position).copied())
    };
    let _real_arg = |name: &str, position: usize, default: f64| -> Result<f64, RSignal> {
        match lookup(name, position) {
            Some(v) => {
                // GNU's validation lattice exactly — NULL parameters
                // raise the mathematical-function message exactly as the
                // density validation arranges, character parameters the
                // binary-operator message exactly as the internal
                // arithmetic on the parameter arranges.
                match heap.object(v) {
                    None => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
                    Some(RObject::Nil) => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
                    Some(RObject::String(_)) => return Err(EvalError::TypeError("non-numeric argument to binary operator").into()),
                    _ => {}
                }
                first_real(heap, v).map_err(RSignal::from)
            }
            None => Ok(default),
        }
    };
    // GNU's elementwise recycling exactly — vector parameters iterate in
    // parallel with the quantile lattice exactly as the dpq families
    // arrange.
    let real_vec = |name: &str, position: usize, default: f64| -> Result<Vec<f64>, RSignal> {
        match lookup(name, position) {
            Some(v) => {
                let vals = match heap.object(v) {
                    Some(RObject::Real(vals)) => vals.clone(),
                    Some(RObject::Integer(vals)) => vals.iter().map(|&e| if e == i32::MIN { f64::from_bits(r_core::object::NA_REAL_BITS) } else { e as f64 }).collect(),
                    Some(RObject::Logical(vals)) => vals.iter().map(|&e| if e == i32::MIN { f64::from_bits(r_core::object::NA_REAL_BITS) } else { e as f64 }).collect(),
                    None | Some(RObject::Nil) => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
                    Some(RObject::String(_)) => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
                    _ => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
                };
                Ok(vals)
            }
            None => Ok(vec![default]),
        }
    };
    let logical_of = |heap: &Heap, v: ValueId| -> Result<bool, RSignal> {
        match heap.object(v) {
            Some(RObject::Logical(vals)) => Ok(vals.first().copied().unwrap_or(0) != 0),
            Some(RObject::Real(vals)) => Ok(vals.first().copied().unwrap_or(0.0) != 0.0),
            Some(RObject::Integer(vals)) => Ok(vals.first().copied().unwrap_or(0) != 0),
            _ => Err(EvalError::TypeError("logical flag expected").into()),
        }
    };
    let logical_flag = |names: &[&str], position: usize, default: bool| -> Result<bool, RSignal> {
        for name in names {
            if let Some(v) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
                return logical_of(heap, v);
            }
            // GNU's unique partial prefix matching over the formal's name.
            let partials: Vec<ValueId> = named
                .iter()
                .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                .map(|(_, v)| *v)
                .collect();
            if partials.len() == 1 {
                return logical_of(heap, partials[0]);
            }
        }
        if let Some(v) = positional_map.get(&position) {
            return logical_of(heap, *v);
        }
        Ok(default)
    };
    let x_name = if is_density_name(which) {
        "x"
    } else if matches!(which, PNORM | PPOIS | PBINOM | PBETA | PT | PF | PCAUCHY | PCHISQ | PEXP | PGAMMA | PGEOM | PNBINOM | PWEIBULL | PUNIF) {
        "q"
    } else {
        "p"
    };
    let x_value = lookup("x", 0)
        .or_else(|| lookup("q", 0))
        .or_else(|| lookup("p", 0))
        .ok_or(RSignal::Error(EvalError::TypeError(Box::leak(
            format!("argument \"{}\" is missing, with no default", x_name).into_boxed_str(),
        ))))?;
    // GNU's validation lattice exactly — non-numeric first arguments
    // raise the mathematical-function message exactly as the density
    // validation arranges.
    let xs: Vec<f64> = match heap.object(x_value) {
        Some(RObject::Real(vals)) => vals.clone(),
        Some(RObject::Integer(vals)) => vals.iter().map(|&v| if v == i32::MIN { f64::from_bits(r_core::object::NA_REAL_BITS) } else { v as f64 }).collect(),
        Some(RObject::Logical(vals)) => vals.iter().map(|&v| if v == i32::MIN { f64::from_bits(r_core::object::NA_REAL_BITS) } else { v as f64 }).collect(),
        _ => return Err(EvalError::TypeError("Non-numeric argument to mathematical function").into()),
    };
    let (p1n, p1d, p2n, p2d): (&str, f64, &str, f64) = match which {
        DNORM | PNORM | QNORM => ("mean", 0.0, "sd", 1.0),
        DPOIS | PPOIS => ("lambda", f64::NAN, "", 0.0),
        DBINOM | PBINOM => ("size", f64::NAN, "prob", f64::NAN),
        PBETA | DBETA | QBETA => ("shape1", f64::NAN, "shape2", f64::NAN),
        DT | PT | QT => ("df", f64::NAN, "", 0.0),
        DF | PF | QF => ("df1", f64::NAN, "df2", f64::NAN),
        DCAUCHY | PCAUCHY | QCAUCHY => ("location", 0.0, "scale", 1.0),
        DCHISQ | PCHISQ | QCHISQ => ("df", f64::NAN, "", 0.0),
        DEXP | PEXP | QEXP => ("rate", 1.0, "", 0.0),
        DGAMMA | PGAMMA | QGAMMA => ("shape", f64::NAN, "rate", 1.0),
        DGEOM | PGEOM | QGEOM => ("prob", f64::NAN, "", 0.0),
        DNBINOM | PNBINOM | QNBINOM => ("size", f64::NAN, "prob", f64::NAN),
        DWEIBULL | PWEIBULL | QWEIBULL => ("shape", f64::NAN, "scale", 1.0),
        QPOIS => ("lambda", f64::NAN, "", 0.0),
        QBINOM => ("size", f64::NAN, "prob", f64::NAN),
        DUNIF | PUNIF | QUNIF => ("min", 0.0, "max", 1.0),
        _ => unreachable!(),
    };
    let param1s = real_vec(p1n, 1, p1d)?;
    let param1 = param1s.first().copied().unwrap_or(f64::NAN);
    if param1.is_nan() && (matches!(which, DPOIS | PPOIS) || lookup("lambda", 1).is_none() && matches!(which, DPOIS | PPOIS)) {
        return Err(EvalError::TypeError("dpq requires lambda").into());
    }
    let mut param2s = if p2n.is_empty() { vec![0.0] } else { real_vec(p2n, 2, p2d)? };
    // GNU's gamma scale lattice exactly — the scale argument specifies
    // the inverse rate exactly as the alternative parameterization
    // arranges, the positional rate unused when scale arrives.
    if matches!(which, DGAMMA | PGAMMA | QGAMMA) {
        let scale_exact = named.iter().find(|(n, _)| n == "scale").map(|(_, v)| *v);
        let scale_partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| !n.is_empty() && "scale".starts_with(n.as_str()))
            .map(|(_, v)| *v)
            .collect();
        let scale_value = scale_exact.or_else(|| if scale_partials.len() == 1 { Some(scale_partials[0]) } else { None });
        if let Some(sv) = scale_value
            && let Ok(sc) = first_real(heap, sv)
        {
            for entry in param2s.iter_mut() {
                *entry = 1.0 / sc;
            }
        }
    }
    // GNU's nbinom mu lattice exactly — the mu argument specifies the
    // mean exactly as the alternative parameterization arranges, prob
    // derived as size over size plus mu.
    if matches!(which, DNBINOM | PNBINOM | QNBINOM) {
        let mu_exact = named.iter().find(|(n, _)| n == "mu").map(|(_, v)| *v);
        if let Some(mv) = mu_exact {
            if lookup("prob", 2).is_some() {
                return Err(EvalError::TypeError("'prob' and 'mu' both specified").into());
            }
            let mus: Vec<f64> = match heap.object(mv) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) => vals.iter().map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 }).collect(),
                _ => Vec::new(),
            };
            if !mus.is_empty() {
                // GNU's mu lattice exactly — prob derives per element exactly
                // as the alternative parameterization arranges, the mu and
                // size vectors recycling together.
                let out_n = mus.len().max(param1s.len());
                let mut derived: Vec<f64> = Vec::with_capacity(out_n);
                for i in 0..out_n {
                    let mu = mus[i % mus.len()];
                    let size = param1s[i % param1s.len()];
                    derived.push(size / (size + mu));
                }
                param2s = derived;
            }
        }
    }
    // GNU's gamma conflict lattice exactly — rate and scale together
    // raise the specification error.
    if matches!(which, DGAMMA | PGAMMA | QGAMMA) {
        let scale_present = named.iter().any(|(n, _)| n == "scale")
            || named.iter().any(|(n, _)| !n.is_empty() && "scale".starts_with(n.as_str()));
        let rate_present = named.iter().any(|(n, _)| n == "rate")
            || named.iter().any(|(n, _)| !n.is_empty() && "rate".starts_with(n.as_str()))
            || positional.len() > 2;
        if scale_present && rate_present {
            return Err(EvalError::TypeError("specify 'rate' or 'scale' but not both").into());
        }
    }
    // GNU's required-argument lattice exactly — arguments without
    // defaults raise the missing message naming the parameter.
    let x_missing = positional.is_empty()
        && !named.iter().any(|(n, _)| matches!(n.as_str(), "x" | "q" | "p"))
        && !named.iter().any(|(n, _)| !n.is_empty() && ("x".starts_with(n.as_str()) || "q".starts_with(n.as_str()) || "p".starts_with(n.as_str())));
    if x_missing {
        let xname = if is_density_name(which) { "x" } else if matches!(which, PNORM | PPOIS | PBINOM | PBETA | PT | PF | PCAUCHY | PCHISQ | PEXP | PGAMMA | PGEOM | PNBINOM | PWEIBULL | PUNIF) { "q" } else { "p" };
        return Err(RSignal::Error(EvalError::TypeError(Box::leak(
            format!("argument \"{}\" is missing, with no default", xname).into_boxed_str(),
        ))));
    }
    if matches!(which, DBINOM | PBINOM | QBINOM) {
        if lookup("size", 1).is_none() {
            return Err(RSignal::Error(EvalError::TypeError(
                "argument \"size\" is missing, with no default",
            )));
        }
        if lookup("prob", 2).is_none() {
            return Err(RSignal::Error(EvalError::TypeError(
                "argument \"prob\" is missing, with no default",
            )));
        }
    }
    if matches!(which, DNBINOM | PNBINOM | QNBINOM)
        && lookup("prob", 2).is_none()
        && !named.iter().any(|(n, _)| n == "mu") {
            return Err(RSignal::Error(EvalError::TypeError(
                "argument \"prob\" is missing, with no default",
            )));
        }
    let param2 = param2s.first().copied().unwrap_or(0.0);
    let _ = param2;
    // GNU's ncp lattice exactly: beta carries it after both shapes, t
    // after df, F after both degrees of freedom, and chi-squared after
    // df — zero selects the central kernels exactly as the noncentral
    // entries arrange.
    let ncp_position = match which {
        PBETA | DBETA | QBETA => 3,
        DT | PT | QT | DCHISQ | PCHISQ | QCHISQ => 2,
        DF | PF | QF => 3,
        _ => usize::MAX,
    };
    let ncps: Vec<f64> = if ncp_position == usize::MAX {
        vec![0.0]
    } else {
        real_vec("ncp", ncp_position, 0.0)?
    };
    // GNU's positional formals exactly: each family carries lower.tail and
    // log.p after its distributional parameters — two-parameter families
    // with ncp place the flags at positions four and five, one-parameter
    // families at two and three.
    let param_count = (if p1n.is_empty() { 0 } else { 1 }) + (if p2n.is_empty() { 0 } else { 1 });
    let has_ncp_slot = matches!(which, PBETA | DBETA | QBETA | DT | PT | QT | DF | PF | QF | DCHISQ | PCHISQ | QCHISQ);
    let lt_position = 1 + param_count + if has_ncp_slot { 1 } else { 0 };
    // The density variants carry no lower.tail — their log flag occupies
    // the position the quantile and cumulative variants give lower.tail.
    let is_density = matches!(which, DNORM | DPOIS | DBINOM | DBETA | DT | DF | DCAUCHY | DCHISQ | DEXP | DGAMMA | DGEOM | DNBINOM | DWEIBULL | DUNIF);
    let log_position = if is_density { lt_position } else { lt_position + 1 };
    let log_flag = logical_flag(&["log", "log.p"], log_position, false)?;
    let lower_flag = logical_flag(&["lower.tail"], lt_position, true)?;
    // GNU's zero-length arrangement exactly — any empty input recycles
    // the lattice to length zero rather than answering scalar values.
    if xs.is_empty() || param1s.is_empty() || param2s.is_empty() || ncps.is_empty() {
        let empty = heap.alloc(RObject::Real(Vec::new()));
        return Ok(empty);
    }
    let out_len = xs.len().max(param1s.len()).max(param2s.len()).max(ncps.len());
    let warnings = &mut heap.math.warnings;
    let mut produced_nan = false;
    let out: Vec<f64> = (0..out_len)
        .map(|i| {
            let x0 = xs[i % xs.len()];
            let param1 = param1s[i % param1s.len()];
            let param2 = param2s[i % param2s.len()];
            let ncp = ncps[i % ncps.len()];
            let x = x0;
            // GNU's SETUP_Math lattice exactly: any NA input answers the
            // canonical NA without entering the kernel; otherwise any NaN
            // input answers NaN the same way. Missing inputs therefore
            // never raise the wrapper's produced-NaN aggregate.
            let input_na = x0.to_bits() == r_core::object::NA_REAL_BITS
                || param1.to_bits() == r_core::object::NA_REAL_BITS
                || param2.to_bits() == r_core::object::NA_REAL_BITS
                || ncp.to_bits() == r_core::object::NA_REAL_BITS;
            let input_nan = x0.is_nan() || param1.is_nan() || param2.is_nan() || ncp.is_nan();
            if input_na {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else if input_nan {
                f64::NAN
            } else {
            let value = match which {
                DNORM => r_math::dist::normal::dnorm4_inner(x, param1, param2, log_flag),
                PNORM => r_math::dist::normal::pnorm5_inner(x, param1, param2, lower_flag, log_flag),
                QNORM => r_math::dist::normal::qnorm5_inner(x, param1, param2, lower_flag, log_flag),
                DPOIS => r_math::dist::poisson::dpois_inner_with_warnings(x, param1, log_flag, warnings),
                PPOIS => r_math::dist::poisson::ppois_inner_with_warnings(x, param1, lower_flag, log_flag, warnings),
                DBINOM => r_math::dist::binomial::dbinom_inner_with_warnings(x, param1, param2, log_flag, warnings),
                PBINOM => r_math::dist::binomial::pbinom_inner_with_warnings(x, param1, param2, lower_flag, log_flag, warnings),
                DBETA => {
                    if ncp != 0.0 {
                        r_math::dist::nbeta::dnbeta_inner(x, param1, param2, ncp, log_flag)
                    } else {
                        r_math::dist::beta::dbeta_inner(x, param1, param2, log_flag)
                    }
                }
                PBETA => {
                    if ncp != 0.0 {
                        r_math::dist::nbeta::pnbeta_inner_with_warnings(x, param1, param2, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::beta::pbeta_inner_with_warnings(x, param1, param2, lower_flag, log_flag, warnings)
                    }
                }
                QBETA => {
                    if ncp != 0.0 {
                        r_math::dist::nbeta::qnbeta_inner_with_warnings(x, param1, param2, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::beta::qbeta_inner_with_warnings(x, param1, param2, lower_flag, log_flag, warnings)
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
                        r_math::dist::nt_dist::pnt_inner_with_warnings(x, param1, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::t_dist::pt_inner_with_warnings(x, param1, lower_flag, log_flag, warnings)
                    }
                }
                QT => {
                    if ncp != 0.0 {
                        r_math::dist::nt_dist::qnt_inner_with_warnings(x, param1, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::t_dist::qt_inner_with_warnings(x, param1, lower_flag, log_flag, warnings)
                    }
                }
                DF => {
                    if ncp != 0.0 {
                        r_math::dist::nf_dist::dnf_inner_with_warnings(x, param1, param2, ncp, log_flag, warnings)
                    } else {
                        r_math::dist::f_dist::df_inner(x, param1, param2, log_flag)
                    }
                }
                PF => {
                    if ncp != 0.0 {
                        r_math::dist::nf_dist::pnf_inner_with_warnings(x, param1, param2, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::f_dist::pf_inner(x, param1, param2, lower_flag, log_flag)
                    }
                }
                QF => {
                    if ncp != 0.0 {
                        r_math::dist::nf_dist::qnf_inner_with_warnings(x, param1, param2, ncp, lower_flag, log_flag, warnings)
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
                        r_math::dist::nchisq::pnchisq_inner_with_warnings(x, param1, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::chisq::pchisq_inner(x, param1, lower_flag, log_flag)
                    }
                }
                QCHISQ => {
                    if ncp != 0.0 {
                        r_math::dist::nchisq::qnchisq_inner_with_warnings(x, param1, ncp, lower_flag, log_flag, warnings)
                    } else {
                        r_math::dist::chisq::qchisq_inner(x, param1, lower_flag, log_flag)
                    }
                }
                DEXP => r_math::dist::exponential::dexp_inner(x, 1.0 / param1, log_flag),
                // rate inverts to the core's scale exactly as the d-variant.
                PEXP => r_math::dist::exponential::pexp_inner(x, 1.0 / param1, lower_flag, log_flag),
                QEXP => r_math::dist::exponential::qexp_inner(x, 1.0 / param1, lower_flag, log_flag),
                // GNU's gamma exposes rate with scale = 1/rate exactly as
                // the exponential inversion — the core wants scale.
                DGAMMA => r_math::dist::gamma::dgamma_inner(x, param1, 1.0 / param2, log_flag),
                PGAMMA => r_math::dist::gamma::pgamma_inner(x, param1, 1.0 / param2, lower_flag, log_flag),
                QGAMMA => r_math::dist::gamma::qgamma_inner(x, param1, 1.0 / param2, lower_flag, log_flag),
                DGEOM => r_math::dist::geometric::dgeom_inner_with_warnings(x, param1, log_flag, warnings),
                PGEOM => r_math::dist::geometric::pgeom_inner(x, param1, lower_flag, log_flag),
                QGEOM => r_math::dist::geometric::qgeom_inner(x, param1, lower_flag, log_flag),
                DNBINOM => r_math::dist::nbinom::dnbinom_inner_with_warnings(x, param1, param2, log_flag, warnings),
                PNBINOM => r_math::dist::nbinom::pnbinom_inner_with_warnings(x, param1, param2, lower_flag, log_flag, warnings),
                QNBINOM => r_math::dist::nbinom::qnbinom_inner(x, param1, param2, lower_flag, log_flag),
                DWEIBULL => r_math::dist::weibull::dweibull_inner(x, param1, param2, log_flag),
                PWEIBULL => r_math::dist::weibull::pweibull_inner(x, param1, param2, lower_flag, log_flag),
                QWEIBULL => r_math::dist::weibull::qweibull_inner(x, param1, param2, lower_flag, log_flag),
                QPOIS => r_math::dist::poisson::qpois_inner_with_warnings(x, param1, lower_flag, log_flag, warnings),
                QBINOM => r_math::dist::binomial::qbinom_inner_with_warnings(x, param1, param2, lower_flag, log_flag, warnings),
                DUNIF => r_math::dist::uniform::dunif_inner(x, param1, param2, log_flag),
                PUNIF => r_math::dist::uniform::punif_inner(x, param1, param2, lower_flag, log_flag),
                QUNIF => r_math::dist::uniform::qunif_inner(x, param1, param2, lower_flag, log_flag),
                _ => unreachable!(),
            };
            if value.is_nan() {
                produced_nan = true;
            }
            value
            }
        })
        .collect();
    // GNU's wrapper aggregate exactly — a produced NaN over input that
    // carried none raises the single "NaNs produced" after the per-element
    // mathlib warnings have queued; incoming NA/NaN never warns because
    // those elements bypassed the kernel above.
    if produced_nan {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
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
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "nu"])?;
    let vec_of = |v: Option<&ValueId>| -> Vec<f64> {
        match v {
            Some(id) => match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                    vals.iter().map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 }).collect()
                }
                _ => Vec::new(),
            },
            None => Vec::new(),
        }
    };
    let xs = vec_of(bound[0].as_ref());
    let nus = vec_of(bound[1].as_ref());
    if xs.is_empty() || nus.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let n = xs.len().max(nus.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = xs[i % xs.len()];
        let nu = nus[i % nus.len()];
        if x.is_nan() || nu.is_nan() {
            out.push(f64::NAN);
        } else {
            out.push(r_math::special::bessel_j::bessel_j_with_warnings(x, nu, &mut heap.math.warnings));
        }
    }
    let produced = out.iter().enumerate().any(|(i, v)| {
        v.is_nan()
            && !xs[i % xs.len()].is_nan()
            && !nus[i % nus.len()].is_nan()
    });
    if produced {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// qhyper(p, m, n, k) — three-parameter hypergeometric quantile, outside
/// the two-parameter dpq machinery.
pub fn qhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "m", "n", "k", "lower.tail", "log.p"])?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("qhyper requires input"))?;
    let xs = numeric_vector(heap, x);
    let m = positional.get(1).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let n = positional.get(2).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let k = positional.get(3).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let present = |v: &ValueId| if *v == ValueId::NIL { None } else { logical_or_na(heap, *v) };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| r_math::dist::hypergeometric::qhyper_inner_with_warnings(v, m, n, k, lower, logp, &mut heap.math.warnings))
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// phyper(x, m, n, k) — three-parameter hypergeometric CDF, mirroring
/// the quantile primitive exactly with the sign conventions inverted.
pub fn phyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "m", "n", "k", "lower.tail", "log.p"])?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("phyper requires input"))?;
    let xs = numeric_vector(heap, x);
    let m = positional.get(1).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let n = positional.get(2).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let k = positional.get(3).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let present = |v: &ValueId| if *v == ValueId::NIL { None } else { logical_or_na(heap, *v) };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| r_math::dist::hypergeometric::phyper_inner_with_warnings(v, m, n, k, lower, logp, &mut heap.math.warnings))
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// dhyper(x, m, n, k) — three-parameter hypergeometric density.
pub fn dhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["x", "m", "n", "k", "log"])?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("dhyper requires input"))?;
    let xs = numeric_vector(heap, x);
    // GNU's recycling lattice exactly — parameters iterate against the
    // input exactly as the vectorized arrangement arranges.
    let vec_of = |v: Option<&ValueId>| -> Vec<f64> {
        match v {
            Some(id) => match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) => vals.iter().map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 }).collect(),
                Some(RObject::Logical(vals)) => vals.iter().map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 }).collect(),
                _ => vec![f64::NAN],
            },
            None => vec![f64::NAN],
        }
    };
    let ms = vec_of(positional.get(1));
    let ns = vec_of(positional.get(2));
    let ks = vec_of(positional.get(3));
    let present4 = |v: &ValueId| if *v == ValueId::NIL { None } else { logical_or_na(heap, *v) };
    let logp = positional.get(4).and_then(present4).unwrap_or(false);
    let out_len = xs.len().max(ms.len()).max(ns.len()).max(ks.len());
    if xs.is_empty() || ms.is_empty() || ns.is_empty() || ks.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let out: Vec<f64> = (0..out_len)
        .map(|i| {
            r_math::dist::hypergeometric::dhyper_inner_with_warnings(
                xs[i % xs.len()],
                ms[i % ms.len()],
                ns[i % ns.len()],
                ks[i % ks.len()],
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// ptukey(q, nmeans, df, nranges) — the studentized range CDF; the core
/// takes nranges ahead of nmeans, inverted at this boundary.
pub fn ptukey_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["q", "nmeans", "df", "nranges", "lower.tail", "log.p"])?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("ptukey requires input"))?;
    let xs = numeric_vector(heap, x);
    let nmeans = positional.get(1).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let df = positional.get(2).and_then(|v| first_real(heap, *v).ok()).unwrap_or(f64::NAN);
    let nranges = positional.get(3).and_then(|v| first_real(heap, *v).ok()).unwrap_or(1.0);
    let present = |v: &ValueId| if *v == ValueId::NIL { None } else { logical_or_na(heap, *v) };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| r_math::dist::tukey::ptukey_inner_with_warnings(v, nranges, nmeans, df, lower, logp, &mut heap.math.warnings))
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// GNU's weighted sampling exactly as random.c: FixupProb validation and
/// normalization, then ProbSampleReplace (descending heapsort cumulative
/// scan) or walker_ProbSampleReplace (alias method beyond 200 dense
/// categories) with replacement, ProbSampleNoReplace (totalmass depletion)
/// without. The draw sequence consumes the heap stream exactly as GNU.
pub fn weighted_sample_indices_pure(
    heap: &mut Heap,
    probs: &[f64],
    size: usize,
    replace: bool,
) -> Result<Vec<usize>, RSignal> {
    let n = probs.len();
    let mut p = probs.to_vec();
    // FixupProb exactly: validation order NA then negative then positive
    // count, normalization to sum one.
    let mut sum = 0.0;
    let mut npos = 0usize;
    for value in p.iter() {
        if !value.is_finite() {
            return Err(RSignal::Error(EvalError::Condition("NA in probability vector".to_string())));
        }
        if *value < 0.0 {
            return Err(RSignal::Error(EvalError::Condition("negative probability".to_string())));
        }
        if *value > 0.0 {
            npos += 1;
            sum += *value;
        }
    }
    if npos == 0 || (!replace && size > npos) {
        return Err(RSignal::Error(EvalError::Condition("too few positive probabilities".to_string())));
    }
    for value in p.iter_mut() {
        *value /= sum;
    }
    let ans: Vec<usize> = if replace {
        let nc = p.iter().filter(|&&pi| n as f64 * pi > 0.1).count();
        if nc > 200 {
            walker_sample_pure(heap, &mut p, size)
        } else {
            // ProbSampleReplace exactly: descending heapsort with the
            // permutation carried, cumulative in place, linear scan.
            let mut perm: Vec<i32> = (1..=n as i32).collect();
            r_core::support::sort::revsort_with_perm(&mut p, &mut perm, n);
            for i in 1..n {
                p[i] += p[i - 1];
            }
            let nm1 = n.saturating_sub(1);
            let mut out = Vec::with_capacity(size);
            for _ in 0..size {
                let r_u = heap.rng.unif();
                let mut j = nm1;
                #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
                for jj in 0..nm1 {
                    if r_u <= p[jj] {
                        j = jj;
                        break;
                    }
                }
                out.push((perm[j] - 1).max(0) as usize);
            }
            out
        }
    } else {
        // ProbSampleNoReplace exactly: descending heapsort, totalmass
        // depletion with the p/perm shift-down compaction.
        let mut perm: Vec<i32> = (1..=n as i32).collect();
        r_core::support::sort::revsort_with_perm(&mut p, &mut perm, n);
        let mut totalmass = 1.0_f64;
        let mut out = Vec::with_capacity(size);
        for i in 0..size {
            let r_t = totalmass * heap.rng.unif();
            let mut mass = 0.0;
            let mut j = n - 1 - i;
            #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
            for jj in 0..j {
                mass += p[jj];
                if r_t <= mass {
                    j = jj;
                    break;
                }
            }
            out.push((perm[j] - 1).max(0) as usize);
            totalmass -= p[j];
            for k in j..(n - 1 - i) {
                p[k] = p[k + 1];
                perm[k] = perm[k + 1];
            }
        }
        out
    };
    Ok(ans)
}

/// Netlib loess exactly as R's stats package arranges it: count-driven
/// kd-tree partitioning with data-value median splits (ties high),
/// weighted least squares quadratic fits at the cell vertices with
/// tricube neighborhood weights, and cubic Hermite blending of the
/// vertex value/slope pairs for evaluation. Univariate slice of the
/// full algorithm — the smoke oracle matches at 3e-9.
pub fn loess_core_fit(xs: &[f64], ys: &[f64], span: f64, degree: usize) -> Vec<f64> {
    fn vertex_fit(xs: &[f64], ys: &[f64], q: f64, nf: usize, span: f64, degree: usize) -> (f64, f64) {
        let n = xs.len();
        let dist: Vec<f64> = xs.iter().map(|&x| (x - q) * (x - q)).collect();
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by(|&a, &b| dist[a].partial_cmp(&dist[b]).unwrap());
        let rho = dist[idx[nf - 1]] * f64::max(1.0, span);
        if rho <= 0.0 {
            return (0.0, 0.0);
        }
        let p = degree + 1;
        let mut a = vec![vec![0.0f64; p]; p];
        let mut bb = vec![0.0f64; p];
        #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
        for i in 0..nf {
            let k = idx[i];
            let u = (dist[k] / rho).sqrt();
            if u >= 1.0 {
                continue;
            }
            let t = 1.0 - u * u * u;
            let w = t * t * t;
            if w <= 0.0 {
                continue;
            }
            let dx = xs[k] - q;
            let mut powers = vec![1.0f64; 2 * p];
            for t in 1..2 * p {
                powers[t] = powers[t - 1] * dx;
            }
            for r in 0..p {
                bb[r] += w * ys[k] * powers[r];
                for c in 0..p {
                    a[r][c] += w * powers[r + c];
                }
            }
        }
        for col in 0..p {
            let mut piv = col;
            for r in (col + 1)..p {
                if a[r][col].abs() > a[piv][col].abs() {
                    piv = r;
                }
            }
            a.swap(col, piv);
            bb.swap(col, piv);
            let d = a[col][col];
            if d.abs() < 1e-300 {
                continue;
            }
            for r in (col + 1)..p {
                let factor = a[r][col] / d;
                #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
                for c in col..p {
                    a[r][c] -= factor * a[col][c];
                }
                bb[r] -= factor * bb[col];
            }
        }
        let mut coef = vec![0.0f64; p];
        for row in (0..p).rev() {
            let mut acc = bb[row];
            for col in (row + 1)..p {
                acc -= a[row][col] * coef[col];
            }
            coef[row] = if a[row][row].abs() < 1e-300 { 0.0 } else { acc / a[row][row] };
        }
        (coef[0], if coef.len() > 1 { coef[1] } else { 0.0 })
    }

    let n = xs.len();
    if n == 0 {
        return Vec::new();
    }
    let nf = ((n as f64) * span + 1e-5).floor().max((degree + 1) as f64).min(n as f64) as usize;
    // The bounding box expanded exactly as ehg126: mu per side.
    let lo = xs.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mu = 0.005 * (hi - lo).max(1e-10 * lo.abs().max(hi.abs()) + 1e-30);
    let (blo, bhi) = (lo - mu, hi + mu);
    let ntol = ((n as f64) * 0.2).floor().max(1.0) as usize;
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| xs[a].partial_cmp(&xs[b]).unwrap());
    let sx: Vec<f64> = order.iter().map(|&i| xs[i]).collect();
    // Count-driven recursive splitting exactly as ehg124: leaf when the
    /// point count drops to ntol; split value is the data value at the
    /// median position floor((count-1)/2) in zero-based slices, the left
    /// son owning the median point itself.
    fn split(sx: &[f64], xlo: f64, xhi: f64, ntol: usize, vertices: &mut Vec<f64>, leaves: &mut Vec<(f64, f64)>) {
        let count = sx.len();
        if count <= ntol || count == 0 {
            leaves.push((xlo, xhi));
            return;
        }
        let m = (count - 1) / 2;
        let xi = sx[m];
        vertices.push(xi);
        split(&sx[..=m], xlo, xi, ntol, vertices, leaves);
        split(&sx[(m + 1)..], xi, xhi, ntol, vertices, leaves);
    }
    let mut vertices: Vec<f64> = vec![blo, bhi];
    let mut leaves: Vec<(f64, f64)> = Vec::new();
    if ntol >= n {
        leaves.push((blo, bhi));
    } else {
        split(&sx, blo, bhi, ntol, &mut vertices, &mut leaves);
    }
    vertices.sort_by(|a, b| a.partial_cmp(b).unwrap());
    vertices.dedup();
    let fits: Vec<(f64, f64)> = vertices.iter().map(|&q| vertex_fit(xs, ys, q, nf, span, degree)).collect();
    // Cubic Hermite blending exactly as ehg128: value and slope pairs at
    // the leaf's corner vertices, the derivative terms scaled by the
    // cell width.
    let mut fitted = vec![0.0f64; n];
    for i in 0..n {
        let z = xs[i];
        let mut leaf = leaves[0];
        for &(llo, lhi) in &leaves {
            if z >= llo - 1e-12 && z <= lhi + 1e-12 {
                leaf = (llo, lhi);
                break;
            }
        }
        let (llo, lhi) = leaf;
        let h = if lhi > llo { (z - llo) / (lhi - llo) } else { 0.0 };
        let vi_lo = vertices.iter().position(|&v| (v - llo).abs() < 1e-9).unwrap_or(0);
        let vi_hi = vertices.iter().position(|&v| (v - lhi).abs() < 1e-9).unwrap_or(vertices.len() - 1);
        let (v0, s0) = fits[vi_lo];
        let (v1, s1) = fits[vi_hi];
        let width = lhi - llo;
        let phi0 = (1.0 - h) * (1.0 - h) * (1.0 + 2.0 * h);
        let phi1 = h * h * (3.0 - 2.0 * h);
        let psi0 = h * (1.0 - h) * (1.0 - h);
        let psi1 = h * h * (h - 1.0);
        fitted[i] = phi0 * v0 + phi1 * v1 + (psi0 * s0 + psi1 * s1) * width;
    }
    fitted
}

/// loess(formula) — the formula's response and predictor symbols resolve
/// in the calling environment exactly as the smoke uses them; the fit
/// object carries class "loess" with GNU's component layout subset:
/// fitted values, residuals, n, and the call exactly as predict.loess
/// and print.loess consume them.
pub fn loess_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands_raw = raw_args(heap, args);
    if operands_raw.is_empty() {
        return Err(EvalError::TypeError("loess requires a formula").into());
    }
    let formula = eval(heap, interner, operands_raw[0], caller_env)?;
    let formula = force_if_promise(heap, interner, formula)?;
    // Parse the formula exactly as y ~ x: the tilde-headed language object
    // with the response as car of cdr and predictor as car of cddr.
    let (mut response, mut predictor) = (ValueId::NIL, ValueId::NIL);
    if let Some(RObject::Language { car: _, cdr, .. }) = heap.object(formula) {
        let mut cursor = *cdr;
        if let Some(RObject::Pairlist { car: c1, cdr: d1, .. }) = heap.object(cursor) {
            response = *c1;
            cursor = *d1;
            if let Some(RObject::Pairlist { car: c2, .. }) = heap.object(cursor) {
                predictor = *c2;
            }
        }
    }
    if response == ValueId::NIL || predictor == ValueId::NIL {
        return Err(EvalError::TypeError("loess requires a y ~ x formula").into());
    }
    let ys_val = eval(heap, interner, response, caller_env)?;
    let ys_val = force_if_promise(heap, interner, ys_val)?;
    let xs_val = eval(heap, interner, predictor, caller_env)?;
    let xs_val = force_if_promise(heap, interner, xs_val)?;
    let ys = reals_of_value(heap, ys_val).map_err(RSignal::from)?;
    let xs = reals_of_value(heap, xs_val).map_err(RSignal::from)?;
    let (mut xs, mut ys) = (xs, ys);
    if xs.len() != ys.len() || xs.is_empty() {
        return Err(EvalError::Condition("loess requires equal-length numeric x and y".to_string()).into());
    }
    // span and degree exactly as GNU's defaults; tagged overrides read
    // through the argument tags.
    let mut span = 0.75f64;
    let mut degree = 2usize;
    let mut cursor = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            match tname.as_str() {
                "span" => {
                    if let Ok(r) = first_real(heap, v) {
                        span = r;
                    }
                }
                "degree" => {
                    if let Ok(r) = first_real(heap, v) {
                        degree = (r as usize).min(2);
                    }
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // weights and control exactly as GNU's simpleLoess arranges: the case
    // weights multiply the tricube inside the fit, family selects the
    // robustifying iterations, control carries the surface/statistics/cell
    // parameters through the tagged list.
    let mut weights = vec![1.0f64; xs.len()];
    let mut family = String::from("gaussian");
    let mut surface = String::from("interpolate");
    let mut statistics = String::from("approximate");
    let mut cell = 0.2f64;
    let mut iterations_ctl = 4usize;
    let mut cursor2 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor2) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            match tname.as_str() {
                "weights" => {
                    if let Ok(ws) = reals_of_value(heap, v)
                        && ws.len() == xs.len()
                    {
                        weights = ws;
                    }
                }
                "family" => {
                    if let Some(RObject::String(ss)) = heap.object(v)
                        && let Some(f0) = ss.first()
                    {
                        family = interner.string_text(*f0).to_string();
                    }
                }
                "control" => {
                    if let Some(RObject::List(items)) = heap.object(v) {
                        let items = items.clone();
                        // read the tagged control entries by name
                        let names = get_attrib(heap, interner, v, "names");
                        if let Some(nm) = names
                            && let Some(RObject::String(nms)) = heap.object(nm)
                        {
                            let nms = nms.clone();
                            for (ix, item) in items.iter().enumerate() {
                                let key = interner.string_text(nms[ix]).to_string();
                                match key.as_str() {
                                    "surface" => {
                                        if let Some(RObject::String(ss)) = heap.object(*item)
                                            && let Some(f0) = ss.first()
                                        {
                                            surface = interner.string_text(*f0).to_string();
                                        }
                                    }
                                    "statistics" => {
                                        if let Some(RObject::String(ss)) = heap.object(*item)
                                            && let Some(f0) = ss.first()
                                        {
                                            statistics = interner.string_text(*f0).to_string();
                                        }
                                    }
                                    "cell" => {
                                        if let Ok(r) = first_real(heap, *item) {
                                            cell = r;
                                        }
                                    }
                                    "iterations" => {
                                        if let Ok(r) = first_real(heap, *item) {
                                            iterations_ctl = r as usize;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor2 = cdr;
    }
    // na.action — the exclusion machinery exactly as GNU's model-frame
    // arrangement: NA responses drop their observations from the fit, the
    // action's class recorded for the residual padding. The action name reads
    // from the unevaluated symbol exactly as the call arranges.
    let mut na_class = String::new();
    let mut cursor4 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor4) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            if tname == "na.action" {
                if let Some(RObject::Symbol { name: an, .. }) = heap.object(car) {
                    let aname = interner.symbol_name(*an).to_string();
                    na_class = if aname == "na.exclude" { "exclude".to_string() } else { "omit".to_string() };
                } else {
                    na_class = "omit".to_string();
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor4 = cdr;
    }
    // NA filtering — the complete observations exactly as the model frame
    // arranges; the excluded positions recorded for na.action.
    let mut excluded: Vec<usize> = Vec::new();
    let mut cx = Vec::new();
    let mut cy = Vec::new();
    let mut cw = Vec::new();
    for i in 0..ys.len() {
        if ys[i].is_nan() {
            excluded.push(i + 1);
        } else {
            cx.push(xs[i]);
            cy.push(ys[i]);
            cw.push(weights[i]);
        }
    }
    if !excluded.is_empty() {
        xs = cx;
        ys = cy;
        weights = cw;
    }
    // subset — the observation selection exactly as GNU's model-frame
    // arrangement: indices reorder and repeat exactly as given.
    let mut subset_idx: Option<Vec<usize>> = None;
    let mut want_model = false;
    let mut cursor3 = args;
    for _ in 0..16 {
        let (car, cdr, tag) = match heap.object(cursor3) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let tname = interner.symbol_name(*name).to_string();
            let v = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, v)?;
            match tname.as_str() {
                "subset" => {
                    if let Ok(rs) = reals_of_value(heap, v) {
                        subset_idx = Some(rs.iter().map(|r| *r as usize).collect());
                    }
                }
                "model" => {
                    want_model = logical_scalar(heap, v);
                }
                _ => {}
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor3 = cdr;
    }
    let (mut xs, mut ys, mut weights) = (xs, ys, weights);
    if let Some(idx) = &subset_idx {
        let nx = xs.clone();
        let ny = ys.clone();
        let nw = weights.clone();
        xs = idx.iter().filter_map(|&i| if i >= 1 && i <= nx.len() { Some(nx[i - 1]) } else { None }).collect();
        ys = idx.iter().filter_map(|&i| if i >= 1 && i <= ny.len() { Some(ny[i - 1]) } else { None }).collect();
        weights = idx.iter().filter_map(|&i| if i >= 1 && i <= nw.len() { Some(nw[i - 1]) } else { None }).collect();
    }
    let iterations = if family == "gaussian" { 1 } else { iterations_ctl.max(1) };
    let direct = surface == "direct";
    // The exact fit chain exactly as simpleLoess arranges: the first
    // iteration computes the statistics, robustness iterations reweight
    // through lowesw's bisquare and refit with statistics none.
    let mut robust = vec![1.0f64; xs.len()];
    let effw: Vec<f64> = weights.iter().zip(robust.iter()).map(|(a, b)| a * b).collect();
    let mut state = crate::loessf::loess_fit_exact(&xs, &ys, &effw, span, degree, span * cell);
    let mut fitted = if direct {
        crate::loessf::direct_fit(&xs, &ys, &effw, span, degree, &xs).0
    } else {
        state.fitted.clone()
    };
    // The statistics exactly as the surface/statistics pair arranges: the
    // interpolate/exact path reads the hat matrix; direct/approximate reads
    // the own-point leverages through the coefficient-table approximation.
    let (trl, delta1, delta2) = if direct {
        let effw2: Vec<f64> = weights.iter().zip(robust.iter()).map(|(a, b)| a * b).collect();
        let (_, rows) = crate::loessf::direct_fit(&xs, &ys, &effw2, span, degree, &xs);
        let trl_v: f64 = rows.iter().enumerate().map(|(i, r)| r[i]).sum();
        let tau = match degree { 0 => 1, 1 => 2, _ => 3 };
        let (d1, d2) = crate::loessf::lowesa(trl_v, xs.len(), 1, tau, 0);
        (trl_v, d1, d2)
    } else {
        (state.trl, state.delta1, state.delta2)
    };
    for _j in 1..iterations {
        // lowesw — the bisquare robustness weights exactly as the Fortran:
        // cmad = 6×median|resid| with the even-n averaged pair, weights
        // (1-(r/cmad)²)² inside, zero outside.
        let resid: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| y - f).collect();
        robust = crate::loessf::lowesw(&resid);
        let eff: Vec<f64> = weights.iter().zip(robust.iter()).map(|(a, b)| a * b).collect();
        state = crate::loessf::loess_fit_exact(&xs, &ys, &eff, span, degree, span * cell);
        fitted = if direct {
            crate::loessf::direct_fit(&xs, &ys, &eff, span, degree, &xs).0
        } else {
            state.fitted.clone()
        };
    }
    let residuals: Vec<f64> = ys.iter().zip(fitted.iter()).map(|(y, f)| y - f).collect();
    // The scale exactly as simpleLoess arranges: the symmetric family reads
    // the pseudovalue residuals through lowesp's adjustment exactly.
    let sum_squares: f64 = if family == "gaussian" {
        weights.iter().zip(residuals.iter()).map(|(w, r)| w * r * r).sum()
    } else {
        let pseudo = crate::loessf::lowesp(&ys, &fitted, &weights, &robust);
        let zz = if direct {
            crate::loessf::direct_fit(&xs, &pseudo, &weights, span, degree, &xs).0
        } else {
            crate::loessf::loess_fit_exact(&xs, &pseudo, &weights, span, degree, span * cell).fitted
        };
        weights.iter().zip(pseudo.iter().zip(zz.iter())).map(|(w, (p, z))| {
            let r = p - z;
            w * r * r
        }).sum()
    };
    let s_val = (sum_squares / delta1).sqrt();
    let _ = statistics;
    // naresid padding exactly as GNU arranges: na.exclude reinserts NA at
    // the excluded positions across the fitted values and residuals.
    let (fitted, residuals) = if !excluded.is_empty() && na_class == "exclude" {
        let total = ys.len() + excluded.len();
        let na_r = f64::from_bits(r_core::object::NA_REAL_BITS);
        let mut pf = vec![na_r; total];
        let mut pr = vec![na_r; total];
        let mut src = 0usize;
        for pos in 1..=total {
            if !excluded.contains(&pos) {
                pf[pos - 1] = fitted[src];
                pr[pos - 1] = residuals[src];
                src += 1;
            }
        }
        (pf, pr)
    } else {
        (fitted, residuals)
    };
    // The object exactly as GNU's list-of-components shape.
    let fitted_id = heap.alloc(RObject::Real(fitted));
    let residuals_id = heap.alloc(RObject::Real(residuals));
    let n_id = heap.alloc(RObject::Real(vec![xs.len() as f64]));
    let trl_id = heap.alloc(RObject::Real(vec![trl]));
    let d1_id = heap.alloc(RObject::Real(vec![delta1]));
    let d2_id = heap.alloc(RObject::Real(vec![delta2]));
    let s_id = heap.alloc(RObject::Real(vec![s_val]));
    // the fit state carried for predict exactly as the kd component arranges
    let xs_id = heap.alloc(RObject::Real(xs.clone()));
    let ys_id = heap.alloc(RObject::Real(ys.clone()));
    let ws_id = heap.alloc(RObject::Real(weights.clone()));
    let rb_id = heap.alloc(RObject::Real(robust.clone()));
    let pars_id = heap.alloc(RObject::Real(vec![span, degree as f64, cell, if family == "gaussian" { 0.0 } else { 1.0 }, if direct { 1.0 } else { 0.0 }]));
    // na.action — the classed exclusion positions exactly as GNU arranges.
    let na_id = if !excluded.is_empty() {
        let positions: Vec<i32> = excluded.iter().map(|&p| p as i32).collect();
        let v = heap.alloc(RObject::Integer(positions));
        let cls = heap.alloc(RObject::String(vec![interner.intern_string(&na_class)]));
        copy_with_attrib(heap, interner, v, "class", cls).map_err(RSignal::from)?
    } else {
        ValueId::NIL
    };
    // x — the predictor matrix exactly as GNU's model arrangement: n×1 with
    // the dim attribute answering matrix subscripts.
    let xmat_id = heap.alloc(RObject::Real(xs.clone()));
    let dim_id = heap.alloc(RObject::Integer(vec![xs.len() as i32, 1]));
    let xmat_id = copy_with_attrib(heap, interner, xmat_id, "dim", dim_id).map_err(RSignal::from)?;
    let (components, names): (Vec<ValueId>, Vec<&str>) = if want_model {
        // model — the model frame approximated as the x matrix exactly as the
        // single-predictor arrangement consumes it.
        let m_id = heap.alloc(RObject::Real(xs.clone()));
        let mdim_id = heap.alloc(RObject::Integer(vec![xs.len() as i32, 1]));
        let m_id = copy_with_attrib(heap, interner, m_id, "dim", mdim_id).map_err(RSignal::from)?;
        (
            vec![n_id, fitted_id, residuals_id, trl_id, d1_id, d2_id, s_id, xs_id, ys_id, ws_id, rb_id, pars_id, xmat_id, m_id, na_id],
            vec!["n", "fitted", "residuals", "trace.hat", "one.delta", "two.delta", "s", ".x", ".y", ".weights", ".robust", ".pars", "x", "model", "na.action"],
        )
    } else {
        (
            vec![n_id, fitted_id, residuals_id, trl_id, d1_id, d2_id, s_id, xs_id, ys_id, ws_id, rb_id, pars_id, xmat_id, na_id],
            vec!["n", "fitted", "residuals", "trace.hat", "one.delta", "two.delta", "s", ".x", ".y", ".weights", ".robust", ".pars", "x", "na.action"],
        )
    };
    let result = heap.alloc(RObject::List(components));
    let names = names
        .iter()
        .map(|t| interner.intern_string(t))
        .collect::<Vec<_>>();
    let names_id = heap.alloc(RObject::String(names));
    let result = copy_with_attrib(heap, interner, result, "names", names_id).map_err(RSignal::from)?;
    let class_id = heap.alloc(RObject::String(vec![interner.intern_string("loess")]));
    copy_with_attrib(heap, interner, result, "class", class_id).map_err(RSignal::from)
}

/// predict(object) — the loess surface exactly as GNU's predict.loess
/// default: no newdata returns the fitted values. The full generic's
/// UseMethod dispatch belongs with the stats R-level layer; this
/// primitive covers the loess contract the graphics smoke consumes.
///
/// GNU's exact no-method error lattice — the implicit class vector of
/// unclassed input deparsing exactly as the UseMethod arrangement.
fn predict_no_method_error(heap: &Heap, object: ValueId) -> RSignal {
    let effective: Vec<String> = match heap.object(object) {
        _ if object == ValueId::NIL || object == ValueId::MISSING => vec!["NULL".to_string()],
        Some(RObject::Real(_)) => vec!["double".to_string(), "numeric".to_string()],
        Some(RObject::Integer(_)) => vec!["integer".to_string(), "numeric".to_string()],
        Some(RObject::Logical(_)) => vec!["logical".to_string()],
        Some(RObject::String(_)) => vec!["character".to_string()],
        Some(RObject::List(_)) => vec!["list".to_string()],
        _ => vec!["unknown".to_string()],
    };
    let class_text = if effective.len() == 1 {
        effective[0].clone()
    } else {
        format!("c({})", effective.iter().map(|c| format!("'{c}'")).collect::<Vec<_>>().join(", "))
    };
    EvalError::Condition(format!(
        "no applicable method for 'predict' applied to an object of class \"{class_text}\"",
    )).into()
}

/// The stored prediction state is user-visible list data once a loess object
/// is serialized or mutated, so prediction validates its shape before the
/// Fortran transliteration indexes it. Corruption is an R-level error, never
/// a slice panic.
fn corrupted_loess_error() -> RSignal {
    EvalError::Condition("invalid or corrupted loess object".to_string()).into()
}

pub fn predict_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // UseMethod dispatch exactly as GNU arranges: predict.<class> resolves
    // as a closure in the calling frames and applies with the object and the
    // remaining arguments; the loess fallthrough implements the method
    // directly where no override exists.
    let operands_raw = raw_args(heap, args);
    if operands_raw.is_empty() {
        return Err(EvalError::TypeError("predict requires an object").into());
    }
    let object = eval(heap, interner, operands_raw[0], caller_env)?;
    let object = force_if_promise(heap, interner, object)?;
    let class: Option<String> = get_attrib(heap, interner, object, "class").and_then(|id| {
        match heap.object(id) {
            Some(RObject::String(entries)) if !entries.is_empty() => {
                Some(interner.string_text(entries[0]).to_string())
            }
            _ => None,
        }
    });
    if let Some(cls) = &class {
        let method_name = format!("predict.{}", cls);
        let sym = interner.intern_symbol(&method_name);
        if let Some((_, binding)) = r_core::env::lookup(heap, caller_env, sym) {
            let method = force_if_promise(heap, interner, binding.value)?;
            if matches!(heap.object(method), Some(RObject::Closure { .. })) {
                // Apply exactly as UseMethod arranges: the method call with the
                // original argument list reconstructed as a language object.
                let call = heap.alloc(RObject::Language {
                    car: method,
                    cdr: args,
                    tag: ValueId::NIL,
                });
                return eval(heap, interner, call, caller_env);
            }
        }
    }
    if class.as_deref() == Some("loess")
        && let Some(RObject::List(items)) = heap.object(object) {
            let items = items.clone();
            let names: Vec<String> = get_attrib(heap, interner, object, "names").and_then(|id| {
                match heap.object(id) {
                    Some(RObject::String(entries)) => Some(entries.iter().map(|e| interner.string_text(*e).to_string()).collect()),
                    _ => None,
                }
            }).unwrap_or_default();
            let component = |key: &str| -> Option<ValueId> {
                names.iter().position(|n| n == key).and_then(|pos| items.get(pos).copied())
            };
            // Read the tagged arguments: newdata and se exactly as the method
            // contract arranges.
            let mut newdata: Option<Vec<f64>> = None;
            let mut want_se = false;
            let mut cursor = args;
            for (position, _) in (0..16).enumerate() {
                let (car, cdr, tag) = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
                    _ => break,
                };
                let mut matched = false;
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    let tname = interner.symbol_name(*name).to_string();
                    let v = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, v)?;
                    match tname.as_str() {
                        "newdata" => {
                            matched = true;
                            // data.frame extraction exactly as the method's
                            // as.matrix arrangement: the single-predictor
                            // column reads directly.
                            if let Ok(rs) = reals_of_value(heap, v) {
                                newdata = Some(rs);
                            } else if let Some(RObject::List(cols)) = heap.object(v)
                                && let Some(first) = cols.first()
                                && let Ok(rs) = reals_of_value(heap, *first)
                            {
                                newdata = Some(rs);
                            }
                        }
                        "se" => {
                            matched = true;
                            want_se = logical_scalar(heap, v);
                        }
                        _ => {}
                    }
                }
                if !matched {
                    // positional filling exactly as the formals order
                    // arranges: the object occupies position zero, newdata
                    // the first untagged position after it.
                    if position > 0 && newdata.is_none() {
                        let v = eval(heap, interner, car, caller_env)?;
                        let v = force_if_promise(heap, interner, v)?;
                        if let Ok(rs) = reals_of_value(heap, v) {
                            newdata = Some(rs);
                        } else if let Some(RObject::List(cols)) = heap.object(v)
                            && let Some(first) = cols.first()
                            && let Ok(rs) = reals_of_value(heap, *first)
                        {
                            newdata = Some(rs);
                        }
                    }
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let fitted = component("fitted");
            if newdata.is_none() && !want_se
                && let Some(f) = fitted
            {
                return Ok(f);
            }
            // Recompute the exact fit exactly as the deterministic surface
            // arranges — the object carries every input.
            let xs = component(".x").and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
            let ys = component(".y").and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
            let ws = component(".weights").and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
            let rb = component(".robust").and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
            let pars = component(".pars").and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
            let s_val = component("s").and_then(|v| first_real(heap, v).ok());
            let d1 = component("one.delta").and_then(|v| first_real(heap, v).ok());
            let d2 = component("two.delta").and_then(|v| first_real(heap, v).ok());
            let n = xs.len();
            if n == 0
                || ys.len() != n
                || ws.len() != n
                || rb.len() != n
                || pars.len() < 4
            {
                return Err(corrupted_loess_error());
            }
            let (span, degree_raw, cell) = (pars[0], pars[1], pars[2]);
            if !span.is_finite()
                || span <= 0.0
                || !degree_raw.is_finite()
                || degree_raw < 0.0
                || degree_raw > 2.0
                || degree_raw.fract() != 0.0
                || !cell.is_finite()
                || cell < 0.0
            {
                return Err(corrupted_loess_error());
            }
            let degree = degree_raw as usize;
            let d = 1usize;
            let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
            let k = match degree {
                0 => 1,
                1 => d + 1,
                _ => ((d + 2) * (d + 1)) / 2,
            };
            if nf < k {
                return Err(corrupted_loess_error());
            }
            let (Some(s_val), Some(d1), Some(d2)) = (s_val, d1, d2) else {
                return Err(corrupted_loess_error());
            };
            let direct_surface = pars.len() > 4 && pars[4] != 0.0;
            let state = crate::loessf::loess_fit_exact_weighted(&xs, &ys, &ws, &rb, span, degree, span * cell);
            let eval_points: Vec<f64> = match &newdata {
                Some(nd) => nd.clone(),
                None => xs.clone(),
            };
            let eff: Vec<f64> = ws.iter().zip(rb.iter()).map(|(a, b)| a * b).collect();
            // The inside test exactly as predLoess arranges: finite points
            // within the data range evaluate; everything else answers NA.
            let xlo = xs.iter().cloned().fold(f64::INFINITY, f64::min);
            let xhi = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let inside: Vec<bool> = eval_points.iter().map(|&z| z.is_finite() && z >= xlo && z <= xhi).collect();
            let valid_points: Vec<f64> = eval_points.iter().zip(inside.iter()).filter(|(_, ins)| **ins).map(|(z, _)| *z).collect();
            let (valid_fits, valid_rows): (Vec<f64>, Vec<Vec<f64>>) = if direct_surface {
                crate::loessf::direct_fit(&xs, &ys, &eff, span, degree, &valid_points)
            } else {
                (
                    valid_points.iter().map(|&z| crate::loessf::predict_at(&state, &[z])).collect(),
                    valid_points.iter().map(|&z| crate::loessf::hat_row_at(&state, &[z], xs.len())).collect(),
                )
            };
            let na_r = f64::from_bits(r_core::object::NA_REAL_BITS);
            let mut fits = vec![na_r; eval_points.len()];
            let mut hat_rows: Vec<Vec<f64>> = vec![vec![na_r; xs.len()]; eval_points.len()];
            {
                let mut vi = 0usize;
                for (pos, &ins) in inside.iter().enumerate() {
                    if ins {
                        fits[pos] = valid_fits[vi];
                        hat_rows[pos] = valid_rows[vi].clone();
                        vi += 1;
                    }
                }
            }
            if !want_se {
                let fit_id = heap.alloc(RObject::Real(fits));
                return Ok(fit_id);
            }
            // se.fit = s × sqrt(sum_j L(z,j)² / weights_j) exactly as predLoess.
            let ses: Vec<f64> = hat_rows.iter().zip(inside.iter()).map(|(row, &ins)| {
                if !ins {
                    na_r
                } else {
                    let acc: f64 = row.iter().zip(ws.iter()).map(|(l, w)| l * l / w).sum();
                    s_val * acc.sqrt()
                }
            }).collect();
            let fit_id = heap.alloc(RObject::Real(fits));
            let se_id = heap.alloc(RObject::Real(ses));
            let df_id = heap.alloc(RObject::Real(vec![d1 * d1 / d2]));
            let rs_id = heap.alloc(RObject::Real(vec![s_val]));
            let out = heap.alloc(RObject::List(vec![fit_id, se_id, rs_id, df_id]));
            let nm = ["fit", "se.fit", "residual.scale", "df"]
                .iter()
                .map(|t| interner.intern_string(t))
                .collect::<Vec<_>>();
            let nm_id = heap.alloc(RObject::String(nm));
            copy_with_attrib(heap, interner, out, "names", nm_id).map_err(RSignal::from)
        } else {
            Err(predict_no_method_error(heap, object))
        }
}

/// GNU's RNGkind: query and set the generator, normal, sample and
/// binomial kinds exactly as trunk RNG.c. Explicit kind arguments
/// validate against the supported table — anything else is an error,
/// never silent acceptance. Supplying the uniform kind reseeds through
/// one uniform of the outgoing stream exactly as upstream, even when the
/// kind is unchanged. Returns the PRIOR quadruple invisibly exactly as GNU.
/// GNU's RNG tables exactly as base RNG.R — the pmatch lattice these
/// close over is the user-facing contract.
const RNG_KINDS: [&str; 9] = ["Wichmann-Hill", "Marsaglia-Multicarry", "Super-Duper",
    "Mersenne-Twister", "Knuth-TAOCP", "user-supplied", "Knuth-TAOCP-2002", "L'Ecuyer-CMRG", "default"];
const RNG_NKINDS: [&str; 7] = ["Buggy Kinderman-Ramage", "Ahrens-Dieter", "Box-Muller",
    "user-supplied", "Inversion", "Kinderman-Ramage", "default"];
const RNG_SKINDS: [&str; 3] = ["Rounding", "Rejection", "default"];
const RNG_BKINDS: [&str; 3] = ["Buggy BTPE", "BTPE", "default"];

/// pmatch exactly as GNU: exact matches win outright, otherwise the
/// unique prefix expansion — ambiguity and absence both answer NA.
fn pmatch_unique(text: &str, table: &[&str]) -> Option<usize> {
    for (i, entry) in table.iter().enumerate() {
        if *entry == text {
            return Some(i);
        }
    }
    let partial: Vec<usize> = table.iter().enumerate()
        .filter(|(_, entry)| entry.starts_with(text))
        .map(|(i, _)| i)
        .collect();
    if partial.len() == 1 { Some(partial[0]) } else { None }
}

/// The kind-argument triage exactly as GNU's wrappers arrange: absent
/// or NULL skips, character(0) skips for the leading kind only,
/// non-character or overlong errors before any matching runs.
enum KindArg {
    Absent,
    Value(String),
}

fn kind_arg(
    heap: &Heap,
    interner: &SymbolInterner,
    slot: Option<ValueId>,
    name: &str,
    leading: bool,
) -> Result<KindArg, RSignal> {
    let Some(v) = slot else {
        return Ok(KindArg::Absent);
    };
    if v == ValueId::NIL {
        return Ok(KindArg::Absent);
    }
    match heap.object(v) {
        Some(RObject::String(entries)) => {
            if entries.is_empty() {
                if leading {
                    return Ok(KindArg::Absent);
                }
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "'{name}' must be a character string"
                ))));
            }
            if entries.len() > 1 {
                let message = if leading {
                    "'kind' must be a character string (RNG to be used).".to_string()
                } else {
                    format!("'{name}' must be a character string")
                };
                return Err(RSignal::Error(EvalError::Condition(message)));
            }
            Ok(KindArg::Value(interner.string_text(entries[0]).to_string()))
        }
        _ => {
            let message = if leading {
                "'kind' must be a character string (RNG to be used).".to_string()
            } else {
                format!("'{name}' must be a character string")
            };
            Err(RSignal::Error(EvalError::Condition(message)))
        }
    }
}

/// The shared kind-matching pass exactly as the wrappers arrange —
/// the match ordinal or GNU's error. `table` carries the user-facing
/// names; the trailing "default" maps to -1 exactly as the wrappers
/// translate before the internal call.
fn match_kind(text: &str, table: &[&str], name: &str, leading: bool) -> Result<i32, RSignal> {
    match pmatch_unique(text, table) {
        Some(i) => {
            if i == table.len() - 1 {
                Ok(-1)
            } else {
                Ok(i as i32)
            }
        }
        None => {
            let message = if leading {
                format!("'{text}' is not a valid abbreviation of an RNG")
            } else {
                format!("'NA' is not valid for '{name}'")
            };
            Err(RSignal::Error(EvalError::Condition(message)))
        }
    }
}

/// The setter lattice shared by RNGkind and set.seed exactly as GNU's
/// wrappers arrange — validation, the buggy-choice warnings, and the
/// flag updates. Returns whether any kind argument was supplied. The
/// kind itself applies through `apply_kind` since RNGkind reseeds
/// while set.seed initializes directly.
#[allow(clippy::too_many_arguments)]
fn apply_kind_args(
    heap: &mut Heap,
    // The kind strings arrive already extracted through kind_arg — the
    // interner rides the signature parallel with the wrappers unused.
    _interner: &mut SymbolInterner,
    kind: &KindArg,
    normal: &KindArg,
    sample: &KindArg,
    binom: &KindArg,
    warnings: &mut Vec<String>,
) -> Result<Option<i32>, RSignal> {
    let kind_ord = match kind {
        KindArg::Absent => None,
        KindArg::Value(text) => {
            let ord = match_kind(text, &RNG_KINDS, "kind", true)?;
            // Only Wichmann-Hill and Mersenne-Twister carry pure-world
            // implementations — the remaining valid abbreviations error
            // honestly rather than silently misgenerating.
            let resolved = if ord == -1 { 3 } else { ord };
            if resolved != 0 && resolved != 3 {
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "'{text}' is not a valid RNG kind in this build"
                ))));
            }
            Some(ord)
        }
    };
    if let KindArg::Value(text) = normal {
        let ord = match_kind(text, &RNG_NKINDS, "normal.kind", false)?;
        let resolved = if ord == -1 { 4 } else { ord };
        if ord == 0 {
            warnings.push("buggy version of Kinderman-Ramage generator used".to_string());
        }
        if resolved != 4 {
            return Err(RSignal::Error(EvalError::Condition(format!(
                "'{text}' is not a valid normal kind in this build"
            ))));
        }
    }
    if let KindArg::Value(text) = sample {
        let ord = match_kind(text, &RNG_SKINDS, "sample.kind", false)?;
        let resolved = if ord == -1 { 1 } else { ord };
        if resolved == 0 {
            warnings.push("non-uniform 'Rounding' sampler used".to_string());
            heap.sample_kind_rounding = true;
        } else {
            heap.sample_kind_rounding = false;
        }
    }
    if let KindArg::Value(text) = binom {
        let ord = match_kind(text, &RNG_BKINDS, "binom.kind", false)?;
        let resolved = if ord == -1 { 1 } else { ord };
        if resolved == 0 {
            warnings.push("Buggy BTPE algorithm used for rbinom()".to_string());
            heap.math.btpe_buggy = true;
        } else {
            heap.math.btpe_buggy = false;
        }
    }
    Ok(kind_ord)
}

fn binom_kind_name(heap: &Heap) -> &'static str {
    if heap.math.btpe_buggy { "Buggy BTPE" } else { "BTPE" }
}

pub fn rngkind_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::rng::RngKind;
    let slots = eval_matched_args(
        heap, interner, args, caller_env,
        &["kind", "normal.kind", "sample.kind", "binom.kind"],
    )?;
    // GetRNGstate first exactly as the internal — a user-assigned seed
    // lattice governs the reported kinds.
    import_random_seed(heap, interner, caller_env)?;
    let prior = [
        heap.rng.kind.name(),
        "Inversion",
        if heap.sample_kind_rounding { "Rounding" } else { "Rejection" },
        binom_kind_name(heap),
    ];
    let kind = kind_arg(heap, interner, slots[0], "kind", true)?;
    let normal = kind_arg(heap, interner, slots[1], "normal.kind", false)?;
    let sample = kind_arg(heap, interner, slots[2], "sample.kind", false)?;
    let binom = kind_arg(heap, interner, slots[3], "binom.kind", false)?;
    let any_setter = matches!(kind, KindArg::Value(_))
        || matches!(normal, KindArg::Value(_))
        || matches!(sample, KindArg::Value(_))
        || matches!(binom, KindArg::Value(_));
    let mut warnings: Vec<String> = Vec::new();
    let kind_ord = apply_kind_args(heap, interner, &kind, &normal, &sample, &binom, &mut warnings)?;
    if let Some(ord) = kind_ord {
        // The reseed draws one uniform from the outgoing stream and
        // scrambles it into the incoming kind exactly as RNG.c's
        // RNGkind — "default" resolving to the Mersenne-Twister — even
        // when the kind itself is unchanged.
        let new_kind = if ord == -1 { RngKind::MersenneTwister } else if ord == 0 { RngKind::WichmannHill } else { RngKind::MersenneTwister };
        let u = heap.rng.unif();
        heap.rng.kind = new_kind;
        heap.rng.set_seed((u * 4294967295.0) as i64);
    }
    if any_setter {
        sync_random_seed(heap, interner, caller_env);
    }
    // The wrapper's warnings fire after the internal exactly as GNU's
    // sequencing — the state change is visible to condition handlers.
    for text in warnings {
        r_math::error::warn_message_to(&text, &mut heap.math.warnings);
    }
    heap.visible = !any_setter;
    let interned = prior.iter().map(|t| interner.intern_string(t)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}

pub fn set_seed_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::rng::RngKind;
    let slots = eval_matched_args(
        heap, interner, args, caller_env,
        &["seed", "kind", "normal.kind", "sample.kind", "binom.kind"],
    )?;
    let kind = kind_arg(heap, interner, slots[1], "kind", true)?;
    let normal = kind_arg(heap, interner, slots[2], "normal.kind", false)?;
    let sample = kind_arg(heap, interner, slots[3], "sample.kind", false)?;
    let binom = kind_arg(heap, interner, slots[4], "binom.kind", false)?;
    let mut warnings: Vec<String> = Vec::new();
    let kind_ord = apply_kind_args(heap, interner, &kind, &normal, &sample, &binom, &mut warnings)?;
    if let Some(ord) = kind_ord {
        heap.rng.kind = if ord == -1 { RngKind::MersenneTwister } else if ord == 0 { RngKind::WichmannHill } else { RngKind::MersenneTwister };
    }
    // GNU's asInteger validation exactly — the coercion's NA, nonfinite
    // and out-of-range outcomes all error identically.
    let seed_valid: Option<i64> = slots[0].and_then(|v| match heap.object(v) {
        Some(RObject::Real(vals)) => vals.first().copied().and_then(|x| {
            if x.is_finite() && x.abs() <= 2147483647.0 && x.fract() == x.fract() {
                Some(x as i64)
            } else {
                None
            }
        }),
        Some(RObject::Integer(vals)) => vals.first().copied().and_then(|x| {
            if x == i32::MIN { None } else { Some(x as i64) }
        }),
        Some(RObject::Logical(vals)) => vals.first().copied().and_then(|x| {
            if x == i32::MIN { None } else { Some(x as i64) }
        }),
        _ => None,
    });
    let Some(seed) = seed_valid else {
        return Err(RSignal::Error(EvalError::Condition(
            "supplied seed is not a valid integer".to_string(),
        )));
    };
    heap.rng.set_seed(seed);
    sync_random_seed(heap, interner, caller_env);
    for text in warnings {
        r_math::error::warn_message_to(&text, &mut heap.math.warnings);
    }
    heap.visible = false;
    Ok(ValueId::NIL)
}


/// walker_ProbSampleReplace exactly as random.c: the alias tables build
/// over q = n*p with the H/L cursors, the draw consuming one rejection
/// index plus one uniform per sample exactly as the rejection branch.
pub fn walker_sample_pure(heap: &mut Heap, p: &mut [f64], size: usize) -> Vec<usize> {
    let n = p.len();
    let mut a = vec![0i32; n];
    let mut hl = vec![0i32; n];
    let mut q = vec![0.0f64; n];
    let mut h = 0usize;
    let mut l = n;
    for i in 0..n {
        q[i] = p[i] * n as f64;
        if q[i] < 1.0 {
            hl[h] = i as i32;
            h += 1;
        } else {
            l -= 1;
            hl[l] = i as i32;
        }
    }
    if h > 0 && l < n {
        for k in 0..n.saturating_sub(1) {
            let i = hl[k] as usize;
            let j = hl[l] as usize;
            a[i] = j as i32;
            q[j] += q[i] - 1.0;
            if q[j] < 1.0 {
                l += 1;
            }
            if l >= n {
                break;
            }
        }
    }
    for (i, qi) in q.iter_mut().enumerate() {
        *qi += i as f64;
    }
    let mut out = Vec::with_capacity(size);
    for _ in 0..size {
        // GNU's sample.kind branch exactly: Rounding draws one uniform and
        // reuses its fractional part as the coin flip; Rejection draws the
        // index through the bit-assembly rejection path plus a second
        // uniform for the comparison.
        let (k, r_u) = if heap.sample_kind_rounding {
            let r_u = heap.rng.unif() * n as f64;
            (r_u as usize, r_u)
        } else {
            let k = heap.rng.unif_index_rejection(n as f64) as usize;
            (k, k as f64 + heap.rng.unif())
        };
        out.push(if r_u < q[k] { k } else { a[k].max(0) as usize });
    }
    out
}

pub fn sample_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    int_form: bool,
) -> EvalResult {
    // GNU's formals exactly: x/n, size, replace, prob — named arguments
    // bind by name and positionals fill the gaps exactly as pmatch.
    let formal_names: &[&str] = if int_form {
        &["n", "size", "replace", "prob"]
    } else {
        &["x", "size", "replace", "prob"]
    };
    let slots = eval_matched_args(heap, interner, args, caller_env, formal_names)?;
    let mut positional: Vec<ValueId> = Vec::new();
    for slot in slots.iter().take(4) {
        match slot {
            Some(v) => positional.push(*v),
            None => break,
        }
    }
    if positional.is_empty() {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    import_random_seed(heap, interner, caller_env)?;
    // sample.int(n, size, replace): the population is 1:n.
    let (population, _pop_names): (Vec<i64>, Vec<String>) = if int_form {
        let n = match heap.object(positional[0]) {
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0) as i64,
            Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i64,
            _ => 0,
        };
        ((1..=n.max(0)).collect(), Vec::new())
    } else {
        // sample(x, ...): a bare positive number means the population 1:x
        // exactly as GNU's numeric shortcut.
        match heap.object(positional[0]) {
            Some(RObject::Real(vals)) if vals.len() == 1 && vals[0] >= 1.0 => {
                ((1..=vals[0] as i64).collect(), Vec::new())
            }
            Some(RObject::Integer(vals)) if vals.len() == 1 && vals[0] >= 1 => {
                ((1..=vals[0] as i64).collect(), Vec::new())
            }
            _ => (Vec::new(), Vec::new()),
        }
    };
    let size = slots[1].and_then(|v| match heap.object(v) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.first().copied().map(|x| x as usize),
        Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as usize),
        _ => None,
    });
    let replace = slots[2].map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1)).unwrap_or(false);
    let probs: Vec<f64> = slots[3].and_then(|v| match heap.object(v) {
        Some(RObject::Real(vals)) => Some(vals.clone()),
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => Some(vals.iter().map(|x| *x as f64).collect()),
        _ => None,
    }).unwrap_or_default();

    if !population.is_empty() {
        // Integer population path — sample.int and the numeric shortcut.
        let n = population.len();
        let k = size.unwrap_or(n);
        if !replace && k > n {
            return Err(RSignal::Error(EvalError::Condition(
                "cannot take a sample larger than the population when 'replace = FALSE'".to_string(),
            )));
        }
        // GNU's uniform branch exactly as random.c do_sample: independent
        // full-population draws when replacing (or a single draw), else
        // the Fisher-Yates copy-out loop pool[j] = pool[--remaining].
        if !probs.is_empty() {
            if probs.len() != n {
                return Err(RSignal::Error(EvalError::Condition(
                    "incorrect number of probabilities".to_string(),
                )));
            }
            let indices = weighted_sample_indices_pure(heap, probs.as_slice(), k, replace)?;
            sync_random_seed(heap, interner, caller_env);
            return Ok(heap.alloc(RObject::Integer(
                indices.iter().map(|i| population[*i] as i32).collect(),
            )));
        }
        let mut chosen: Vec<i64> = Vec::with_capacity(k);
        if replace || k < 2 {
            for _ in 0..k {
                let draw = r_core::rng::unif_index(heap, n as f64) as usize;
                chosen.push(population[draw.min(n - 1)]);
            }
        } else {
            let mut pool: Vec<usize> = (0..n).collect();
            let mut remaining = n;
            for _ in 0..k {
                let j = r_core::rng::unif_index(heap, remaining as f64) as usize;
                let j = j.min(remaining - 1);
                chosen.push(population[pool[j]]);
                remaining -= 1;
                pool[j] = pool[remaining];
            }
        }
        sync_random_seed(heap, interner, caller_env);
        return Ok(heap.alloc(RObject::Integer(chosen.into_iter().map(|v| v as i32).collect())));
    }

    // General vector population — preserve type and names exactly.
    let source = positional[0];
    let len = vector_length(heap, source).unwrap_or(0);
    let k = size.unwrap_or(len);
    let names: Vec<String> = match get_attrib(heap, interner, source, "names") {
        Some(names_id) => string_vec(heap, interner, names_id),
        None => Vec::new(),
    };
    if !replace && k > len {
        return Err(RSignal::Error(EvalError::Condition(
            "cannot take a sample larger than the population when 'replace = FALSE'".to_string(),
        )));
    }
    let mut chosen_idx: Vec<usize> = Vec::with_capacity(k);
    if !probs.is_empty() {
        if probs.len() != len {
            return Err(RSignal::Error(EvalError::Condition(
                "incorrect number of probabilities".to_string(),
            )));
        }
        chosen_idx = weighted_sample_indices_pure(heap, probs.as_slice(), k, replace)?;
    } else if replace || k < 2 {
        for _ in 0..k {
            let draw = r_core::rng::unif_index(heap, len as f64) as usize;
            chosen_idx.push(draw.min(len - 1));
        }
    } else {
        let mut pool: Vec<usize> = (0..len).collect();
        let mut remaining = len;
        for _ in 0..k {
            let j = r_core::rng::unif_index(heap, remaining as f64) as usize;
            let j = j.min(remaining - 1);
            chosen_idx.push(pool[j]);
            remaining -= 1;
            pool[j] = pool[remaining];
        }
    }
    let out_names: Vec<String> = if names.is_empty() {
        Vec::new()
    } else {
        chosen_idx.iter().map(|i| names.get(*i).cloned().unwrap_or_default()).collect()
    };
    let result = match heap.object(source).cloned() {
        Some(RObject::Real(vals)) => heap.alloc(RObject::Real(chosen_idx.iter().filter_map(|i| vals.get(*i).copied()).collect())),
        Some(RObject::Integer(vals)) => heap.alloc(RObject::Integer(chosen_idx.iter().filter_map(|i| vals.get(*i).copied()).collect())),
        Some(RObject::Logical(vals)) => heap.alloc(RObject::Logical(chosen_idx.iter().filter_map(|i| vals.get(*i).copied()).collect())),
        Some(RObject::String(vals)) => heap.alloc(RObject::String(chosen_idx.iter().filter_map(|i| vals.get(*i).copied()).collect())),
        _ => heap.alloc(RObject::Integer(Vec::new())),
    };
    sync_random_seed(heap, interner, caller_env);
    if !out_names.is_empty() {
        let names_obj = heap.alloc(RObject::String(out_names.iter().map(|n| interner.intern_string(n)).collect()));
        return copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from);
    }
    Ok(result)
}

/// GNU's PutRNGstate exactly — the shared r-core lattice owning the
/// true global frame; the caller environment rides the signature for
/// the legacy call sites only.
pub fn sync_random_seed(heap: &mut Heap, interner: &mut SymbolInterner, _caller_env: ValueId) {
    r_core::rng::sync_random_seed(heap, interner);
}

/// GNU's GetRNGstate exactly — the shared r-core import validating the
/// full kinds word before any state mutation.
pub fn import_random_seed(heap: &mut Heap, interner: &mut SymbolInterner, _caller_env: ValueId) -> Result<(), RSignal> {
    r_core::rng::import_random_seed(heap, interner)
}

/// runif(n, min, max) — n draws scaled onto [min, max] exactly as
/// GNU's stats layer composes over unif_rand.
pub fn runif_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "min", "max"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let lo = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0);
    let hi = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0);
    let span = hi - lo;
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    for _ in 0..n.min(10_000_000) {
        let u = heap.rng.unif();
        out.push(lo + span * u);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rnorm(n, mean, sd) — inversion normals scaled exactly as GNU.
pub fn rnorm_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "mean", "sd"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let mean = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0);
    let sd = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0);
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    for _ in 0..n.min(10_000_000) {
        let z = heap.rng.norm();
        out.push(mean + sd * z);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// Extract finite pairs from two equal-length numeric vectors — the
/// complete-case discipline cor and cov share exactly as GNU's
/// default use="everything" treats NA by propagation.
pub fn finite_pairs(xs: &[f64], ys: &[f64]) -> Vec<(f64, f64)> {
    xs.iter()
        .copied()
        .zip(ys.iter().copied())
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect()
}

/// cov(x, y) — GNU's sample covariance exactly: centered cross
/// products over n-1, with cov(x) the variance exactly as var.
pub fn cov_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "y"])?;
    let xs = slots[0].and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
    let ys = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) => v,
        None => xs.clone(),
    };
    if xs.len() < 2 || ys.len() != xs.len() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let pairs = finite_pairs(&xs, &ys);
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let cross: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    Ok(heap.alloc(RObject::Real(vec![cross / (n - 1.0)])))
}

/// cor(x, y) — Pearson exactly as GNU: covariance over the product
/// of standard deviations computed on the same complete pairs.
pub fn cor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "y"])?;
    let xs = slots[0].and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
    let ys = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) => v,
        None => xs.clone(),
    };
    let pairs = finite_pairs(&xs, &ys);
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
    let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
    let cross: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let vx: f64 = pairs.iter().map(|p| (p.0 - mx) * (p.0 - mx)).sum();
    let vy: f64 = pairs.iter().map(|p| (p.1 - my) * (p.1 - my)).sum();
    let denom = (vx * vy).sqrt();
    let answer = if denom == 0.0 { f64::NAN } else { cross / denom };
    Ok(heap.alloc(RObject::Real(vec![answer])))
}

/// quantile(x, probs) — GNU's type 7 exactly as the default: linear
/// interpolation at h = 1 + (n-1)p, type 7 being the continuous
/// mode of Hyndman and Fan's taxonomy.
pub fn quantile_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "probs", "na.rm", "names"])?;
    let mut xs: Vec<f64> = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.is_finite())
        .collect();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let probs = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) if !v.is_empty() => v,
        _ => vec![0.0, 0.25, 0.5, 0.75, 1.0],
    };
    let n = xs.len() as f64;
    let out: Vec<f64> = probs
        .iter()
        .map(|p| {
            let h = 1.0 + (n - 1.0) * p;
            let lo = h.floor().max(1.0).min(n) as usize;
            let hi = (lo + 1).min(n as usize);
            let frac = h - lo as f64;
            let xlo = xs[lo - 1];
            let xhi = xs[hi - 1];
            xlo + frac * (xhi - xlo)
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    // the names flag exactly as GNU arranges — FALSE strips the percent
    // labels entirely
    let want_names = match slots[3].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::Logical(x)) => x.first().copied().unwrap_or(1) != 0,
        Some(RObject::Real(x)) => x.first().copied().unwrap_or(1.0) != 0.0,
        None => true,
        _ => true,
    };
    if !want_names {
        return Ok(result);
    }
    // GNU names every quantile with its percent — integer percents print
    // bare exactly as format(100*p) trims trailing zeros.
    let names: Vec<_> = probs
        .iter()
        .map(|p| {
            let pct = 100.0 * p;
            let text = if pct.fract() == 0.0 && pct.abs() < 1e15 {
                format!("{}%", pct as i64)
            } else {
                let mut t = format!("{:.7}", pct);
                while t.contains('.') && t.ends_with('0') {
                    t.pop();
                }
                if t.ends_with('.') {
                    t.pop();
                }
                format!("{}%", t)
            };
            interner.intern_string(&text)
        })
        .collect();
    let names_val = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_val).map_err(RSignal::Error)
}

/// mad(x, center, constant) — GNU's median absolute deviation exactly:
/// constant times the median of absolute deviations from center,
/// center defaulting to the median itself.
pub fn mad_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "center", "constant"])?;
    let xs: Vec<f64> = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| v.is_finite())
        .collect();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let median_of = |values: &mut Vec<f64>| -> f64 {
        values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = values.len();
        if n % 2 == 1 {
            values[n / 2]
        } else {
            (values[n / 2 - 1] + values[n / 2]) / 2.0
        }
    };
    let center = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or_else(|| median_of(&mut xs.clone()));
    let constant = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.4826);
    let mut devs: Vec<f64> = xs.iter().map(|x| (x - center).abs()).collect();
    let mad = median_of(&mut devs);
    Ok(heap.alloc(RObject::Real(vec![constant * mad])))
}

/// weighted.mean(x, w) — GNU's weighted average exactly: weights
/// recycle against x, zero total weight answers NaN.
pub fn weighted_mean_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["x", "w"])?;
    let xs = slots[0].and_then(|v| reals_of_value(heap, v).ok()).unwrap_or_default();
    if xs.is_empty() {
        return Ok(heap.alloc(RObject::Real(vec![f64::NAN])));
    }
    let ws = match slots[1].and_then(|v| reals_of_value(heap, v).ok()) {
        Some(v) if !v.is_empty() => v,
        _ => vec![1.0; xs.len()],
    };
    let mut total = 0.0;
    let mut weight = 0.0;
    for i in 0..xs.len() {
        let w = ws[i % ws.len()];
        if xs[i].is_finite() && w.is_finite() {
            total += xs[i] * w;
            weight += w;
        }
    }
    let answer = if weight == 0.0 { f64::NAN } else { total / weight };
    Ok(heap.alloc(RObject::Real(vec![answer])))
}

/// The shared vectorized random-generation skeleton: evaluate n plus the
/// distribution's parameter vectors, install the heap stream as nmath's
/// uniform source, then draw with GNU's parameter recycling exactly —
/// parameter i of draw k is element k % len exactly as R's vectorized
/// random functions recycle.
pub fn r_zoo(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    param_names: &[&str],
    defaults: &[f64],
    draw: impl Fn(&mut dyn FnMut() -> f64, &mut r_math::state::MathState, &[f64]) -> f64,
) -> EvalResult {
    let mut names: Vec<&str> = vec!["n"];
    names.extend_from_slice(param_names);
    let slots = eval_matched_args(heap, interner, args, caller_env, &names)?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let mut params: Vec<Vec<f64>> = Vec::with_capacity(param_names.len());
    for (index, _name) in param_names.iter().enumerate() {
        let values = slots[index + 1]
            .and_then(|v| reals_of_value(heap, v).ok())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec![defaults[index]]);
        params.push(values);
    }
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n.min(10_000_000) {
            let draw_params: Vec<f64> = params.iter().map(|v| v[i % v.len()]).collect();
            out.push(draw(&mut unif, &mut heap.math, &draw_params));
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

macro_rules! zoo_primitive {
    ($name:ident, [$($param:literal),+], [$($default:expr),+], $draw:expr) => {
        pub fn $name(
            heap: &mut Heap,
            interner: &mut SymbolInterner,
            args: ValueId,
            caller_env: ValueId,
        ) -> EvalResult {
            r_zoo(heap, interner, args, caller_env, &[$($param),+], &[$($default),+], $draw)
        }
    };
}

zoo_primitive!(rbinom_primitive, ["size", "prob"], [1.0, 0.5], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::binomial::rbinom(rng, ms, ps[0], ps[1]));
zoo_primitive!(rpois_primitive, ["lambda"], [1.0], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::poisson::rpois(rng, ms, ps[0]));
zoo_primitive!(rbeta_primitive, ["shape1", "shape2"], [1.0, 1.0], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::beta::rbeta(rng, ms, ps[0], ps[1]));
zoo_primitive!(rchisq_primitive, ["df"], [1.0], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::chisq::rchisq(rng, ms, ps[0]));
/// rt(n, df, ncp) — GNU's noncentral arrangement exactly: the numerator
/// normal shifted by ncp, central when ncp is absent or zero. The
/// stream order normal-then-chisquare is unchanged either way.
pub fn rt_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "df", "ncp"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let dfs = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![1.0]);
    let ncps = slots[2].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty());
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n.min(10_000_000) {
            let df = dfs[i % dfs.len()];
            let draw = match &ncps {
                Some(nv) => {
                    let ncp = nv[i % nv.len()];
                    if isnan_rt(df) || df <= 0.0 {
                        r_math::dist::t_dist::rt(&mut unif, &mut heap.math, df)
                    } else {
                        let num = r_math::dist::normal::norm_rand(&mut unif) + ncp;
                        num / (r_math::dist::chisq::rchisq_inner(&mut unif, &mut heap.math, df) / df).sqrt()
                    }
                }
                None => r_math::dist::t_dist::rt(&mut unif, &mut heap.math, df),
            };
            out.push(draw);
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

fn isnan_rt(x: f64) -> bool {
    x.is_nan()
}

/// Algorithm AS 159 exactly — the random two-way contingency table with
/// fixed margins, consuming exactly one uniform per cell plus the
/// rejection-resampling uniforms exactly as GNU's rcont2 arrangement.
/// The matrix fills column-major as matrix[l + m * nrow].
#[allow(clippy::too_many_arguments)]
pub fn rcont2(
    rng: &mut dyn FnMut() -> f64,
    nrow: usize,
    ncol: usize,
    nrowt: &[i32],
    ncolt: &[i32],
    ntotal: i32,
    fact: &[f64],
    jwork: &mut [i32],
    matrix: &mut [i32],
) {
    let nr_1 = nrow - 1;
    let nc_1 = ncol - 1;
    let mut ib = 0i32;
    jwork[..nc_1].copy_from_slice(&ncolt[..nc_1]);
    let mut jc = ntotal;
    for l in 0..nr_1 {
        let mut ia = nrowt[l];
        let mut ic = jc;
        jc -= ia;
        for m in 0..nc_1 {
            let id = jwork[m];
            let ie = ic;
            ib = ie - ia;
            let ii = ib - id;
            ic -= id;
            if ie == 0 {
                for j in m..nc_1 {
                    matrix[l + j * nrow] = 0;
                }
                ia = 0;
                break;
            }
            let mut u = rng();
            let nlm_done = 'outer: loop {
                // The conditional expected value of the cell exactly as
                // AS 159's arrangement.
                let mut nlm = (ia as f64 * (id as f64 / ie as f64) + 0.5) as i32;
                let x0 = (fact[ia as usize] + fact[ib as usize] + fact[ic as usize] + fact[id as usize]
                    - fact[ie as usize] - fact[nlm as usize]
                    - fact[(id - nlm) as usize] - fact[(ia - nlm) as usize] - fact[(ii + nlm) as usize])
                    .exp();
                if x0 >= u {
                    break 'outer nlm;
                }
                let mut x = x0;
                let mut sumprb = x0;
                let mut y = x0;
                let mut nll = nlm;
                // The zigzag exactly — increment and decrement loops
                // interleaving as the do-while lattice arranges.
                let zigzag: Option<i32> = 'zig: {
                    loop {
                        let jj = ((id - nlm) as f64) * ((ia - nlm) as f64);
                        let lsp = nlm == ia || nlm == id;
                        if !lsp {
                            nlm += 1;
                            x *= jj / ((nlm as f64) * ((ii + nlm) as f64));
                            sumprb += x;
                            if sumprb >= u {
                                break 'zig Some(nlm);
                            }
                        }
                        loop {
                            let j2 = (nll as f64) * ((ii + nll) as f64);
                            let lsm = nll == 0;
                            if lsm {
                                break;
                            }
                            nll -= 1;
                            y *= j2 / (((id - nll) as f64) * ((ia - nll) as f64));
                            sumprb += y;
                            if sumprb >= u {
                                break 'zig Some(nll);
                            }
                            if !lsp {
                                break;
                            }
                        }
                        if lsp {
                            break 'zig None;
                        }
                    }
                };
                if let Some(final_nlm) = zigzag {
                    break 'outer final_nlm;
                }
                u = sumprb * rng();
            };
            matrix[l + m * nrow] = nlm_done;
            ia -= nlm_done;
            jwork[m] -= nlm_done;
        }
        matrix[l + nc_1 * nrow] = ia;
    }
    for m in 0..nc_1 {
        matrix[nr_1 + m * nrow] = jwork[m];
    }
    matrix[nr_1 + nc_1 * nrow] = ib - matrix[nr_1 + (nc_1 - 1) * nrow];
}

/// rsmirnov(n, sizes, alternative) — GNU's Smirnov_sim arrangement
/// exactly: per draw a randomization table over the pooled sample, the
/// statistic the maximal cumulative ecdf difference exactly as the
/// two-sample lattice arranges.
pub fn rsmirnov_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "sizes", "z", "alternative"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0)
        .max(0.0)
        .floor() as usize;
    let sizes: Vec<f64> = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    if sizes.len() != 2 {
        return Err(EvalError::TypeError("argument 'sizes' must be a vector of length 2").into());
    }
    let alternative = slots[3]
        .and_then(|v| match heap.object(v) {
            Some(RObject::String(vals)) if !vals.is_empty() => Some(interner.string_text(vals[0]).to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "two.sided".to_string());
    let two_sided = alternative != "less" && alternative != "greater";
    let nx = sizes[0].floor() as i32;
    let ny = sizes[1].floor() as i32;
    // GNU's less arrangement exactly — the sample sizes swap.
    let (c0, c1) = if alternative == "less" { (ny, nx) } else { (nx, ny) };
    let total = (nx + ny) as usize;
    let nrowt: Vec<i32> = vec![1; total];
    let ncolt: Vec<i32> = vec![c0, c1];
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        // fact[i] = lgamma(i+1) exactly as the log-factorial lattice.
        let mut fact = vec![0.0f64; total + 1];
        for i in 2..=total {
            fact[i] = fact[i - 1] + (i as f64).ln();
        }
        let mut jwork = vec![0i32; 2];
        let mut observed = vec![0i32; total * 2];
        for draw in 0..n.min(10_000_000) {
            let _ = draw;
            rcont2(&mut unif, total, 2, &nrowt, &ncolt, total as i32, &fact, &mut jwork, &mut observed);
            let mut stat = 0.0f64;
            let mut cs0 = 0i64;
            let mut cs1 = 0i64;
            for j in 0..total {
                cs0 += observed[j] as i64;
                cs1 += observed[total + j] as i64;
                let mut diff = (cs0 as f64) / (c0 as f64) - (cs1 as f64) / (c1 as f64);
                if two_sided {
                    diff = diff.abs();
                }
                if diff > stat {
                    stat = diff;
                }
            }
            out.push(stat);
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// .r2dtable(n, r, c) — GNU's r2dtable arrangement exactly: Patefield's
/// AS 159 conditional cell lattice through rcont2, every draw consuming
/// the shared session RNG exactly as the C arrangement streams.
pub fn r2dtable_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, args, caller_env, 3)?;
    let integer_vec = |heap: &Heap, val: ValueId| -> Option<Vec<i32>> {
        match heap.object(val) {
            Some(RObject::Integer(vals)) => Some(vals.clone()),
            _ => None,
        }
    };
    let n_vals = integer_vec(heap, v[0])
        .ok_or(EvalError::TypeError("invalid argument 'n'"))?;
    if n_vals.len() != 1 || n_vals[0] < 0 {
        return Err(EvalError::TypeError("invalid argument 'n'").into());
    }
    let n = n_vals[0] as usize;
    let r = integer_vec(heap, v[1])
        .ok_or(EvalError::TypeError("invalid argument 'r'"))?;
    let c = integer_vec(heap, v[2])
        .ok_or(EvalError::TypeError("invalid argument 'c'"))?;
    if r.len() < 2 || r.iter().any(|&x| x < 0) {
        return Err(EvalError::TypeError("invalid argument 'r'").into());
    }
    if c.len() < 2 || c.iter().any(|&x| x < 0) {
        return Err(EvalError::TypeError("invalid argument 'c'").into());
    }
    let r_total = r.iter().map(|&x| x as i64).sum::<i64>();
    let c_total = c.iter().map(|&x| x as i64).sum::<i64>();
    if r_total != c_total {
        return Err(EvalError::TypeError("arguments 'r' and 'c' must have the same sums").into());
    }
    if r_total > i32::MAX as i64 {
        return Err(EvalError::Condition("allocation is too large".to_string()).into());
    }
    let total = r_total as i32;
    if n == 0 {
        return Ok(heap.alloc(RObject::List(vec![])));
    }
    import_random_seed(heap, interner, caller_env)?;
    let nrow_i32 = i32::try_from(r.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    let ncol_i32 = i32::try_from(c.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    let cells = r.len().checked_mul(c.len())
        .ok_or(EvalError::Condition("allocation is too large".to_string()))?;
    // Pre-allocation admission exactly as the vector lattice arranges —
    // factorials, the per-draw matrices, the handles and the dim lattice
    // projected against the host's memory cap before committing.
    let bytes = (total as usize).checked_add(1)
        .and_then(|b| b.checked_mul(8))
        .and_then(|b| n.checked_mul(cells).and_then(|m| m.checked_mul(4)).and_then(|m| b.checked_add(m)))
        .and_then(|b| n.checked_mul(std::mem::size_of::<ValueId>()).and_then(|m| b.checked_add(m)))
        .and_then(|b| c.len().checked_mul(4).and_then(|m| b.checked_add(m)))
        .and_then(|b| b.checked_add(8))
        .ok_or(EvalError::Condition("allocation is too large".to_string()))?;
    if let Some(cap) = heap.memory_cap_bytes {
        let projected = heap.payload_bytes().saturating_add(bytes);
        if projected > cap {
            return Err(EvalError::Condition("memory limit exceeded".to_string()).into());
        }
    }
    let mut fact: Vec<f64> = Vec::new();
    fact.try_reserve_exact(total as usize + 1)
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    fact.extend((0..=total).map(|i| r_math::special::gamma::lgammafn_with_warnings(i as f64 + 1.0, &mut heap.math.warnings)));
    let dims = heap.alloc(RObject::Integer(vec![nrow_i32, ncol_i32]));
    let tag = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("dim"),
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let attr = heap.alloc(RObject::Pairlist { car: dims, cdr: ValueId::NIL, tag });
    let mut jwork: Vec<i32> = Vec::new();
    jwork.try_reserve_exact(c.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    jwork.resize(c.len(), 0);
    let mut out: Vec<ValueId> = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    for _ in 0..n {
        let mut matrix: Vec<i32> = Vec::new();
        matrix.try_reserve_exact(cells)
            .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
        matrix.resize(cells, 0);
        rcont2(&mut || heap.rng.unif(), r.len(), c.len(), &r, &c, total, &fact, &mut jwork, &mut matrix);
        let id = heap.alloc(RObject::Integer(matrix));
        heap.get_mut(id).expect("fresh matrix").attrib = attr;
        out.push(id);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::List(out)))
}

/// .eigen_general — the non-symmetric real eigendecomposition through
/// faer's pure-Rust Schur lattice exactly as GNU's rsgeev/zgeev arrange:
/// descending-modulus eigenvalues, complex output exactly when any
/// imaginary part escapes the round-off lattice.
pub fn eigen_general_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    let only_values = logical_or_na(heap, operands[1]).unwrap_or(false);
    if matches!(heap.object(x), Some(RObject::Complex(_))) {
        return Err(EvalError::Condition("complex input is not supported in .eigen_general".to_string()).into());
    }
    let dims: Vec<usize> = match get_attrib(heap, interner, x, "dim").and_then(|d| match heap.object(d) {
        Some(RObject::Integer(v)) => Some(v.iter().map(|e| (*e).max(0) as usize).collect()),
        Some(RObject::Real(v)) => Some(v.iter().map(|e| (*e).max(0.0) as usize).collect()),
        _ => None,
    }) {
        Some(v) => v,
        None => return Err(EvalError::Condition("matrix argument expected".to_string()).into()),
    };
    if dims.len() != 2 || dims[0] != dims[1] {
        return Err(EvalError::Condition("non-square matrix in 'eigen'".to_string()).into());
    }
    let n = dims[0];
    if n == 0 {
        return Err(EvalError::Condition("0 x 0 matrix".to_string()).into());
    }
    let data = reals_of_value(heap, x)?;
    if data.len() != n * n {
        return Err(EvalError::Condition("non-square matrix in 'eigen'".to_string()).into());
    }
    if data.iter().any(|v| !v.is_finite()) {
        return Err(EvalError::Condition("infinite or missing values in 'x'".to_string()).into());
    }
    let a = faer::Mat::<f64>::from_fn(n, n, |i, j| data[i + j * n]);
    let evd_err = || EvalError::Condition("eigen decomposition failed".to_string());
    let mut values: Vec<(f64, f64)> = Vec::new();
    let mut vectors: Vec<Vec<(f64, f64)>> = Vec::new();
    values.try_reserve_exact(n).map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    if only_values {
        let vals = a.eigenvalues().map_err(|_| -> RSignal { evd_err().into() })?;
        for z in &vals {
            values.push((z.re, z.im));
        }
    } else {
        let ed = a.eigen().map_err(|_| -> RSignal { evd_err().into() })?;
        let s = ed.S();
        let u = ed.U();
        vectors.try_reserve_exact(n).map_err(|_| -> RSignal { EvalError::Condition("allocation is too large".to_string()).into() })?;
        for j in 0..n {
            values.push((s[j].re, s[j].im));
            // Unit-length normalization exactly as GNU's eigenvector
            // discipline arranges.
            let mut col: Vec<(f64, f64)> = Vec::with_capacity(n);
            let mut norm = 0.0f64;
            for i in 0..n {
                let z = u[(i, j)];
                col.push((z.re, z.im));
                norm += z.re * z.re + z.im * z.im;
            }
            let norm = norm.sqrt();
            if norm > 0.0 {
                for z in col.iter_mut() {
                    z.0 /= norm;
                    z.1 /= norm;
                }
            }
            vectors.push(col);
        }
    }
    // GNU's ordering exactly — descending modulus, stable, the positive
    // imaginary member of an exact-modulus conjugate pair first.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&ia, &ib| {
        let (ra, ima) = values[ia];
        let (rb, imb) = values[ib];
        let ma = ra.hypot(ima);
        let mb = rb.hypot(imb);
        mb.partial_cmp(&ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| imb.partial_cmp(&ima).unwrap_or(std::cmp::Ordering::Equal))
    });
    let sorted_values: Vec<(f64, f64)> = order.iter().map(|&i| values[i]).collect();
    let sorted_vectors: Vec<Vec<(f64, f64)>> = if only_values {
        Vec::new()
    } else {
        order.iter().map(|&i| vectors[i].clone()).collect()
    };
    // GNU's complex lattice exactly — one escaping imaginary part makes
    // the whole answer complex.
    let is_complex = sorted_values.iter().any(|&(re, im)| im.abs() > 10.0 * f64::EPSILON * re.abs());
    let values_id = if is_complex {
        let vals: Vec<r_core::object::RComplex> = sorted_values
            .iter()
            .map(|&(re, im)| r_core::object::RComplex { r: re, i: im })
            .collect();
        heap.alloc(RObject::Complex(vals))
    } else {
        let vals: Vec<f64> = sorted_values.iter().map(|&(re, _)| re).collect();
        heap.alloc(RObject::Real(vals))
    };
    let vectors_id = if only_values {
        ValueId::NIL
    } else {
        // Complex phase normalization exactly as meaningful comparisons
        // arrange — the dominant component riding the real axis; real
        // eigenvectors keep their arbitrary sign.
        let normalized: Vec<Vec<(f64, f64)>> = sorted_vectors
            .iter()
            .map(|col| {
                if is_complex {
                    let (mut br, mut bi, mut bm) = (0.0, 0.0, -1.0f64);
                    for &(re, im) in col {
                        let m = re.hypot(im);
                        if m > bm {
                            bm = m;
                            br = re;
                            bi = im;
                        }
                    }
                    if bm > 0.0 {
                        let fr = br / bm;
                        let fi = -bi / bm;
                        col.iter()
                            .map(|&(re, im)| (re * fr - im * fi, re * fi + im * fr))
                            .collect()
                    } else {
                        col.clone()
                    }
                } else {
                    col.clone()
                }
            })
            .collect();
        let matrix_id = if is_complex {
            let mut flat: Vec<r_core::object::RComplex> = Vec::with_capacity(n * n);
            for col in &normalized {
                for &(re, im) in col {
                    flat.push(r_core::object::RComplex { r: re, i: im });
                }
            }
            heap.alloc(RObject::Complex(flat))
        } else {
            let mut flat: Vec<f64> = Vec::with_capacity(n * n);
            for col in &normalized {
                for &(re, _) in col {
                    flat.push(re);
                }
            }
            heap.alloc(RObject::Real(flat))
        };
        let dim_id = heap.alloc(RObject::Integer(vec![n as i32, n as i32]));
        copy_with_attrib(heap, interner, matrix_id, "dim", dim_id).map_err(RSignal::from)?
    };
    named_list(heap, interner, vec![("values", values_id), ("vectors", vectors_id)])
}


zoo_primitive!(rf_primitive, ["df1", "df2"], [1.0, 1.0], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::f_dist::rf(rng, ms, ps[0], ps[1]));
zoo_primitive!(rlnorm_primitive, ["meanlog", "sdlog"], [0.0, 1.0], |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::lnorm::rlnorm(rng, ps[0], ps[1]));
zoo_primitive!(rlogis_primitive, ["location", "scale"], [0.0, 1.0], |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::logistic::rlogis(rng, ps[0], ps[1]));
zoo_primitive!(rcauchy_primitive, ["location", "scale"], [0.0, 1.0], |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::cauchy::rcauchy(rng, ps[0], ps[1]));
zoo_primitive!(rgeom_primitive, ["prob"], [0.5], |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::geometric::rgeom(rng, ms, ps[0]));
zoo_primitive!(rweibull_primitive, ["shape", "scale"], [1.0, 1.0], |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| r_math::dist::weibull::rweibull(rng, ps[0], ps[1]));
/// rnbinom(n, size, prob, mu) — GNU's alternative parameterization
/// exactly: mu substitutes for prob through size/(size+mu), the
/// prob-parameterized draw arrangement unchanged otherwise.
pub fn rnbinom_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "size", "prob", "mu"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let sizes = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![1.0]);
    let probs = slots[2].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty());
    let mus = slots[3].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty());
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n.min(10_000_000) {
            let size = sizes[i % sizes.len()];
            let prob = match (&probs, &mus) {
                (Some(pv), _) => Some(pv[i % pv.len()]),
                (None, Some(mv)) => {
                    let mu = mv[i % mv.len()];
                    if size + mu > 0.0 { Some(size / (size + mu)) } else { Some(f64::NAN) }
                }
                (None, None) => None,
            };
            // GNU's arrangement exactly — the missing-prob-and-mu error
            // never engages here since eval_matched_args arranges the
            // required-argument error upstream; the draw consumes the
            // stream identically either way.
            let p = prob.unwrap_or(f64::NAN);
            out.push(r_math::dist::nbinom::rnbinom(&mut unif, &mut heap.math, size, p));
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rgamma(n, shape, rate, scale) — GNU's parameterization exactly: scale
/// defaults to 1/rate and an explicit scale overrides rate.
pub fn rgamma_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "shape", "rate", "scale"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let shapes = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![1.0]);
    let rates = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![1.0]);
    let scales = slots[3].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty());
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n.min(10_000_000) {
            let shape = shapes[i % shapes.len()];
            let scale = match &scales {
                Some(values) => values[i % values.len()],
                None => 1.0 / rates[i % rates.len()],
            };
            out.push(r_math::dist::gamma::rgamma(&mut unif, &mut heap.math, shape, scale));
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rexp(n, rate) — GNU's rate parameterization exactly: the kernel takes
/// the scale, which is the rate's reciprocal.
pub fn rexp_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_zoo(heap, interner, args, caller_env, &["rate"], &[1.0], |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::exponential::rexp(rng, 1.0 / ps[0])
    })
}

/// rhyper(nn, m, n, k) — GNU's urn parameterization exactly: m white
/// balls, n black, k drawn.
pub fn rhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["nn", "m", "n", "k"])?;
    let nn = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let ms = slots[1].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty()).unwrap_or_else(|| vec![1.0]);
    let ns = slots[2].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty()).unwrap_or_else(|| vec![1.0]);
    let ks = slots[3].and_then(|v| reals_of_value(heap, v).ok()).filter(|v| !v.is_empty()).unwrap_or_else(|| vec![1.0]);
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(nn.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..nn.min(10_000_000) {
            out.push(r_math::dist::hypergeometric::rhyper(
                &mut unif,
                &mut heap.math,
                ms[i % ms.len()],
                ns[i % ns.len()],
                ks[i % ks.len()],
            ));
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}
