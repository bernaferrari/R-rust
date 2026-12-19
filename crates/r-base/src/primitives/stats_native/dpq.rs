//! Registered `dpq` distribution adapters matching GNU's `CALLDEF_MATH` wrappers.

use super::super::*;

/// Registered dpq distribution routines matching GNU's CALLDEF_MATH-generated
/// wrappers: numeric arguments are coerced elementwise, parameters recycle
/// to the longest operand, and tail/log flags read their first element as
/// scalar logicals.
pub(in crate::primitives) enum DpqEntry {
    D1(fn(f64, f64, i32) -> f64),
    D2(fn(f64, f64, f64, i32) -> f64),
    D3(fn(f64, f64, f64, f64, i32) -> f64),
    Pq1(fn(f64, f64, i32, i32) -> f64),
    Pq2(fn(f64, f64, f64, i32, i32) -> f64),
    /// Warning-collecting variants routing MATHLIB_WARNING through the session
    /// warning queue instead of standalone libRmath stderr printing.
    D1w(fn(f64, f64, bool, &mut r_math::error::WarningSink) -> f64),
    D2w(fn(f64, f64, f64, bool, &mut r_math::error::WarningSink) -> f64),
    D3w(fn(f64, f64, f64, f64, bool, &mut r_math::error::WarningSink) -> f64),
    Pq1w(fn(f64, f64, bool, bool, &mut r_math::error::WarningSink) -> f64),
    Pq2w(fn(f64, f64, f64, bool, bool, &mut r_math::error::WarningSink) -> f64),
    Pq3w(fn(f64, f64, f64, f64, bool, bool, &mut r_math::error::WarningSink) -> f64),
    /// Stateful variants threading the session MathState exactly as GNU's
    /// persistent enumeration caches arrange.
    Ds1(fn(&mut r_math::state::MathState, f64, f64, i32) -> f64),
    Ds2(fn(&mut r_math::state::MathState, f64, f64, f64, i32) -> f64),
    Pqs1(fn(&mut r_math::state::MathState, f64, f64, i32, i32) -> f64),
    Pqs2(fn(&mut r_math::state::MathState, f64, f64, f64, i32, i32) -> f64),
}

pub(in crate::primitives) fn dpq_entry_for(symbol: &str) -> Option<DpqEntry> {
    use DpqEntry::*;
    use r_math::dist::{
        beta, binomial, cauchy, chisq, exponential, f_dist, gamma, geometric, hypergeometric,
        lnorm, logistic, nbeta, nbinom, nchisq, nf_dist, normal, nt_dist, poisson, signrank,
        t_dist, tukey, uniform, weibull, wilcox,
    };
    Some(match symbol {
        "dnorm" => D2(normal::dnorm),
        "dlnorm" => D2(lnorm::dlnorm),
        "dlogis" => D2(logistic::dlogis),
        "dcauchy" => D2(cauchy::dcauchy),
        "dunif" => D2(uniform::dunif),
        "dweibull" => D2(weibull::dweibull),
        "dgamma" => D2(gamma::dgamma),
        "dbeta" => D2(beta::dbeta),
        "df" => D2(f_dist::df),
        "dbinom" => D2w(binomial::dbinom_inner_with_warnings),
        "dnbinom" => D2w(nbinom::dnbinom_inner_with_warnings),
        "dnbinom_mu" => D2w(nbinom::dnbinom_mu_inner_with_warnings),
        "dwilcox" => Ds2(wilcox::dwilcox),
        "dnchisq" => D2(nchisq::dnchisq),
        "dnt" => D2w(nt_dist::dnt_inner_with_warnings),
        "dexp" => D1(exponential::dexp),
        "dchisq" => D1(chisq::dchisq),
        "dt" => D1(t_dist::dt),
        "dpois" => D1w(poisson::dpois_inner_with_warnings),
        "dgeom" => D1w(geometric::dgeom_inner_with_warnings),
        "dsignrank" => Ds1(signrank::dsignrank),
        "dhyper" => D3w(hypergeometric::dhyper_inner_with_warnings),
        "dnbeta" => D3(nbeta::dnbeta),
        "dnf" => D3w(nf_dist::dnf_inner_with_warnings),
        "pnorm" => Pq2(normal::pnorm),
        "qnorm" => Pq2(normal::qnorm),
        "plnorm" => Pq2(lnorm::plnorm),
        "qlnorm" => Pq2(lnorm::qlnorm),
        "plogis" => Pq2(logistic::plogis),
        "qlogis" => Pq2(logistic::qlogis),
        "pcauchy" => Pq2(cauchy::pcauchy),
        "qcauchy" => Pq2(cauchy::qcauchy),
        "punif" => Pq2(uniform::punif),
        "qunif" => Pq2(uniform::qunif),
        "pweibull" => Pq2(weibull::pweibull),
        "qweibull" => Pq2(weibull::qweibull),
        "pgamma" => Pq2(gamma::pgamma),
        "qgamma" => Pq2(gamma::qgamma),
        "pbeta" => Pq2w(beta::pbeta_inner_with_warnings),
        "qbeta" => Pq2w(beta::qbeta_inner_with_warnings),
        "pf" => Pq2w(f_dist::pf_inner_with_warnings),
        "qf" => Pq2w(f_dist::qf_inner_with_warnings),
        "pbinom" => Pq2w(binomial::pbinom_inner_with_warnings),
        "qbinom" => Pq2w(binomial::qbinom_inner_with_warnings),
        "pnbinom" => Pq2w(nbinom::pnbinom_inner_with_warnings),
        "qnbinom" => Pq2w(nbinom::qnbinom_inner_with_warnings),
        "pnbinom_mu" => Pq2w(nbinom::pnbinom_mu_inner_with_warnings),
        "qnbinom_mu" => Pq2w(nbinom::qnbinom_mu_inner_with_warnings),
        "pwilcox" => Pqs2(wilcox::pwilcox),
        "qwilcox" => Pqs2(wilcox::qwilcox),
        "psignrank" => Pqs1(signrank::psignrank),
        "qsignrank" => Pqs1(signrank::qsignrank),
        "pnchisq" => Pq2w(nchisq::pnchisq_inner_with_warnings),
        "qnchisq" => Pq2w(nchisq::qnchisq_inner_with_warnings),
        "pnt" => Pq2w(nt_dist::pnt_inner_with_warnings),
        "qnt" => Pq2w(nt_dist::qnt_inner_with_warnings),
        "pexp" => Pq1(exponential::pexp),
        "qexp" => Pq1(exponential::qexp),
        "pchisq" => Pq1(chisq::pchisq),
        "qchisq" => Pq1(chisq::qchisq),
        "pt" => Pq1w(t_dist::pt_inner_with_warnings),
        "qt" => Pq1w(t_dist::qt_inner_with_warnings),
        "ppois" => Pq1w(poisson::ppois_inner_with_warnings),
        "qpois" => Pq1w(poisson::qpois_inner_with_warnings),
        "pgeom" => Pq1(geometric::pgeom),
        "qgeom" => Pq1(geometric::qgeom),
        "phyper" => Pq3w(hypergeometric::phyper_inner_with_warnings),
        "qhyper" => Pq3w(hypergeometric::qhyper_inner_with_warnings),
        "pnbeta" => Pq3w(nbeta::pnbeta_inner_with_warnings),
        "qnbeta" => Pq3w(nbeta::qnbeta_inner_with_warnings),
        "pnf" => Pq3w(nf_dist::pnf_inner_with_warnings),
        "qnf" => Pq3w(nf_dist::qnf_inner_with_warnings),
        "ptukey" => Pq3w(tukey::ptukey_inner_with_warnings),
        "qtukey" => Pq3w(tukey::qtukey_inner_with_warnings),
        _ => return None,
    })
}

fn coerce_real_column(heap: &Heap, value: ValueId) -> Result<Vec<f64>, ()> {
    match heap.object(value) {
        Some(RObject::Real(items)) => Ok(items.clone()),
        Some(RObject::Integer(items)) => Ok(items
            .iter()
            .map(|item| {
                if *item == i32::MIN {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    *item as f64
                }
            })
            .collect()),
        Some(RObject::Logical(items)) => Ok(items
            .iter()
            .map(|item| {
                if *item == i32::MIN {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    *item as f64
                }
            })
            .collect()),
        _ => Err(()),
    }
}

fn scalar_logical_flag(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Logical(items)) => items.first().copied().unwrap_or(0),
        Some(RObject::Integer(items)) => items.first().copied().unwrap_or(0),
        Some(RObject::Real(items)) => items
            .first()
            .map(|item| if *item == 0.0 { 0 } else { 1 })
            .unwrap_or(0),
        _ => 0,
    }
}

/// Vectorized adapter for the registered dpq symbols exactly as GNU's
/// generated math wrappers arrange.
pub(in crate::primitives) fn dpq_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    entry: DpqEntry,
) -> EvalResult {
    let _ = interner;
    let (nparams, density) = match entry {
        DpqEntry::D1(_) | DpqEntry::D1w(_) => (1usize, true),
        DpqEntry::D2(_) | DpqEntry::D2w(_) => (2, true),
        DpqEntry::D3(_) | DpqEntry::D3w(_) => (3, true),
        DpqEntry::Pq1(_) | DpqEntry::Pq1w(_) => (1, false),
        DpqEntry::Pq2(_) | DpqEntry::Pq2w(_) => (2, false),
        DpqEntry::Pq3w(_) => (3, false),
        DpqEntry::Ds1(_) | DpqEntry::Pqs1(_) => (1, matches!(entry, DpqEntry::Ds1(_))),
        DpqEntry::Ds2(_) | DpqEntry::Pqs2(_) => (2, matches!(entry, DpqEntry::Ds2(_))),
    };
    let expected = 1 + nparams + if density { 1 } else { 2 };
    if values.len() != expected {
        return Err(EvalError::Condition(format!("dpq entry expects {expected} arguments")).into());
    }
    let mut cols: Vec<Vec<f64>> = Vec::with_capacity(1 + nparams);
    for value in &values[..1 + nparams] {
        match coerce_real_column(heap, *value) {
            Ok(col) => cols.push(col),
            Err(()) => {
                return Err(EvalError::TypeError("non-numeric argument").into());
            }
        }
    }
    let flag_a = scalar_logical_flag(heap, values[1 + nparams]);
    let flag_b = if density {
        0
    } else {
        scalar_logical_flag(heap, values[2 + nparams])
    };
    // GNU SETUP_MathN: every parameter recycles against the longest
    // operand rather than truncating to x's length; any zero-length
    // operand makes the answer zero-length.
    if cols.iter().any(|col| col.is_empty()) {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let n = cols.iter().map(Vec::len).max().unwrap_or(0);
    if matches!(
        entry,
        DpqEntry::Ds1(_) | DpqEntry::Ds2(_) | DpqEntry::Pqs1(_) | DpqEntry::Pqs2(_)
    ) {
        heap.check_allocation(n, size_of::<f64>())?;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let mut produced_nan = false;
    for i in 0..n {
        let x = cols[0][i % cols[0].len()];
        let pick = |col: usize| cols[col][i % cols[col].len()];
        let input_nan = (0..=nparams).any(|col| pick(col).is_nan());
        // stats/src/arithmetic.c's if_NA_MathN_set: an NA operand answers
        // NA_real_ and any other NaN operand answers NaN, before the
        // density/distribution routine ever runs.
        if input_nan {
            let any_na = (0..=nparams).any(|col| r_core::object::is_na_real(pick(col)));
            out.push(if any_na {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                f64::NAN
            });
            continue;
        }
        let value = match entry {
            DpqEntry::D1(f) => f(x, pick(1), flag_a),
            DpqEntry::D2(f) => f(x, pick(1), pick(2), flag_a),
            DpqEntry::D3(f) => f(x, pick(1), pick(2), pick(3), flag_a),
            DpqEntry::Pq1(f) => f(x, pick(1), flag_a, flag_b),
            DpqEntry::Pq2(f) => f(x, pick(1), pick(2), flag_a, flag_b),
            DpqEntry::D1w(f) => f(x, pick(1), flag_a != 0, &mut heap.math.warnings),
            DpqEntry::D2w(f) => f(x, pick(1), pick(2), flag_a != 0, &mut heap.math.warnings),
            DpqEntry::D3w(f) => f(
                x,
                pick(1),
                pick(2),
                pick(3),
                flag_a != 0,
                &mut heap.math.warnings,
            ),
            DpqEntry::Pq1w(f) => f(
                x,
                pick(1),
                flag_a != 0,
                flag_b != 0,
                &mut heap.math.warnings,
            ),
            DpqEntry::Pq2w(f) => f(
                x,
                pick(1),
                pick(2),
                flag_a != 0,
                flag_b != 0,
                &mut heap.math.warnings,
            ),
            DpqEntry::Pq3w(f) => f(
                x,
                pick(1),
                pick(2),
                pick(3),
                flag_a != 0,
                flag_b != 0,
                &mut heap.math.warnings,
            ),
            DpqEntry::Ds1(f) => heap.rank_distribution(n, |math| f(math, x, pick(1), flag_a))?,
            DpqEntry::Ds2(f) => {
                heap.rank_distribution(n, |math| f(math, x, pick(1), pick(2), flag_a))?
            }
            DpqEntry::Pqs1(f) => {
                heap.rank_distribution(n, |math| f(math, x, pick(1), flag_a, flag_b))?
            }
            DpqEntry::Pqs2(f) => {
                heap.rank_distribution(n, |math| f(math, x, pick(1), pick(2), flag_a, flag_b))?
            }
        };
        if value.is_nan() && !input_nan {
            produced_nan = true;
        }
        out.push(value);
    }
    if produced_nan {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    let result = heap.alloc(RObject::Real(out));
    // FINISH_MathN copies attributes from the operand whose length is the
    // common recycled length; the conformance surface observes names.
    let mut result = result;
    for (index, col) in cols.iter().enumerate() {
        if col.len() == n
            && let Some(names) = get_attrib(heap, interner, values[index], "names")
        {
            result =
                copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)?;
            break;
        }
    }
    Ok(result)
}
