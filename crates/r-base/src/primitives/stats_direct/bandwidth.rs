//! Registered bandwidth selectors from stats/src/bandwidths.c (W. N.
//! Venables, B. D. Ripley and the R Core Team). The public R functions
//! select the binning method and search for a bandwidth.
use super::*;
use r_math::constants::M_1_SQRT_2PI;
use r_stats::blas_madd;

fn counts(heap: &Heap, bins: usize) -> Result<Vec<f64>, EvalError> {
    check_size(heap, bins, size_of::<f64>())?;
    let mut counts = buffer(bins)?;
    counts.resize(bins, 0.);
    Ok(counts)
}

pub(in crate::primitives) fn den(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    values: &[ValueId],
    env: ValueId,
) -> EvalResult {
    let [bins, data] = arguments(values, "bw_den")?;
    let bins = integer_arg(heap, names, bins, env)?;
    prepare_real(heap, data)?;
    let x = real_data(heap, data)?;
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for (i, &v) in x.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        if !v.is_finite() {
            return Err(EvalError::Condition(format!(
                "non-finite x[{}] in bandwidth calculation",
                i + 1
            ))
            .into());
        }
        min = min.min(v);
        max = max.max(v);
    }
    let range = (max - min) * 1.01;
    if range == 0. {
        return Err(EvalError::TypeError("data are constant in bandwidth calculation").into());
    }
    let bins = usize::try_from(bins)
        .map_err(|_| EvalError::TypeError("negative length vectors are not allowed"))?;
    let width = range / bins as f64;
    if bins == 0 || width == 0. {
        return Err(EvalError::TypeError("invalid 'nb'").into());
    }
    let mut pairs = counts(heap, bins)?;
    // Truncate about zero unless the coordinates would overflow a C int.
    // Shifting all observations unconditionally changes bins near zero.
    let origin = if min / width < i32::MIN as f64 || max / width > i32::MAX as f64 {
        min
    } else {
        0.
    };
    let index = |v: f64| ((v - origin) / width) as i32;
    for (i, &v) in x.iter().enumerate() {
        let bin = index(v);
        for (j, &u) in x[..i].iter().enumerate() {
            if j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let offset = bin.abs_diff(index(u)) as usize;
            // With few bins, truncating the two coordinates separately
            // can place the endpoint pair one bin past the histogram.
            // Retain only in-range distances, without folding the excess
            // into the final bin or indexing outside the result.
            if let Some(count) = pairs.get_mut(offset) {
                *count += 1.;
            }
        }
    }
    let roots = heap.eval.eval_roots.frame();
    let width = roots.protect(heap.alloc(RObject::Real(vec![width])));
    let pairs = roots.protect(heap.alloc(RObject::Real(pairs)));
    Ok(heap.alloc(RObject::List(vec![width, pairs])))
}

pub(in crate::primitives) fn binned(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    let [data] = arguments(values, "bw_den_binned")?;
    let ty = r_core::prim::type_name(heap, data);
    if !matches!(ty, "integer" | "logical") {
        return Err(EvalError::Condition(format!(
            "INTEGER() can only be applied to a 'integer', not a '{ty}'"
        ))
        .into());
    }
    // Reject oversized lazy inputs before even the integer expansion.
    if let Some(RObject::Altrep(provider)) = heap.object(data) {
        check_size(heap, provider.len(), size_of::<i32>() + size_of::<f64>())?;
    }
    materialize_operand(heap, data)?;
    let Some(RObject::Integer(x) | RObject::Logical(x)) = heap.object(data) else {
        return Err(EvalError::TypeError("invalid integer vector").into());
    };
    let mut pairs = counts(heap, x.len())?;
    // Count distinct pairs in the same bin separately. Widen before
    // multiplying, since counts can exceed INT_MAX from 65,537 samples.
    let mut same = 0.;
    for (i, &count) in x.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        if count == 0 {
            continue;
        }
        let weight = f64::from(count);
        same = blas_madd(weight, weight - 1., same);
        for (j, &other) in x[..i].iter().enumerate() {
            if j.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            pairs[i - j] = blas_madd(weight, f64::from(other), pairs[i - j]);
        }
    }
    if let Some(zero) = pairs.first_mut() {
        *zero = same * 0.5;
    }
    Ok(heap.alloc(RObject::Real(pairs)))
}

pub(in crate::primitives) enum Criterion {
    Ucv,
    Bcv,
    Phi4,
    Phi6,
}

impl Criterion {
    fn name(&self) -> &'static str {
        match self {
            Self::Ucv => "bw_ucv",
            Self::Bcv => "bw_bcv",
            Self::Phi4 => "bw_phi4",
            Self::Phi6 => "bw_phi6",
        }
    }

    fn term(&self, z: f64) -> f64 {
        // Preserve the source's polynomial order and the same target
        // contraction policy as the other registered stats kernels.
        match self {
            Self::Ucv => blas_madd(-8_f64.sqrt(), (-z / 2.).exp(), (-z / 4.).exp()),
            Self::Bcv => (-z / 4.).exp() * (blas_madd(z, z, -12. * z) + 12.),
            Self::Phi4 => (-z / 2.).exp() * (blas_madd(z, z, -6. * z) + 3.),
            Self::Phi6 => {
                let cubic = blas_madd(z * z, z, -15. * z * z);
                (-z / 2.).exp() * (blas_madd(45., z, cubic) - 15.)
            }
        }
    }

    pub(in crate::primitives) fn score(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        values: &[ValueId],
        env: ValueId,
    ) -> EvalResult {
        let [n, d, cnt, h] = arguments(values, self.name())?;
        let h = real_arg(heap, names, h, env)?;
        let d = real_arg(heap, names, d, env)?;
        let n = f64::from(integer_arg(heap, names, n, env)?);
        prepare_real(heap, cnt)?;
        let mut sum = 0.;
        for (i, &count) in real_data(heap, cnt)?.iter().enumerate() {
            if i.is_multiple_of(4096) {
                heap.check_numerical_limits()?;
            }
            let delta = i as f64 * d / h;
            let z = delta * delta;
            if z >= 1000. {
                break;
            }
            sum = blas_madd(self.term(z), count, sum);
        }
        // M_SQRT_PI rounded from sqrt(pi), not the square root of
        // the already-rounded binary64 value of pi.
        const SQRT_PI: f64 = 1.772_453_850_905_516;
        let result = match self {
            Self::Ucv => (0.5 + sum / n) / (n * h * SQRT_PI),
            Self::Bcv => (1. + sum / (32. * n)) / (2. * n * h * SQRT_PI),
            Self::Phi4 => blas_madd(2., sum, n * 3.) / (n * (n - 1.) * h.powf(5.)) * M_1_SQRT_2PI,
            Self::Phi6 => blas_madd(2., sum, -15. * n) / (n * (n - 1.) * h.powf(7.)) * M_1_SQRT_2PI,
        };
        Ok(heap.alloc(RObject::Real(vec![result])))
    }
}
