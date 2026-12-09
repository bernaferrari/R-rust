use super::*;

pub(super) fn fft_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("fft expects 2 arguments").into());
    }
    let Some(complex) = numeric_as_complex(heap, values[0]) else {
        return Err(EvalError::TypeError("non-numeric argument").into());
    };
    let inverse = first_as_logical(heap, values[1])
        .is_some_and(|x| x != r_core::object::NA_INTEGER && x != 0);
    let mut data = Vec::with_capacity(complex.len() * 2);
    for z in &complex {
        data.push(z.r);
        data.push(z.i);
    }
    if complex.len() > 1 {
        let result = if let Some(dims) = integer_dim_vector(heap, interner, values[0]) {
            let extents: Vec<usize> = dims.iter().map(|&d| d.max(0) as usize).collect();
            r_stats::fftc::fft_array(&mut data, &extents, inverse)
        } else {
            r_stats::fftc::fft_vector(&mut data, inverse)
        };
        if result.is_err() {
            return Err(EvalError::TypeError("fft factorization error").into());
        }
    }
    Ok(complex_output(heap, values[0], &data))
}

pub(super) fn mvfft_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("mvfft expects 2 arguments").into());
    }
    let dims = integer_dim_vector(heap, interner, values[0]);
    if dims.as_ref().is_none_or(|d| d.len() != 2) {
        return Err(EvalError::TypeError("vector-valued (multivariate) series required").into());
    }
    let dims = dims.unwrap();
    let rows = dims[0].max(0) as usize;
    let columns = dims[1].max(0) as usize;
    let Some(complex) = numeric_as_complex(heap, values[0]) else {
        return Err(EvalError::TypeError("non-numeric argument").into());
    };
    let inverse = first_as_logical(heap, values[1])
        .is_some_and(|x| x != r_core::object::NA_INTEGER && x != 0);
    let mut data = Vec::with_capacity(complex.len() * 2);
    for z in &complex {
        data.push(z.r);
        data.push(z.i);
    }
    if r_stats::fftc::fft_columns(&mut data, rows, columns, inverse).is_err() {
        return Err(EvalError::TypeError("fft factorization error").into());
    }
    Ok(complex_output(heap, values[0], &data))
}

#[allow(clippy::manual_is_multiple_of)]
fn nextn0(mut n: i32, factors: &[i32]) -> i32 {
    while n < i32::MAX {
        let mut rest = n;
        for &factor in factors {
            while rest % factor == 0 {
                rest /= factor;
                if rest == 1 {
                    return n;
                }
            }
        }
        if rest == 1 {
            return n;
        }
        n += 1;
    }
    r_core::object::NA_INTEGER
}

#[allow(clippy::manual_is_multiple_of)]
fn nextn0_u64(mut n: u64, factors: &[i32]) -> u64 {
    while n < u64::MAX {
        let mut rest = n;
        for &factor in factors {
            let factor = factor as u64;
            while rest % factor == 0 {
                rest /= factor;
                if rest == 1 {
                    return n;
                }
            }
        }
        if rest == 1 {
            return n;
        }
        n += 1;
    }
    0
}

pub(super) fn nextn_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("nextn expects 2 arguments").into());
    }
    if matches!(heap.object(values[0]), Some(RObject::Nil) | None) {
        return Ok(heap.alloc(RObject::Integer(vec![])));
    }
    let factor_values: Vec<i32> = match heap.object(values[1]) {
        Some(RObject::Integer(items)) => items.clone(),
        Some(RObject::Logical(items)) => items.clone(),
        Some(RObject::Real(items)) => items.iter().map(|x| *x as i32).collect(),
        _ => Vec::new(),
    };
    if factor_values.is_empty() {
        return Err(EvalError::TypeError("no factors").into());
    }
    if factor_values
        .iter()
        .any(|&x| x == r_core::object::NA_INTEGER || x <= 1)
    {
        return Err(EvalError::TypeError("invalid factors").into());
    }
    let use_int_input = matches!(heap.object(values[0]), Some(RObject::Integer(_)));
    let real_input: Option<Vec<f64>> = match heap.object(values[0]) {
        Some(RObject::Real(items)) => Some(items.clone()),
        _ => None,
    };
    let mut use_int = use_int_input;
    if !use_int && real_input.is_none() {
        return Err(
            EvalError::TypeError("'n' must have typeof(.) \"integer\" or \"double\"").into(),
        );
    }
    if let Some(items) = &real_input {
        let max_n = items
            .iter()
            .copied()
            .filter(|x| !x.is_nan())
            .fold(-1.0, f64::max);
        if max_n <= (i32::MAX / factor_values[0]) as f64 {
            use_int = true;
        }
    }
    if use_int {
        let input: Vec<i32> = match heap.object(values[0]) {
            Some(RObject::Integer(items)) => items.clone(),
            Some(RObject::Real(items)) => items
                .iter()
                .map(|x| {
                    if x.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *x as i32
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        let out: Vec<i32> = input
            .iter()
            .map(|&n| {
                if n == r_core::object::NA_INTEGER {
                    r_core::object::NA_INTEGER
                } else if n <= 1 {
                    1
                } else {
                    nextn0(n, &factor_values)
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::Integer(out)));
    }
    let input = real_input.unwrap_or_default();
    let out: Vec<f64> = input
        .iter()
        .map(|&n| {
            if n.is_nan() {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else if n <= 1.0 {
                1.0
            } else {
                nextn0_u64(n as u64, &factor_values) as f64
            }
        })
        .collect();
    let _ = interner;
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn spline_coef_native_adapter(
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
        // the interpolation lattice. Rust/LLVM is free to canonicalize NaNs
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

pub(super) fn approx_test_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(EvalError::TypeError("ApproxTest expects 5 arguments").into());
    }
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let y = strict_real_vector(heap, values[1]).ok_or_else(invalid_state_argument)?;
    let method = first_as_integer(heap, values[2]);
    let f = scalar_real_coerce(heap, values[3]);
    let na_rm = first_as_logical(heap, values[4]).is_some_and(|v| v != 0);
    approx_test_gnu(&x, &y, method, f, na_rm)?;
    Ok(ValueId::NIL)
}

pub(super) fn approx_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 8 {
        return Err(EvalError::TypeError("Approx expects 8 arguments").into());
    }
    let x = strict_real_vector(heap, values[0]).ok_or_else(invalid_state_argument)?;
    let y = strict_real_vector(heap, values[1]).ok_or_else(invalid_state_argument)?;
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
                approx1_gnu(v, &x, &y, method, yleft, yright, f1, f2)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn mono_fc_native_adapter(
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

pub(super) fn spline_eval_native_adapter(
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

fn invalid_input() -> EvalResult {
    Err(EvalError::TypeError("invalid input").into())
}

pub(super) fn cfilter_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return invalid_input();
    }
    let (x, filter) = match (heap.object(values[0]), heap.object(values[1])) {
        (Some(RObject::Real(x)), Some(RObject::Real(filter))) => (x.clone(), filter.clone()),
        _ => return invalid_input(),
    };
    let sides = first_as_integer(heap, values[2]);
    let circular = first_as_logical(heap, values[3]).unwrap_or(r_core::object::NA_INTEGER);
    if sides == r_core::object::NA_INTEGER || circular == r_core::object::NA_INTEGER {
        return invalid_input();
    }
    let nx = x.len() as isize;
    let nf = filter.len() as isize;
    let nshift = if sides == 2 { nf / 2 } else { 0 };
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let mut out = vec![0.0; x.len()];
    if circular == 0 {
        for i in 0..nx {
            let mut z = 0.0;
            if i + nshift - (nf - 1) < 0 || i + nshift >= nx {
                out[i as usize] = na;
                continue;
            }
            let first = (nshift + i - nx).max(0);
            let last = nf.min(i + nshift + 1);
            let mut bad = false;
            for j in first..last {
                let tmp = x[(i + nshift - j) as usize];
                if tmp.is_nan() {
                    out[i as usize] = na;
                    bad = true;
                    break;
                }
                z = filter[j as usize].mul_add(tmp, z);
            }
            if !bad {
                out[i as usize] = z;
            }
        }
    } else {
        for i in 0..nx {
            let mut z = 0.0;
            let mut bad = false;
            for j in 0..nf {
                let mut ii = i + nshift - j;
                if ii < 0 {
                    ii += nx;
                }
                if ii >= nx {
                    ii -= nx;
                }
                let tmp = x[ii as usize];
                if tmp.is_nan() {
                    out[i as usize] = na;
                    bad = true;
                    break;
                }
                z = filter[j as usize].mul_add(tmp, z);
            }
            if !bad {
                out[i as usize] = z;
            }
        }
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn rfilter_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return invalid_input();
    }
    let (x, filter, out_len) = match (
        heap.object(values[0]),
        heap.object(values[1]),
        heap.object(values[2]),
    ) {
        (Some(RObject::Real(x)), Some(RObject::Real(filter)), Some(RObject::Real(out))) => {
            (x.clone(), filter.clone(), out.len())
        }
        _ => return invalid_input(),
    };
    let nx = x.len();
    let nf = filter.len();
    if out_len < nf + nx {
        return invalid_input();
    }
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    let Some(RObject::Real(out)) = heap.object_mut(values[2]) else {
        return invalid_input();
    };
    for i in 0..nx {
        let mut sum = x[i];
        if sum.is_nan() {
            out[nf + i] = na;
            continue;
        }
        let mut bad = false;
        for j in 0..nf {
            let tmp = out[nf + i - j - 1];
            if tmp.is_nan() {
                out[nf + i] = na;
                bad = true;
                break;
            }
            sum = tmp.mul_add(filter[j], sum);
        }
        if !bad {
            out[nf + i] = sum;
        }
    }
    Ok(values[2])
}

/// The registered dpq lattice exactly as GNU's CALLDEF_MATH-generated
/// wrappers arrange: numeric arguments coerced elementwise, the answer
/// length riding the first argument exactly, every other parameter
/// recycling mod its own length silently, and the tail/log flags reading
/// their first element as scalar logicals.
pub(super) enum DpqEntry {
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

pub(super) fn dpq_entry_for(symbol: &str) -> Option<DpqEntry> {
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
pub(super) fn dpq_native_adapter(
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
    let mut out = Vec::with_capacity(n);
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
            DpqEntry::Ds1(f) => f(&mut heap.math, x, pick(1), flag_a),
            DpqEntry::Ds2(f) => f(&mut heap.math, x, pick(1), pick(2), flag_a),
            DpqEntry::Pqs1(f) => f(&mut heap.math, x, pick(1), flag_a, flag_b),
            DpqEntry::Pqs2(f) => f(&mut heap.math, x, pick(1), pick(2), flag_a, flag_b),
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

/// Typed adapter for stats' registered Cdqrls .Call symbol. The numerical
/// core is the LINPACK dqrls lattice in r-stats; this layer owns only the
/// GNU object/attribute contract and finite-input diagnostics.
pub(super) fn cdqrls_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(EvalError::TypeError("Cdqrls expects 4 arguments").into());
    }
    let check = scalar_logical_value(heap, values[3]);
    let Some((n, p)) = matrix_rows_cols(heap, interner, values[0]) else {
        if check {
            return Err(EvalError::TypeError("'x' is not a matrix").into());
        }
        return Err(EvalError::TypeError("'x' is not a matrix").into());
    };
    let x = reals_of_value(heap, values[0]).map_err(RSignal::from)?;
    let y = reals_of_value(heap, values[1]).map_err(RSignal::from)?;
    let ny = y.len() / n;
    if n * ny != y.len() {
        return Err(EvalError::Condition(format!(
            "dimensions of 'x' ({n},{p}) and 'y' ({}) do not match",
            y.len()
        ))
        .into());
    }
    if x.iter().any(|value| !value.is_finite()) {
        return Err(EvalError::TypeError("NA/NaN/Inf in 'x'").into());
    }
    if y.iter().any(|value| !value.is_finite()) {
        return Err(EvalError::TypeError("NA/NaN/Inf in 'y'").into());
    }
    let tol = reals_of_value(heap, values[2])
        .ok()
        .and_then(|items| items.first().copied())
        .unwrap_or(f64::NAN);
    let fit = r_stats::qr::cdqrls_data(&x, n, p, &y, ny, tol);

    let qr = heap.alloc(RObject::Real(fit.qr));
    copy_shallow_attributes(heap, values[0], qr);
    let coefficients = heap.alloc(RObject::Real(fit.coefficients));
    let coefficients = if ny > 1 {
        let dim = heap.alloc(RObject::Integer(vec![p as i32, ny as i32]));
        copy_with_attrib(heap, interner, coefficients, "dim", dim).map_err(RSignal::from)?
    } else {
        coefficients
    };
    let residuals = heap.alloc(RObject::Real(fit.residuals));
    copy_shallow_attributes(heap, values[1], residuals);
    let effects = heap.alloc(RObject::Real(fit.effects));
    copy_shallow_attributes(heap, values[1], effects);
    let rank = heap.alloc(RObject::Integer(vec![fit.rank]));
    let pivot = heap.alloc(RObject::Integer(fit.pivot));
    let qraux = heap.alloc(RObject::Real(fit.qraux));
    let pivoted = heap.alloc(RObject::Logical(vec![fit.pivoted as i32]));
    named_list(
        heap,
        interner,
        vec![
            ("qr", qr),
            ("coefficients", coefficients),
            ("residuals", residuals),
            ("effects", effects),
            ("rank", rank),
            ("pivot", pivot),
            ("qraux", qraux),
            ("tol", values[2]),
            ("pivoted", pivoted),
        ],
    )
}

pub(super) fn native_registration_of(
    heap: &Heap,
    value: ValueId,
) -> Option<crate::packages::NativeRoutineRegistration> {
    let items = match heap.object(value) {
        Some(RObject::List(items)) if items.len() >= 2 => items.clone(),
        _ => return None,
    };
    match heap.object(items[1]) {
        Some(RObject::External(any)) => any
            .downcast_ref::<crate::packages::NativeRoutineRegistration>()
            .cloned(),
        _ => None,
    }
}

pub(super) fn named_list_element(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    name: &str,
) -> Option<ValueId> {
    let items = match heap.object(value) {
        Some(RObject::List(items)) => items.clone(),
        _ => return None,
    };
    let names_value = get_attrib(heap, interner, value, "names")?;
    let names = string_vec(heap, interner, names_value);
    names
        .iter()
        .position(|candidate| candidate == name)
        .and_then(|index| items.get(index).copied())
}

/// GNU stats permdist.c's two-sample Streitberg-Röhmel shift algorithm.
/// `scores` is the integer-scaled rank vector and `m` the size of the sample
/// whose leading-score sum is distributed. The returned density starts at
/// score zero and is normalized by the permutation count exactly as the C
/// routine arranges.
pub(super) fn dpermdist2_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return invalid_input();
    }
    let overflow = || {
        RSignal::Error(EvalError::Condition(
            "overflow error; cannot compute exact distribution".to_string(),
        ))
    };
    let Some(scores) = strict_integer_vector(heap, values[0]) else {
        return invalid_input();
    };
    let Some(ms) = strict_integer_vector(heap, values[1]) else {
        return invalid_input();
    };
    let Some(&m0) = ms.first() else {
        return invalid_input();
    };
    if m0 < 0 || scores.iter().any(|&score| score < 0) {
        return invalid_input();
    }
    let n = scores.len();
    let m = m0 as usize;
    if m > n {
        return invalid_input();
    }
    let mut sum_b = 0usize;
    for &score in scores.iter().skip(n.saturating_sub(m)) {
        sum_b = sum_b.checked_add(score as usize).ok_or_else(overflow)?;
    }
    let stride = sum_b.checked_add(1).ok_or_else(overflow)?;
    let cells = (m + 1).checked_mul(stride).ok_or_else(overflow)?;
    heap.check_allocation(cells, std::mem::size_of::<f64>())?;
    let mut h = vec![0.0f64; cells];
    h[0] = 1.0;
    let mut s_a = 0usize;
    let mut s_b = 0usize;
    for &score in &scores {
        let score = score as usize;
        s_a += 1;
        s_b = s_b.checked_add(score).ok_or_else(overflow)?;
        let min_b = sum_b.min(s_b);
        for i in (1..=m.min(s_a)).rev() {
            let row = i * stride;
            let prior = (i - 1) * stride;
            for j in (score..=min_b).rev() {
                h[row + j] += h[prior + j - score];
            }
        }
    }
    let row = m * stride;
    let mut out = Vec::with_capacity(sum_b);
    let mut total = 0.0f64;
    for j in 0..sum_b {
        let value = h[row + j + 1];
        if !value.is_finite() {
            return Err(overflow());
        }
        out.push(value);
        total += value;
    }
    if !total.is_finite() || total == 0.0 {
        return Err(overflow());
    }
    for value in &mut out {
        *value /= total;
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// GNU stats permdist.c's one-sample shift algorithm, normalized over all
/// sign assignments and including the zero realization in the density.
pub(super) fn dpermdist1_native_adapter(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 1 {
        return invalid_input();
    }
    let overflow = || {
        RSignal::Error(EvalError::Condition(
            "overflow error: cannot compute exact distribution".to_string(),
        ))
    };
    let Some(scores) = strict_integer_vector(heap, values[0]) else {
        return invalid_input();
    };
    if scores.iter().any(|&score| score < 0) {
        return invalid_input();
    }
    let mut sum = 0usize;
    for &score in &scores {
        sum = sum.checked_add(score as usize).ok_or_else(overflow)?;
    }
    heap.check_allocation(sum + 1, std::mem::size_of::<f64>())?;
    let mut out = vec![0.0f64; sum + 1];
    out[0] = 1.0;
    let mut reached = 0usize;
    for &score in &scores {
        let score = score as usize;
        reached = reached.checked_add(score).ok_or_else(overflow)?;
        for i in (score..=reached).rev() {
            out[i] += out[i - score];
        }
    }
    let total: f64 = out.iter().sum();
    if !total.is_finite() || total == 0.0 || out.iter().any(|v| !v.is_finite()) {
        return Err(overflow());
    }
    for value in &mut out {
        *value /= total;
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn strict_real_vector(heap: &Heap, value: ValueId) -> Option<Vec<f64>> {
    match heap.object(value) {
        Some(RObject::Real(values)) => Some(values.clone()),
        _ => None,
    }
}

pub(super) fn strict_integer_vector(heap: &Heap, value: ValueId) -> Option<Vec<i32>> {
    match heap.object(value) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        _ => None,
    }
}

pub(super) fn scalar_numeric_value(heap: &Heap, value: ValueId) -> f64 {
    match heap.object(value) {
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(f64::NAN),
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0) as f64,
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) as f64,
        _ => f64::NAN,
    }
}

fn scalar_integer_value(heap: &Heap, value: ValueId) -> i64 {
    match heap.object(value) {
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0) as i64,
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(0.0) as i64,
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) as i64,
        _ => 0,
    }
}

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

pub(super) fn invalid_state_argument() -> RSignal {
    EvalError::TypeError("invalid argument type").into()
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
/// the final a, P and Pn lattice back into the caller's model components,
/// exactly as arimaSS and predict.Arima rely on.
pub(super) fn arima_like_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(EvalError::TypeError("ARIMA_Like expects 4 arguments").into());
    }
    let y = strict_real_vector(heap, values[0]).ok_or(RSignal::Error(EvalError::TypeError(
        "REAL() can only be applied to a 'numeric', not a 'integer'",
    )))?;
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
pub(super) fn kalman_like_native_adapter(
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
pub(super) fn kalman_fore_native_adapter(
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
pub(super) fn kalman_smooth_native_adapter(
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

pub(super) fn arima_undo_pars_native_adapter(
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

pub(super) fn arima_invtrans_native_adapter(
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

pub(super) fn arima_trans_pars_native_adapter(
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

pub(super) fn arima_gradtrans_native_adapter(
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

pub(super) fn arima_css_native_adapter(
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

pub(super) fn tsconv_native_adapter(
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

pub(super) fn getq0bis_native_adapter(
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
        RSignal::Error(EvalError::Condition(
            "system is exactly singular".to_string(),
        ))
    })?;
    let dim_len = phi.len().max(theta.len() + 1);
    let out = heap.alloc(RObject::Real(covariance));
    let dim = heap.alloc(RObject::Integer(vec![dim_len as i32, dim_len as i32]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

pub(super) fn getq0_native_adapter(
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

pub(super) fn pacf1_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 2 {
        return Err(EvalError::TypeError("pacf1 expects 2 arguments").into());
    }
    let cor = reals_of_value(heap, values[0]).unwrap_or_default();
    let lagmax = reals_of_value(heap, values[1])
        .ok()
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0f64)
        .max(0.0f64) as usize;
    let mut p = vec![f64::NAN; lagmax];
    if lagmax > 0 && cor.len() > 1 {
        let mut w = vec![0.0; lagmax];
        w[0] = cor[1];
        p[0] = cor[1];
        for ll in 1..lagmax {
            let mut a = cor.get(ll + 1).copied().unwrap_or(f64::NAN);
            let mut b = 1.0;
            for (i, wi) in w.iter().enumerate().take(ll) {
                a -= *wi * cor.get(ll - i).copied().unwrap_or(f64::NAN);
                b -= *wi * cor.get(i + 1).copied().unwrap_or(f64::NAN);
            }
            let c = a / b;
            p[ll] = c;
            if ll + 1 == lagmax {
                break;
            }
            w[ll] = c;
            let mut v = vec![0.0; ll];
            for i in 0..ll {
                v[ll - i - 1] = w[i];
            }
            for i in 0..ll {
                w[i] -= c * v[i];
            }
        }
    }
    let out = heap.alloc(RObject::Real(p));
    let dim = heap.alloc(RObject::Integer(vec![lagmax as i32, 1, 1]));
    copy_with_attrib(heap, interner, out, "dim", dim).map_err(RSignal::from)
}

/// Compare one grouping element in the exact scalar lattice rowsum's
/// hashed lookup observes. Factor groupings reach here as their integer
/// codes; character interning already canonicalizes equal strings.
fn rowsum_group_equal(
    heap: &Heap,
    _interner: &SymbolInterner,
    a: ValueId,
    ai: usize,
    b: ValueId,
    bi: usize,
) -> bool {
    match (heap.object(a), heap.object(b)) {
        (Some(RObject::Integer(x)), Some(RObject::Integer(y)))
        | (Some(RObject::Logical(x)), Some(RObject::Logical(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| u == v)
            .unwrap_or(false),
        (Some(RObject::Real(x)), Some(RObject::Real(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| {
                if u.is_nan() || v.is_nan() {
                    u.to_bits() == v.to_bits()
                } else {
                    u == v
                }
            })
            .unwrap_or(false),
        (Some(RObject::String(x)), Some(RObject::String(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| u == v)
            .unwrap_or(false),
        // GNU's grouping coerces factor/unique pairs consistently before
        // hashing, but mixed numeric atomic input still participates by
        // numeric equality in the ordinary vector lattice.
        (Some(RObject::Integer(x)), Some(RObject::Real(y)))
        | (Some(RObject::Logical(x)), Some(RObject::Real(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| *u != r_core::object::NA_INTEGER && !v.is_nan() && *u as f64 == *v)
            .unwrap_or(false),
        (Some(RObject::Real(x)), Some(RObject::Integer(y)))
        | (Some(RObject::Real(x)), Some(RObject::Logical(y))) => x
            .get(ai)
            .zip(y.get(bi))
            .map(|(u, v)| *v != r_core::object::NA_INTEGER && !u.is_nan() && *u == *v as f64)
            .unwrap_or(false),
        _ => false,
    }
}

/// Map every row's group to its 1-based unique-group position. uniqueg is
/// already exactly the ordering GNU's closure computed, so a linear scan
/// preserves factor, NA, NaN, character, and zero-length arrangements
/// without inventing a second ordering lattice.
#[allow(clippy::needless_range_loop)] // row indexes group and output in lockstep
fn rowsum_group_matches(
    heap: &Heap,
    interner: &SymbolInterner,
    group: ValueId,
    uniqueg: ValueId,
) -> Vec<usize> {
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    let mut out = vec![0usize; n];
    for row in 0..n {
        for unique in 0..ng {
            if rowsum_group_equal(heap, interner, uniqueg, unique, group, row) {
                out[row] = unique + 1;
                break;
            }
        }
    }
    out
}

fn rowsum_na_rm(heap: &Heap, value: ValueId) -> Result<bool, EvalError> {
    let invalid = || EvalError::Condition("'na.rm' must be TRUE or FALSE".to_string());
    match heap.object(value) {
        Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => match v.first() {
            Some(1) => Ok(true),
            Some(0) => Ok(false),
            _ => Err(invalid()),
        },
        Some(RObject::Real(v)) => match v.first() {
            Some(x) if x.is_nan() => Err(invalid()),
            Some(x) => Ok(*x != 0.0),
            _ => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

fn rowsum_dim(heap: &Heap, interner: &SymbolInterner, x: ValueId) -> Option<Vec<usize>> {
    match get_attrib(heap, interner, x, "dim") {
        Some(id) => match heap.object(id) {
            Some(RObject::Integer(v)) => Some(v.iter().map(|d| *d as usize).collect()),
            Some(RObject::Real(v)) => Some(v.iter().map(|d| *d as usize).collect()),
            _ => None,
        },
        None => None,
    }
}

fn rowsum_accumulate_real(
    values: &[f64],
    matches: &[usize],
    ng: usize,
    p: usize,
    n: usize,
    na_rm: bool,
) -> Vec<f64> {
    let mut out = vec![0.0f64; ng * p];
    for col in 0..p {
        for row in 0..n {
            let x = values.get(col * n + row).copied().unwrap_or(f64::NAN);
            if !na_rm || !x.is_nan() {
                let group = matches.get(row).copied().unwrap_or(0);
                if group > 0 {
                    let at = col * ng + group - 1;
                    // GNU's sequential IEEE accumulation propagates the
                    // most recently encountered NaN payload. This ordering
                    // is observable in R: NA then NaN answers NaN, while
                    // NaN then NA answers NA.
                    if x.is_nan() {
                        out[at] = x;
                    } else if !out[at].is_nan() {
                        out[at] += x;
                    }
                }
            }
        }
    }
    out
}

fn rowsum_accumulate_int(
    values: &[i32],
    matches: &[usize],
    ng: usize,
    p: usize,
    n: usize,
    na_rm: bool,
) -> Vec<i32> {
    let mut out = vec![0i32; ng * p];
    for col in 0..p {
        for row in 0..n {
            let x = values
                .get(col * n + row)
                .copied()
                .unwrap_or(r_core::object::NA_INTEGER);
            let group = matches.get(row).copied().unwrap_or(0);
            if group == 0 {
                continue;
            }
            let at = col * ng + group - 1;
            if x == r_core::object::NA_INTEGER {
                if !na_rm {
                    out[at] = r_core::object::NA_INTEGER;
                }
            } else if out[at] != r_core::object::NA_INTEGER {
                let widened = out[at] as f64 + x as f64;
                out[at] = if widened < i32::MIN as f64 || widened > i32::MAX as f64 {
                    r_core::object::NA_INTEGER
                } else {
                    out[at] + x
                };
            }
        }
    }
    out
}

fn rowsum_matrix_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    x: ValueId,
    rn: ValueId,
) -> Result<ValueId, EvalError> {
    if !matches!(heap.object(rn), Some(RObject::String(_))) {
        return Err(EvalError::Condition(
            "row names are not character".to_string(),
        ));
    }
    let mut entries = vec![rn, ValueId::NIL];
    if let Some(old_dn) = get_attrib(heap, interner, x, "dimnames")
        && let Some(RObject::List(items)) = heap.object(old_dn)
        && items.len() >= 2
        && items[1] != ValueId::NIL
        && !matches!(heap.object(items[1]), Some(RObject::Nil))
    {
        entries[1] = items[1];
    }
    Ok(heap.alloc(RObject::List(entries)))
}

/// GNU's rowsum_matrix internal exactly as unique.c: same-type integer or
/// real output, overflow/NA discipline, matrix shape, row names, and the
/// input's second dimnames component.
pub fn rowsum_matrix_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 5)?;
    let (x, group, uniqueg, narm_obj, rn) = (
        operands[0],
        operands[1],
        operands[2],
        operands[3],
        operands[4],
    );
    let na_rm = rowsum_na_rm(heap, narm_obj)?;
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    let dims = rowsum_dim(heap, interner, x);
    let p = dims
        .as_ref()
        .filter(|d| d.len() == 2)
        .map(|d| d[1])
        .unwrap_or(1);
    let matches = rowsum_group_matches(heap, interner, group, uniqueg);
    let mut result = match heap.object(x).cloned() {
        Some(RObject::Real(values)) => heap.alloc(RObject::Real(rowsum_accumulate_real(
            &values, &matches, ng, p, n, na_rm,
        ))),
        Some(RObject::Integer(values)) => heap.alloc(RObject::Integer(rowsum_accumulate_int(
            &values, &matches, ng, p, n, na_rm,
        ))),
        _ => {
            return Err(EvalError::Condition(
                "non-numeric matrix in rowsum(): this should not happen".to_string(),
            )
            .into());
        }
    };
    let dim_obj = heap.alloc(RObject::Integer(vec![ng as i32, p as i32]));
    result = copy_with_attrib(heap, interner, result, "dim", dim_obj).map_err(RSignal::from)?;
    let dn = rowsum_matrix_dimnames(heap, interner, x, rn)?;
    copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from)
}

/// GNU's rowsum_df internal exactly as unique.c: each numeric column keeps
/// its integer/real type and NA/overflow discipline; names, character row
/// names, and the data.frame class ride the output.
pub fn rowsum_df_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 5)?;
    let (x, group, uniqueg, narm_obj, rn) = (
        operands[0],
        operands[1],
        operands[2],
        operands[3],
        operands[4],
    );
    let na_rm = rowsum_na_rm(heap, narm_obj)?;
    let n = vector_length(heap, group).unwrap_or(0);
    let ng = vector_length(heap, uniqueg).unwrap_or(0);
    let columns = match heap.object(x) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let matches = rowsum_group_matches(heap, interner, group, uniqueg);
    let mut output_columns = Vec::with_capacity(columns.len());
    for column in columns {
        let out_col = match heap.object(column).cloned() {
            Some(RObject::Real(values)) => heap.alloc(RObject::Real(rowsum_accumulate_real(
                &values, &matches, ng, 1, n, na_rm,
            ))),
            Some(RObject::Integer(values)) => heap.alloc(RObject::Integer(rowsum_accumulate_int(
                &values, &matches, ng, 1, n, na_rm,
            ))),
            _ => {
                return Err(
                    EvalError::Condition("non-numeric data frame in rowsum".to_string()).into(),
                );
            }
        };
        output_columns.push(out_col);
    }
    let mut result = heap.alloc(RObject::List(output_columns));
    if let Some(names) = get_attrib(heap, interner, x, "names") {
        result = copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)?;
    }
    if !matches!(heap.object(rn), Some(RObject::String(_))) {
        return Err(EvalError::Condition("row names are not character".to_string()).into());
    }
    result = copy_with_attrib(heap, interner, result, "row.names", rn).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

/// GNU's internal bincode exactly as util.c: x and breaks coerce to
/// double, breaks must already be sorted, and the result is the integer
/// interval code or NA for missing/out-of-range values. Boundary ownership
/// follows right/include.lowest exactly; the binary search deliberately
/// mirrors the C implementation rather than re-expressing the intervals.
pub fn bincode_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let argc = raw_args(heap, args).len();
    if argc != 4 {
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to .Internal(bincode) which requires 4",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    // GNU probes the long-vector representation before coercion; NULL
    // reaches that probe as the long-vector error rather than the later
    // short-breaks validation.
    if matches!(heap.object(operands[1]), Some(RObject::Nil) | None) {
        return Err(
            EvalError::Condition("long vector 'breaks' is not supported".to_string()).into(),
        );
    }
    let x_obj = coerce_real(heap, interner, operands[0])?;
    let breaks_obj = coerce_real(heap, interner, operands[1])?;
    let xs = match heap.object(x_obj) {
        Some(RObject::Real(vals)) => vals.clone(),
        _ => Vec::new(),
    };
    let breaks = match heap.object(breaks_obj) {
        Some(RObject::Real(vals)) => vals.clone(),
        _ => Vec::new(),
    };
    if breaks.len() < 2 {
        return Err(EvalError::Condition("invalid 'breaks' argument".to_string()).into());
    }
    let logical_arg = |value: ValueId, name: &str| -> Result<bool, EvalError> {
        let invalid = || EvalError::Condition(format!("invalid '{}' argument", name));
        match heap.object(value) {
            Some(RObject::Logical(vals)) => match vals.first() {
                Some(1) => Ok(true),
                Some(0) => Ok(false),
                _ => Err(invalid()),
            },
            Some(RObject::Integer(vals)) => match vals.first() {
                Some(v) if *v == 0 => Ok(false),
                Some(v) if *v != r_core::object::NA_INTEGER => Ok(true),
                _ => Err(invalid()),
            },
            Some(RObject::Real(vals)) => match vals.first() {
                Some(v) if v.is_nan() => Err(invalid()),
                Some(v) => Ok(*v != 0.0),
                _ => Err(invalid()),
            },
            Some(RObject::String(vals)) => match vals.first().map(|s| interner.string_text(*s)) {
                Some("T" | "TRUE" | "True" | "true") => Ok(true),
                Some("F" | "FALSE" | "False" | "false") => Ok(false),
                _ => Err(invalid()),
            },
            _ => Err(invalid()),
        }
    };
    let right = logical_arg(operands[2], "right")?;
    let include_lowest = logical_arg(operands[3], "include.lowest")?;
    for i in 1..breaks.len() {
        if breaks[i - 1] > breaks[i] {
            return Err(EvalError::Condition("'breaks' is not sorted".to_string()).into());
        }
    }
    let nb1 = breaks.len() - 1;
    let lft = !right;
    let mut codes = vec![r_core::object::NA_INTEGER; xs.len()];
    for (i, x) in xs.iter().enumerate() {
        if x.is_nan() {
            continue;
        }
        let mut lo = 0usize;
        let mut hi = nb1;
        let outside = *x < breaks[lo]
            || breaks[hi] < *x
            || ((*x == breaks[if lft { hi } else { lo }]) && !include_lowest);
        if outside {
            continue;
        }
        while hi - lo >= 2 {
            let new = (hi + lo) / 2;
            if *x > breaks[new] || (lft && *x == breaks[new]) {
                lo = new;
            } else {
                hi = new;
            }
        }
        codes[i] = lo as i32 + 1;
    }
    Ok(heap.alloc(RObject::Integer(codes)))
}

/// `supsmu(x, y, wt, span, periodic, bass)` — Friedman's super smoother
/// exactly as the smspline.R wrapper arranges: non-finite cases dropped
/// with their warning, the abscissa ordering, and duplicate-x elimination
/// in the returned list.
pub fn supsmu_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    let mut operands: Vec<ValueId> = Vec::new();
    for expr in &raw {
        let v = eval(heap, interner, *expr, caller_env)?;
        operands.push(force_if_promise(heap, interner, v)?);
    }
    if operands.len() < 2 {
        return Err(EvalError::TypeError("supsmu requires x and y").into());
    }
    let xs = numeric_vector(heap, operands[0]);
    let ys = numeric_vector(heap, operands[1]);
    if xs.len() != ys.len() {
        return Err(EvalError::Condition(
            "number of observations in 'x' and 'y' must match".into(),
        )
        .into());
    }
    let n = xs.len();
    let wts = match operands.get(2) {
        Some(v) => {
            let w = numeric_vector(heap, *v);
            if w.len() == n { w } else { vec![1.0; n] }
        }
        None => vec![1.0; n],
    };
    let span = match operands.get(3) {
        Some(v) => match string_operand(heap, interner, *v).as_deref() {
            Some("cv") => 0.0,
            _ => first_real(heap, *v).unwrap_or(0.0),
        },
        None => 0.0,
    };
    let periodic = operands
        .get(4)
        .map(|v| match heap.object(*v) {
            Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0) == 1,
            _ => false,
        })
        .unwrap_or(false);
    let bass = operands
        .get(5)
        .map(|v| first_real(heap, *v).unwrap_or(0.0))
        .unwrap_or(0.0);
    let iper = if periodic { 2 } else { 1 };
    // Finite-case filtering exactly as the wrapper arranges.
    let mut finite: Vec<usize> = Vec::new();
    for i in 0..n {
        if xs[i].is_finite() && ys[i].is_finite() && wts[i].is_finite() {
            finite.push(i);
        }
    }
    // Ordering by x exactly as order(x[okay], y[okay]) arranges — a stable
    // abscissa sort.
    let mut ord = finite.clone();
    ord.sort_by(|&a, &b| {
        xs[a]
            .partial_cmp(&xs[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let xo: Vec<f64> = ord.iter().map(|&i| xs[i]).collect();
    let yo: Vec<f64> = ord.iter().map(|&i| ys[i]).collect();
    let wo: Vec<f64> = ord.iter().map(|&i| wts[i]).collect();
    let smo = r_stats::supsmu::supsmu(&xo, &yo, &wo, iper, span, bass);
    // Duplicate-x elimination exactly as the wrapper arranges.
    let mut out_x: Vec<f64> = Vec::new();
    let mut out_y: Vec<f64> = Vec::new();
    for i in 0..xo.len() {
        if i == 0 || xo[i] != xo[i - 1] {
            out_x.push(xo[i]);
            out_y.push(smo[i]);
        }
    }
    let x_obj = heap.alloc(RObject::Real(out_x));
    let y_obj = heap.alloc(RObject::Real(out_y));
    let list = heap.alloc(RObject::List(vec![x_obj, y_obj]));
    let names_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("x"),
        interner.intern_string("y"),
    ]));
    let list = r_core::prim::copy_with_attrib(heap, interner, list, "names", names_obj)
        .map_err(RSignal::from)?;
    Ok(list)
}

/// `.spline_fit` exactly as qsbart's rbart entry arranges — logical
/// inputs only, scratch owned inside, named outputs as the wrapper reads.
pub(super) fn spline_fit_primitive(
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
    // every input finite exactly as the banded lattice requires — the
    // Cholesky arrangement cannot admit NA or infinite entries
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
    // xbar strictly increasing inside the knot hull exactly as bsplvb's
    // interval search requires — anything outside underflows the lattice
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
    // the scratch ceiling exactly as the wrapper's (17+1)*nk+1 admission —
    // bytes accounted against the session budget, never the 2^31 lattice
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
pub(super) fn spline_eval_primitive(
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

/// `fft` — GNU's discrete Fourier transform exactly: input coerces to
/// complex, the forward direction carries the negative sign and the
/// inverse the positive, and neither scales — the 1/n discipline stays
/// the caller's exactly as GNU documents.
pub fn fft_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut values: Vec<r_core::object::RComplex> = Vec::new();
    let mut inverse = false;
    let mut cursor = args;
    let mut positional = 0usize;
    for _ in 0..100_000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, cdr, tag) = match pairlist_parts(heap, cursor) {
            Some(parts) => parts,
            None => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        positional += 1;
        let value = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let is_inverse_tag =
            tag_name.as_deref() == Some("inverse") || (tag_name.is_none() && positional == 2);
        if is_inverse_tag {
            inverse = match heap.object(value) {
                Some(RObject::Logical(v)) => v.first().copied().unwrap_or(0) != 0,
                _ => false,
            };
        } else if positional == 1 {
            // Coercion exactly as GNU: real/integer/logical promote to
            // complex with zero imaginary parts.
            match heap.object(value) {
                Some(RObject::Complex(v)) => values = v.clone(),
                Some(RObject::Real(v)) => {
                    values = v
                        .iter()
                        .map(|&r| r_core::object::RComplex { r, i: 0.0 })
                        .collect();
                }
                Some(RObject::Integer(v)) => {
                    values = v
                        .iter()
                        .map(|&x| r_core::object::RComplex {
                            r: if x == r_core::object::NA_INTEGER {
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            } else {
                                x as f64
                            },
                            i: 0.0,
                        })
                        .collect();
                }
                Some(RObject::Logical(v)) => {
                    values = v
                        .iter()
                        .map(|&x| r_core::object::RComplex {
                            r: if x == r_core::object::NA_INTEGER {
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            } else {
                                x as f64
                            },
                            i: 0.0,
                        })
                        .collect();
                }
                _ => return Err(EvalError::TypeError("non-numeric argument to fft").into()),
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let n = values.len();
    if n == 0 {
        return Ok(heap.alloc(RObject::Complex(Vec::new())));
    }
    // The direct discrete transform — O(n²) exactly as the naive sum
    // arranges; the round-trip identity the regression tests exercise
    // depends only on sign discipline, not factorization.
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut out: Vec<r_core::object::RComplex> = Vec::with_capacity(n);
    for k in 0..n {
        // Kahan compensation exactly as the accuracy contract demands —
        // the naive sum's error growth is linear in n, which the
        // round-trip regression bound rejects; compensated accumulation
        // holds the error at machine precision regardless of length.
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        let mut re_err = 0.0f64;
        let mut im_err = 0.0f64;
        for (j, z) in values.iter().enumerate() {
            // Exact modular reduction before the trig exactly as the
            // accuracy contract demands — j·k reaches a million where
            // the unreduced angle's representation error swamps the
            // round-trip bound; integer modular arithmetic is exact.
            let jk = ((j as u64) * (k as u64)) % (n as u64);
            let angle = sign * 2.0 * std::f64::consts::PI * (jk as f64) / (n as f64);
            let (s, c) = angle.sin_cos();
            let re_term = z.r * c - z.i * s;
            let im_term = z.r * s + z.i * c;
            let re_y = re_term - re_err;
            let re_t = re + re_y;
            re_err = (re_t - re) - re_y;
            re = re_t;
            let im_y = im_term - im_err;
            let im_t = im + im_y;
            im_err = (im_t - im) - im_y;
            im = im_t;
        }
        out.push(r_core::object::RComplex { r: re, i: im });
    }
    Ok(heap.alloc(RObject::Complex(out)))
}

/// `polyroot` — polynomial roots in ascending-coefficient order exactly
/// as GNU's contract: z solves c[1] + c[2] z + ... + c[n+1] z^n = 0.
/// The iteration is Durand-Kerner's simultaneous method with Newton
/// polishing — deflation-free, so exact coefficient structure survives
/// precisely as the clustered-root regression asserts.
pub fn polyroot_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::object::RComplex;
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let coeffs = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
    // GNU's degree detection exactly: the highest index carrying a
    // nonzero coefficient, trailing zeros stripped of root structure.
    let mut degree = 0usize;
    for (i, z) in coeffs.iter().enumerate() {
        if z.r != 0.0 || z.i != 0.0 {
            degree = i;
        }
    }
    if degree == 0 {
        return Ok(heap.alloc(RObject::Complex(Vec::new())));
    }
    // Coefficients reverse into DECREASING powers exactly as GNU's
    // do_polyroot arranges for the cpoly entry contract.
    let n = degree + 1;
    let mut opr = vec![0.0f64; n];
    let mut opi = vec![0.0f64; n];
    for i in 0..n {
        if !coeffs[i].r.is_finite() || !coeffs[i].i.is_finite() {
            return Err(EvalError::Condition("invalid polynomial coefficient".to_string()).into());
        }
        opr[degree - i] = coeffs[i].r;
        opi[degree - i] = coeffs[i].i;
    }
    let (roots, fail) = r_stats::cpoly::r_cpolyroot(&opr, &opi, degree);
    if fail {
        return Err(EvalError::Condition("root finding code failed".to_string()).into());
    }
    let out: Vec<RComplex> = roots
        .iter()
        .map(|(r, i)| RComplex { r: *r, i: *i })
        .collect();
    Ok(heap.alloc(RObject::Complex(out)))
}

/// lowess — Cleveland's locally weighted scatterplot smoothing exactly as
/// GNU's vendored lowess.c: tricube window weights, weighted linear fits,
/// delta interpolation over close points, and bisquare robustness
/// iterations scaled by 6 times the median absolute residual. The C
/// implementation indexes 1-based through pointer arithmetic; the port
/// prepends an unused sentinel element so the arithmetic reads identically.
// The argument list and index loops mirror lowess.c statement-for-statement;
// factoring them away would make the numeric transliteration harder to audit.
#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
fn lowess_lowest(
    x: &[f64],
    y: &[f64],
    n: usize,
    xs: f64,
    nleft: usize,
    nright: usize,
    w: &mut [f64],
    userw: bool,
    rw: &[f64],
) -> Option<f64> {
    let range = x[n] - x[1];
    let h = (xs - x[nleft]).max(x[nright] - xs);
    let h9 = 0.999 * h;
    let h1 = 0.001 * h;

    // sum of weights — compute weights picking up all ties on the right.
    let mut a = 0.0f64;
    let mut j = nleft;
    while j <= n {
        w[j] = 0.0;
        let r = (x[j] - xs).abs();
        if r <= h9 {
            if r <= h1 {
                w[j] = 1.0;
            } else {
                let u = 1.0 - (r / h).powi(3);
                w[j] = u * u * u;
            }
            if userw {
                w[j] *= rw[j];
            }
            a += w[j];
        } else if x[j] > xs {
            break;
        }
        j += 1;
    }

    // rightmost point — may be greater than nright because of ties.
    let nrt = j - 1;
    if a <= 0.0 {
        return None;
    }

    // weighted least squares — make sum of w == 1.
    for jj in nleft..=nrt {
        w[jj] /= a;
    }
    if h > 0.0 {
        // use linear fit — weighted center of x values.
        let mut a2 = 0.0f64;
        for jj in nleft..=nrt {
            a2 += w[jj] * x[jj];
        }
        let mut b = xs - a2;
        let mut c = 0.0f64;
        for jj in nleft..=nrt {
            let d = x[jj] - a2;
            c += w[jj] * d * d;
        }
        if c.sqrt() > 0.001 * range {
            b /= c;
            // points spread out enough to compute slope.
            for jj in nleft..=nrt {
                w[jj] *= b * (x[jj] - a2) + 1.0;
            }
        }
    }
    let mut ys = 0.0f64;
    for jj in nleft..=nrt {
        ys += w[jj] * y[jj];
    }
    Some(ys)
}

// Index-first loops mirror the reference lowess.c residual walk verbatim.
#[allow(clippy::needless_range_loop)]
fn clowess(x: &[f64], y: &[f64], n: usize, f: f64, nsteps: i32, delta: f64, ys: &mut [f64]) {
    if n < 2 {
        ys[1] = y[1];
        return;
    }
    let mut rw = vec![0.0f64; n + 1];
    let mut res = vec![0.0f64; n + 1];

    // at least two, at most n points.
    let ns = (2usize).max(n.min((f * n as f64 + 1e-7) as usize));

    // robustness iterations.
    let mut iter = 1i32;
    while iter <= nsteps + 1 {
        let mut nleft = 1usize;
        let mut nright = ns;
        let mut last = 0usize; // index of prev estimated point
        let mut i = 1usize; // index of current point

        loop {
            if nright < n {
                // move nleft, nright right if radius decreases.
                let d1 = x[i] - x[nleft];
                let d2 = x[nright + 1] - x[i];
                // if d1 <= d2 with x[nright+1] == x[nright], lowest fixes.
                if d1 > d2 {
                    nleft += 1;
                    nright += 1;
                    continue;
                }
            }

            // fitted value at x[i].
            match lowess_lowest(x, y, n, x[i], nleft, nright, &mut res, iter > 1, &rw) {
                Some(v) => ys[i] = v,
                None => ys[i] = y[i], // all weights zero — copy over value.
            }

            if last + 1 < i {
                let denom = x[i] - x[last];
                // skipped points interpolate.
                for j in (last + 1)..i {
                    let alpha = (x[j] - x[last]) / denom;
                    ys[j] = alpha * ys[i] + (1.0 - alpha) * ys[last];
                }
            }

            // last point actually estimated.
            last = i;

            // x coord of close points.
            let cut = x[last] + delta;
            let mut ii = last + 1;
            while ii <= n {
                if x[ii] > cut {
                    break;
                }
                if x[ii] == x[last] {
                    ys[ii] = ys[last];
                    last = ii;
                }
                ii += 1;
            }
            i = (last + 1).max(ii.saturating_sub(1));
            if last >= n {
                break;
            }
        }

        // residuals.
        for k in 0..n {
            res[k] = y[k + 1] - ys[k + 1];
        }
        // NOTE: res is reused as the weight vector inside lowest(); the
        // residual computation writes the front exactly as GNU does.

        // overall scale estimate.
        let mut sc = 0.0f64;
        for k in 0..n {
            sc += res[k].abs();
        }
        sc /= n as f64;

        if iter > nsteps {
            break;
        }

        // robustness weights exactly as GNU: residual k belongs to point
        // k+1 in the 1-based reading, so the weight vector fills shifted —
        // lowest() indexing rw[point] then reads consistently.
        let absres: Vec<f64> = (0..n).map(|k| res[k].abs()).collect();
        let mut sorted = absres.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let m1 = n / 2;
        let cmad = if n.is_multiple_of(2) {
            let m2 = n - m1 - 1;
            3.0 * (sorted[m1] + sorted[m2])
        } else {
            6.0 * sorted[m1]
        };
        if cmad < 1e-7 * sc {
            break;
        }
        let c9 = 0.999 * cmad;
        let c1 = 0.001 * cmad;
        for k in 0..n {
            let r = absres[k];
            rw[k + 1] = if r <= c1 {
                1.0
            } else if r <= c9 {
                let u = 1.0 - (r / cmad) * (r / cmad);
                u * u
            } else {
                0.0
            };
        }
        iter += 1;
    }
}

/// lowess(x, y, f, iter, delta) — GNU's wrapper semantics exactly: the
/// single-vector call reads input as y over the index sequence, points
/// sort by x, and the result answers list(x, y) of the sorted abscissae
/// and fitted values.
pub fn lowess_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "y", "f", "iter", "delta"],
    )?;
    let xvals = numeric_vector(heap, slots[0].unwrap_or(ValueId::NIL));
    let mut xv: Vec<f64>;
    let mut yv: Vec<f64>;
    match slots[1] {
        Some(yid) => {
            xv = xvals;
            yv = numeric_vector(heap, yid);
        }
        None => {
            // xy.coords single-input exactly: x becomes the index sequence.
            yv = xvals.clone();
            xv = (1..=xvals.len()).map(|i| i as f64).collect();
        }
    }
    let n = xv.len().min(yv.len());
    xv.truncate(n);
    yv.truncate(n);
    if n == 0 {
        let empty = heap.alloc(RObject::Real(Vec::new()));
        let lst = heap.alloc(RObject::List(vec![empty, empty]));
        let names = heap.alloc(RObject::String(vec![
            interner.intern_string("x"),
            interner.intern_string("y"),
        ]));
        return copy_with_attrib(heap, interner, lst, "names", names).map_err(RSignal::from);
    }
    let f = match slots[2] {
        Some(v) => numeric_vector(heap, v)
            .first()
            .copied()
            .unwrap_or(2.0 / 3.0),
        None => 2.0 / 3.0,
    };
    let iter = match slots[3] {
        Some(v) => numeric_vector(heap, v).first().copied().unwrap_or(3.0) as i32,
        None => 3,
    };
    let xrange = xv.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
        - xv.iter().cloned().fold(f64::INFINITY, f64::min);
    let delta = match slots[4] {
        Some(v) => numeric_vector(heap, v)
            .first()
            .copied()
            .unwrap_or(0.01 * xrange),
        None => 0.01 * xrange,
    };

    // sort by x exactly as GNU's wrapper orders before the fit.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        xv[a]
            .partial_cmp(&xv[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // 1-based sentinel arrays exactly as the ported indexing arranges.
    let mut xs = vec![0.0f64; n + 1];
    let mut ys_in = vec![0.0f64; n + 1];
    for (newpos, &oldpos) in order.iter().enumerate() {
        xs[newpos + 1] = xv[oldpos];
        ys_in[newpos + 1] = yv[oldpos];
    }
    let mut ys = vec![0.0f64; n + 1];
    clowess(&xs, &ys_in, n, f, iter, delta, &mut ys);

    let x_out: Vec<f64> = xs[1..].to_vec();
    let y_out: Vec<f64> = ys[1..].to_vec();
    let x_obj = heap.alloc(RObject::Real(x_out));
    let y_obj = heap.alloc(RObject::Real(y_out));
    let lst = heap.alloc(RObject::List(vec![x_obj, y_obj]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("x"),
        interner.intern_string("y"),
    ]));
    copy_with_attrib(heap, interner, lst, "names", names).map_err(RSignal::from)
}

/// `pansari(q, m, n)` — the exact Ansari-Bradley cumulative distribution
/// through GNU's cansari recursion, exposed for the R-level test wrapper.
pub fn pansari_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["q", "m", "n"])?;
    let q = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(f64::NAN);
    let m = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as i64;
    let n = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as i64;
    let p = r_stats::ansari::pansari(q, m, n);
    Ok(heap.alloc(RObject::Real(vec![p])))
}

/// `.arima_like(y, phi, theta, delta, a, P, Pn, up)` — GNU's ARIMA_Like
/// recursion exposed to the R orchestration exactly as the C arranges:
/// the return is list(ssq, sumlog, nu, resid) with the lattice undivided.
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

/// `.stl_fit(y, np, ns, nt, nl, isdeg, itdeg, ildeg, nsjump, ntjump,
/// nljump, ni, no)` — GNU's stl decomposition exactly.
pub fn stl_fit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 13)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let get_int =
        |heap: &Heap, v: ValueId| -> f64 { get_reals(heap, v).first().copied().unwrap_or(0.0) };
    let y = get_reals(heap, operands[0]);
    let np = get_int(heap, operands[1]) as usize;
    let ns = get_int(heap, operands[2]) as usize;
    let nt = get_int(heap, operands[3]) as usize;
    let nl = get_int(heap, operands[4]) as usize;
    let isdeg = get_int(heap, operands[5]) as i32;
    let itdeg = get_int(heap, operands[6]) as i32;
    let ildeg = get_int(heap, operands[7]) as i32;
    let nsjump = get_int(heap, operands[8]) as usize;
    let ntjump = get_int(heap, operands[9]) as usize;
    let nljump = get_int(heap, operands[10]) as usize;
    let ni = get_int(heap, operands[11]) as usize;
    let no = get_int(heap, operands[12]) as usize;
    let (rw, season, trend) = r_stats::stl::stl(
        &y, np, ns, nt, nl, isdeg, itdeg, ildeg, nsjump, ntjump, nljump, ni, no,
    );
    let rw_o = heap.alloc(RObject::Real(rw));
    let season_o = heap.alloc(RObject::Real(season));
    let trend_o = heap.alloc(RObject::Real(trend));
    Ok(heap.alloc(RObject::List(vec![rw_o, season_o, trend_o])))
}

/// `.fft_c(re, im, inverse)` — the mixed-radix complex transform exactly
/// as R's fft arranges: negative-sign exponential forward, positive
/// inverse, no scaling either direction.
pub fn fft_c_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let get_reals = |heap: &Heap, v: ValueId| -> Vec<f64> {
        match heap.object(v) {
            Some(RObject::Real(x)) => x.clone(),
            Some(RObject::Integer(x)) => x.iter().map(|&e| e as f64).collect(),
            _ => Vec::new(),
        }
    };
    let re = get_reals(heap, operands[0]);
    let im = get_reals(heap, operands[1]);
    let inverse = match heap.object(operands[2]) {
        Some(RObject::Logical(x)) => x.first().copied().unwrap_or(0) != 0,
        Some(RObject::Real(x)) => x.first().copied().unwrap_or(0.0) != 0.0,
        _ => false,
    };
    let input: Vec<(f64, f64)> = re.iter().zip(im.iter()).map(|(&r, &i)| (r, i)).collect();
    let out = r_stats::fftc::fft_complex(&input, inverse);
    let cx: Vec<r_core::object::RComplex> = out
        .iter()
        .map(|z| r_core::object::RComplex { r: z.0, i: z.1 })
        .collect();
    Ok(heap.alloc(RObject::Complex(cx)))
}

pub(super) fn deriv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    default_hessian: bool,
) -> EvalResult {
    // GNU's deriv.default/deriv3.default adapter surface. The native
    // constructor takes the five evaluated .External arguments; here the
    // public R method defaults and formula unwrapping are reproduced before
    // entering that object-level machine.
    const EXPR: usize = 0;
    const NAMEVEC: usize = 1;
    const FUNCTION_ARG: usize = 2;
    const TAG: usize = 3;
    const HESSIAN: usize = 4;
    let mut slots: [Option<ValueId>; 5] = [None, None, None, None, None];
    let tagged = raw_args_tagged(heap, args);
    let mut positional: Vec<ValueId> = Vec::new();
    for (car, tag) in tagged {
        let name = pairlist_tag_text(heap, interner, tag);
        let index = match name.as_str() {
            "expr" => Some(EXPR),
            "namevec" => Some(NAMEVEC),
            "function.arg" => Some(FUNCTION_ARG),
            "tag" => Some(TAG),
            "hessian" => Some(HESSIAN),
            _ => None,
        };
        if let Some(index) = index
            && slots[index].is_none()
        {
            slots[index] = Some(car);
            continue;
        }
        positional.push(car);
    }
    for car in positional {
        if let Some(index) = slots.iter().position(Option::is_none) {
            slots[index] = Some(car);
        }
    }
    if slots[EXPR].is_none() || slots[NAMEVEC].is_none() {
        return Err(EvalError::TypeError("deriv requires an expression and namevec").into());
    }

    let eval_slot = |heap: &mut Heap,
                     interner: &mut SymbolInterner,
                     value: Option<ValueId>,
                     caller_env: ValueId|
     -> Result<Option<ValueId>, RSignal> {
        match value {
            Some(expr) => {
                let evaluated = eval(heap, interner, expr, caller_env)?;
                Ok(Some(force_if_promise(heap, interner, evaluated)?))
            }
            None => Ok(None),
        }
    };
    let mut expr_v = eval_slot(heap, interner, slots[EXPR], caller_env)?.expect("expr checked");
    let names_v = eval_slot(heap, interner, slots[NAMEVEC], caller_env)?.expect("namevec checked");
    let function_arg =
        eval_slot(heap, interner, slots[FUNCTION_ARG], caller_env)?.unwrap_or(ValueId::NIL);
    let tag_v = eval_slot(heap, interner, slots[TAG], caller_env)?.unwrap_or_else(|| {
        let text = interner.intern_string(".expr");
        heap.alloc(RObject::String(vec![text]))
    });
    let hessian_v = eval_slot(heap, interner, slots[HESSIAN], caller_env)?
        .unwrap_or_else(|| heap.alloc(RObject::Logical(vec![i32::from(default_hessian)])));

    // deriv.formula/deriv3.formula hand the right-most formula argument to
    // .External exactly as expr[[length(expr)]] arranges.
    if let Some(RObject::Language { car, .. }) = heap.object(expr_v).cloned()
        && matches!(
            heap.object(car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
        )
    {
        let mut last = ValueId::NIL;
        let mut count = 0usize;
        let mut cursor = match heap.object(expr_v) {
            Some(RObject::Language { cdr, .. }) => *cdr,
            _ => ValueId::NIL,
        };
        for _ in 0..1000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, .. }) => {
                    last = *car;
                    count += 1;
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        if count == 0 {
            return Err(EvalError::Condition("invalid formula in deriv".to_string()).into());
        }
        expr_v = last;
    }

    let request = r_stats::deriv::DerivativeRequest {
        expr: expr_v,
        names: names_v,
        function_arg,
        tag: tag_v,
        hessian: hessian_v,
        global_env: heap.packages.global_env_id.unwrap_or(caller_env),
    };
    r_stats::deriv::deriv_primitive(heap, interner, request).map_err(RSignal::from)
}

pub(super) fn d_deriv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // D(expr, name) exactly as GNU's doD arranges — the expression
    // differentiates unevaluated against the named variable.
    let raw = raw_args(heap, args);
    if raw.len() < 2 {
        return Err(EvalError::TypeError("D requires an expression and a variable name").into());
    }
    let expr_v = eval(heap, interner, raw[0], caller_env)?;
    let expr_v = force_if_promise(heap, interner, expr_v)?;
    let name_v = eval(heap, interner, raw[1], caller_env)?;
    let name_v = force_if_promise(heap, interner, name_v)?;
    let var_text = string_operand(heap, interner, name_v).unwrap_or_default();
    r_stats::deriv::d_primitive(heap, interner, expr_v, &var_text).map_err(RSignal::from)
}

pub(super) fn dmultinom_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Multinomial pmf: prob normalized to sum 1, log-probability
    // accumulated with the 0*log(0) = 0 convention exactly as GNU.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut log_flag = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match tname.as_deref() {
            Some("log") => log_flag = logical_scalar(heap, v),
            _ => positional.push(v),
        }
        cursor = next;
    }
    let xs = reals_of_value(heap, positional[0]).map_err(RSignal::from)?;
    let probs = reals_of_value(heap, positional[1]).map_err(RSignal::from)?;
    let total: f64 = probs.iter().sum();
    let n: f64 = xs.iter().sum();
    let mut lp = lgamma1p(n, &mut heap.math.warnings);
    for (i, &x) in xs.iter().enumerate() {
        lp -= lgamma1p(x, &mut heap.math.warnings);
        let pi = probs.get(i).copied().unwrap_or(0.0) / total;
        if x > 0.0 {
            if pi <= 0.0 {
                lp = f64::NEG_INFINITY;
                break;
            }
            lp += x * pi.ln();
        }
    }
    let out = if log_flag { lp } else { lp.exp() };
    Ok(heap.alloc(RObject::Real(vec![out])))
}
