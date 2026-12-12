//! Registered stats/src/random.c random1, random2 and random3 entry points.
//! These take nmath parameters directly, before the R wrappers' defaults,
//! rate conversions and optional noncentrality arguments.

use super::*;
use r_core::altrep::{int_elt, real_elt, vector_len};
use r_core::object::{AltrepLogicalType, NA_INTEGER, NA_REAL_BITS};
use r_math::dist;

type Sample = fn(&mut r_core::rng::PureRng, &mut r_math::state::MathState, [f64; 3]) -> f64;

pub(in crate::primitives) fn dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    symbol: &str,
    args: &[ValueId],
    env: ValueId,
) -> Option<EvalResult> {
    // Select the kernel once per call. In particular, rnbinom_mu is
    // DEFRAND2_REAL even though rnbinom is DEFRAND2_INT.
    let (arity, integer, sample): (usize, bool, Sample) = match symbol {
        "rchisq" => (2, false, |r, m, [df, _, _]| dist::chisq::rchisq(r, m, df)),
        "rexp" => (2, false, |r, _, [scale, _, _]| {
            dist::exponential::rexp(r, scale)
        }),
        "rgeom" => (2, true, |r, m, [p, _, _]| dist::geometric::rgeom(r, m, p)),
        "rpois" => (2, true, |r, m, [mu, _, _]| dist::poisson::rpois(r, m, mu)),
        "rt" => (2, false, |r, m, [df, _, _]| dist::t_dist::rt(r, m, df)),
        "rbeta" => (3, false, |r, m, [a, b, _]| {
            dist::beta::rbeta(&mut || r.unif(), m, a, b)
        }),
        "rbinom" => (3, true, |r, m, [n, p, _]| {
            dist::binomial::rbinom(&mut || r.unif(), m, n, p)
        }),
        "rcauchy" => (3, false, |r, _, [a, b, _]| {
            dist::cauchy::rcauchy(&mut || r.unif(), a, b)
        }),
        "rf" => (3, false, |r, m, [a, b, _]| dist::f_dist::rf(r, m, a, b)),
        "rgamma" => (3, false, |r, m, [shape, scale, _]| {
            dist::gamma::rgamma(r, m, shape, scale)
        }),
        "rlnorm" => (3, false, |r, _, [mu, sd, _]| dist::lnorm::rlnorm(r, mu, sd)),
        "rlogis" => (3, false, |r, _, [a, b, _]| {
            dist::logistic::rlogis(&mut || r.unif(), a, b)
        }),
        "rnbinom" => (3, true, |r, m, [n, p, _]| dist::nbinom::rnbinom(r, m, n, p)),
        "rnbinom_mu" => (3, false, |r, m, [n, mu, _]| {
            dist::nbinom::rnbinom_mu(r, m, n, mu)
        }),
        "rnchisq" => (3, false, |r, m, [df, ncp, _]| {
            dist::nchisq::rnchisq(r, m, df, ncp)
        }),
        "rnorm" => (3, false, |r, _, [mu, sd, _]| dist::normal::rnorm(r, mu, sd)),
        "runif" => (3, false, |r, _, [a, b, _]| {
            dist::uniform::runif(&mut || r.unif(), a, b)
        }),
        "rweibull" => (3, false, |r, _, [a, b, _]| {
            dist::weibull::rweibull(&mut || r.unif(), a, b)
        }),
        "rhyper" => (4, true, |r, m, [a, b, k]| {
            dist::hypergeometric::rhyper(&mut || r.unif(), m, a, b, k)
        }),
        _ => return None,
    };
    if args.len() != arity {
        return Some(Err(incorrect_foreign_count(symbol, args.len(), arity)));
    }
    Some(generate(heap, interner, env, args, integer, sample))
}

fn invalid() -> EvalError {
    EvalError::TypeError("invalid arguments")
}

fn result_length(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    n: ValueId,
) -> Result<usize, RSignal> {
    let len = heap.object(n).and_then(vector_len).ok_or_else(invalid)?;
    if len != 1 {
        return Ok(len);
    }
    let value = match heap.object(n) {
        Some(RObject::Raw(_)) => {
            return Err(EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into());
        }
        Some(RObject::String(_) | RObject::Complex(_)) => {
            let real = coercion::coerce_double(heap, interner, n, Some(env))?;
            first_real(heap, real).map_err(|_| invalid())?
        }
        _ => first_real(heap, n).map_err(|_| invalid())?,
    };
    // R_XLEN_T_MAX is 2^52 with long vectors; short-vector builds
    // require a signed integer result. Reject before the saturating cast.
    let max = if usize::BITS > 32 {
        (1_u64 << 52) as f64
    } else {
        i32::MAX as f64
    };
    if !(0.0..=max).contains(&value) {
        return Err(invalid().into());
    }
    Ok(value as usize)
}

fn parameter_length(
    heap: &Heap,
    interner: &SymbolInterner,
    id: ValueId,
) -> Result<usize, EvalError> {
    let obj = heap.object(id).ok_or_else(invalid)?;
    let integer = match obj {
        RObject::Altrep(provider) => match provider.logical_type() {
            AltrepLogicalType::Logical | AltrepLogicalType::Real => false,
            AltrepLogicalType::Integer => true,
            AltrepLogicalType::Unknown => return Err(invalid()),
        },
        RObject::Integer(_) => true,
        RObject::Real(_) | RObject::Logical(_) => false,
        _ => return Err(invalid()),
    };
    if integer && is_factor(heap, interner, id) {
        return Err(invalid());
    }
    vector_len(obj).ok_or_else(invalid)
}

fn parameter(heap: &Heap, id: ValueId, i: usize) -> Result<f64, EvalError> {
    let obj = heap.object(id).ok_or_else(invalid)?;
    if let Some(value) = real_elt(obj, i) {
        return Ok(value);
    }
    match int_elt(obj, i) {
        Some(NA_INTEGER) => Ok(f64::from_bits(NA_REAL_BITS)),
        Some(n) => Ok(f64::from(n)),
        None => Err(invalid()),
    }
}

fn buffer<T>(heap: &Heap, n: usize) -> Result<Vec<T>, EvalError> {
    heap.check_allocation(n, size_of::<T>())?;
    // Use the same fallback budget as the public vectorized generators.
    if n > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) / size_of::<T>() {
        return Err(EvalError::TypeError("allocation is too large"));
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok(values)
}

fn generate(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    args: &[ValueId],
    integer: bool,
    sample: Sample,
) -> EvalResult {
    let params = &args[1..];
    let mut lengths = [1; 3];
    for (slot, &value) in lengths.iter_mut().zip(params) {
        *slot = parameter_length(heap, interner, value)?;
    }
    let n = result_length(heap, interner, env, args[0])?;
    let empty = lengths.contains(&0);
    let mut out = if integer {
        let mut v = buffer(heap, n)?;
        if empty {
            v.resize(n, NA_INTEGER);
        }
        RObject::Integer(v)
    } else {
        let mut v = buffer(heap, n)?;
        if empty {
            v.resize(n, f64::from_bits(NA_REAL_BITS));
        }
        RObject::Real(v)
    };
    if n == 0 {
        return Ok(heap.alloc(out));
    }
    let mut warned = empty;
    if !empty {
        r_core::rng::import_random_seed(heap, interner)?;
        for i in 0..n {
            if i.is_multiple_of(512) {
                heap.check_numerical_limits()?;
            }
            let mut args = [0.; 3];
            for (j, &param) in params.iter().enumerate() {
                args[j] = parameter(heap, param, i % lengths[j])?;
            }
            let draw = sample(&mut heap.rng, &mut heap.math, args);
            warned |= draw.is_nan();
            if let RObject::Integer(ints) = &mut out {
                if draw.is_nan() {
                    ints.push(NA_INTEGER);
                    continue;
                }
                if draw > i32::MIN as f64 && draw <= i32::MAX as f64 {
                    ints.push(draw as i32);
                    continue;
                }
                // Promote on the first overflow. Earlier integer NAs become
                // NA_real_, while subsequent NaNs remain NaNs.
                heap.check_allocation(n, size_of::<i32>() + size_of::<f64>())?;
                let mut reals = buffer::<f64>(heap, n)?;
                reals.extend(ints.iter().map(|&v| {
                    if v == NA_INTEGER {
                        f64::from_bits(NA_REAL_BITS)
                    } else {
                        f64::from(v)
                    }
                }));
                out = RObject::Real(reals);
            }
            if let RObject::Real(x) = &mut out {
                x.push(draw);
            }
        }
    }
    let roots = heap.eval.eval_roots.frame();
    let result = roots.protect(heap.alloc(out));
    // GNU signals once, before PutRNGstate. A handler may inspect the
    // previous seed, run gc(), draw recursively, or abort the call.
    if warned {
        signal_warning(heap, interner, "NAs produced", env)?;
    }
    if !empty {
        r_core::rng::sync_random_seed(heap, interner);
    }
    Ok(result)
}
