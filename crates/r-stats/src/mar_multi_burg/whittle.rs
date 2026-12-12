//! Multivariate Yule-Walker fits from the Whittle recurrence in GNU R's
//! stats/src/mAR.c. Blocks have the same row-major layout as multi_burg.
use super::{Error, Matrix, Output, Result, block, zeros};
use r_core::eval::EvalError;

fn update(
    acf: &[f64],
    a: &[f64],
    b: &[f64],
    series: usize,
    lag: usize,
    forward: bool,
) -> Result<(Vec<f64>, Matrix, Matrix)> {
    let mut beta = Matrix::zero(series, series)?;
    let mut variance = Matrix::zero(series, series)?;
    for i in 0..lag {
        beta.add(
            &block(acf, lag - i, series)?.product(&block(a, i, series)?, forward, true)?,
            false,
        )?;
        variance.add(
            &block(acf, i, series)?.product(&block(b, i, series)?, forward, true)?,
            false,
        )?;
    }
    let reflection = variance.solve(&beta)?.transpose()?;
    let width = series * series;
    let mut next = zeros(a.len())?;
    next[..width].copy_from_slice(&a[..width]);
    for i in 1..=lag {
        let mut coefficient = block(a, i, series)?;
        coefficient.add(
            &reflection.product(&block(b, lag - i, series)?, false, false)?,
            true,
        )?;
        next[i * width..(i + 1) * width].copy_from_slice(&coefficient.data);
    }
    Ok((next, reflection, variance))
}

impl From<Error> for EvalError {
    fn from(error: Error) -> Self {
        match error {
            Error::Overflow => Self::TypeError("multi_yw workspace size overflow"),
            Error::Allocation => Self::TypeError("cannot allocate multi_yw workspace"),
            Error::Storage => Self::TypeError("multi_yw buffer too short"),
            _ => Self::Condition(error.to_string()),
        }
    }
}

/// Compute both directions from the previous order before replacing either.
/// Retain the selected coefficients only, bounding space by the input cube.
pub fn whittle(
    heap: &r_core::heap::Heap,
    acf: &[f64],
    n: usize,
    series: usize,
    max_order: usize,
    use_aic: bool,
) -> std::result::Result<Output, EvalError> {
    if n == 0 || series == 0 || max_order == 0 || max_order >= n || max_order > i32::MAX as usize {
        return Err(EvalError::TypeError("invalid multi_yw dimensions"));
    }
    let lags = max_order + 1;
    let width = series.checked_mul(series).ok_or(Error::Overflow)?;
    let cube = width.checked_mul(lags).ok_or(Error::Overflow)?;
    if acf.len() != cube {
        return Err(Error::Storage.into());
    }
    // Two directions, their updates, selected coefficients, partial
    // correlations, variances, QR and the temporary matrix products.
    let work = cube.checked_mul(16).ok_or(Error::Overflow)?;
    if work > (256 << 20) / size_of::<f64>() {
        return Err(EvalError::TypeError("multi_yw workspace exceeds 256 MiB"));
    }
    heap.check_allocation(work, size_of::<f64>())?;
    let identity = Matrix::identity(series)?;
    let mut a = zeros(cube)?;
    let mut b = zeros(cube)?;
    let mut partial = zeros(cube)?;
    for output in [&mut a, &mut b, &mut partial] {
        output[..width].copy_from_slice(&identity.data);
    }
    let mut variance = zeros(cube)?;
    let mut coefficients = zeros(cube)?;
    let mut aic = zeros(lags)?;
    let mut selected = 0;
    let score = |e: &Matrix, order: usize| -> Result<f64> {
        Ok(n as f64 * e.log_determinant()? + 2. * (order * width) as f64)
    };
    for lag in 1..=max_order {
        heap.check_numerical_limits()?;
        let (next_a, ka, _) = update(acf, &a, &b, series, lag, true)?;
        let (next_b, kb, ea) = update(acf, &b, &a, series, lag, false)?;
        let m = lag - 1;
        variance[m * width..lag * width].copy_from_slice(&ea.data);
        partial[lag * width..(lag + 1) * width].copy_from_slice(&ka.data);
        aic[m] = score(&ea, m)?;
        if use_aic && (m == 0 || aic[m] < aic[selected]) {
            selected = m;
            coefficients.copy_from_slice(&a);
        }
        a = next_a;
        b = next_b;
        if lag == max_order {
            let mut correction = identity.copy()?;
            correction.add(&kb.product(&ka, true, true)?, true)?;
            let last = ea.product(&correction, false, false)?;
            variance[lag * width..].copy_from_slice(&last.data);
            aic[lag] = score(&last, lag)?;
            if !use_aic || aic[lag] < aic[selected] {
                selected = lag;
                coefficients = a;
                break;
            }
        }
    }
    Ok(Output {
        residuals: Vec::new(),
        coefficients,
        partial,
        variance,
        aic,
        order: selected as i32,
    })
}
