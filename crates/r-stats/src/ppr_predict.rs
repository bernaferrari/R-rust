//! Checked packed-model projection pursuit prediction from pinned GNU
//! `src/library/stats/src/ppr.f`.
//!
//! The packed `smod` layout is Fortran's one-based arrangement, mirrored here
//! in zero-based slices: five dimension counts, `q` response means, the response
//! scale, `m*p` projection coefficients, `m*q` response coefficients, `m*n`
//! curve ordinates, and `m*n` curve abscissae. GNU mutates the curve blocks in
//! place through `fsort` before evaluating the piecewise-linear interpolant.
//! This module keeps the same operation order, including CACM347's integer
//! permutation temporaries, without any COMMON-block state.

#![forbid(unsafe_code)]

mod sort;

use std::fmt;

/// A checked packed-shape or workspace failure. GNU's Fortran entry has no
/// validation layer; these errors are the safe boundary's admission failures,
/// not translations of GNU diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidDimension,
    InvalidCurveCount,
    ShortHeader,
    ShortModel,
    ExtentOverflow,
    NonfiniteModel,
    ShortOutput,
    ShortInput,
    ShortWorkspace,
    UnorderedProjection,
    Allocation,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDimension => "invalid packed PPR model dimension",
            Self::InvalidCurveCount => "invalid packed PPR curve count",
            Self::ShortHeader => "packed PPR model needs its five dimensions",
            Self::ShortModel => "packed PPR model curve storage is too short",
            Self::ExtentOverflow => "packed PPR model extent overflow",
            Self::NonfiniteModel => "nonfinite packed PPR model",
            Self::ShortOutput => "PPR prediction output is too short",
            Self::ShortInput => "PPR prediction input is too short",
            Self::ShortWorkspace => "PPR sorting workspace is too short",
            Self::UnorderedProjection => "unordered PPR prediction projection",
            Self::Allocation => "PPR sorting stack allocation failed",
        })
    }
}

impl std::error::Error for Error {}

/// Derived zero-based packed extents. `coefficients` denotes the response
/// coefficient region; projection coefficients begin immediately after the
/// response scale and do not need a named field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shape {
    pub predictors: usize,
    pub responses: usize,
    pub observations: usize,
    pub used: usize,
    means_end: usize,
    coefficients: usize,
    curves: usize,
    projections: usize,
}

fn count(x: f64) -> Result<usize, Error> {
    // ppr.f materializes these dimensions with int(smod(k) + 0.1d0).
    let value = (x + 0.1).trunc();
    if !value.is_finite() || value < 0.0 || value > f64::from(i32::MAX) {
        return Err(Error::InvalidDimension);
    }
    Ok(value as usize)
}

fn add(a: usize, b: usize) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::ExtentOverflow)
}

fn mul(a: usize, b: usize) -> Result<usize, Error> {
    a.checked_mul(b).ok_or(Error::ExtentOverflow)
}

impl Shape {
    /// Read and check the packed dimensions plus every model element GNU can
    /// read for a used-curve prediction.
    pub fn read(model: &[f64]) -> Result<Self, Error> {
        if model.len() < 5 {
            return Err(Error::ShortHeader);
        }
        let terms = count(model[0])?;
        let predictors = count(model[1])?;
        let responses = count(model[2])?;
        let observations = count(model[3])?;
        let used = count(model[4])?;
        if used > terms || (used > 0 && observations == 0) {
            return Err(Error::InvalidCurveCount);
        }
        let means_end = add(responses, 5)?;
        let base = add(means_end, 1)?;
        if model.len() < base {
            return Err(Error::ShortModel);
        }
        let mut shape = Self {
            predictors,
            responses,
            observations,
            used,
            means_end,
            coefficients: base,
            curves: base,
            projections: base,
        };
        if used > 0 {
            shape.coefficients = add(base, mul(predictors, terms)?)?;
            shape.curves = add(shape.coefficients, mul(responses, terms)?)?;
            shape.projections = add(shape.curves, mul(observations, terms)?)?;
            let end = add(shape.projections, mul(observations, used)?)?;
            if model.len() < end {
                return Err(Error::ShortModel);
            }
            if !model[..end].iter().all(|x| x.is_finite()) {
                return Err(Error::NonfiniteModel);
            }
        } else if !model[5..base].iter().all(|x| x.is_finite()) {
            return Err(Error::NonfiniteModel);
        }
        Ok(shape)
    }

    /// Check caller extents before any output or model mutation.
    pub fn validate_buffers(
        self,
        np: usize,
        x_len: usize,
        y_len: usize,
        scratch_len: usize,
    ) -> Result<(), Error> {
        if y_len < mul(np, self.responses)? {
            return Err(Error::ShortOutput);
        }
        if self.used > 0 {
            if x_len < mul(np, self.predictors)? {
                return Err(Error::ShortInput);
            }
            if scratch_len < mul(2, self.observations)? {
                return Err(Error::ShortWorkspace);
            }
        }
        Ok(())
    }

    /// Reject the NaN projection case that cannot enter GNU's binary
    /// interpolation search. Infinities remain ordered and retain Fortran's
    /// endpoint semantics. The multiply-adds mirror the pinned AArch64
    /// Fortran build's fmadd contraction exactly; Rust does not contract the
    /// separate operations itself.
    fn validate_projections(self, np: usize, x: &[f64], model: &[f64]) -> Result<(), Error> {
        for input in 0..np {
            for term in 0..self.used {
                let mut projection = 0.0;
                for j in 0..self.predictors {
                    projection = model[self.means_end + 1 + term * self.predictors + j]
                        .mul_add(x[input + np * j], projection);
                }
                if projection.is_nan() {
                    return Err(Error::UnorderedProjection);
                }
            }
        }
        Ok(())
    }
}

/// Run GNU's `pppred` operation over checked slices.
///
/// `model` and `scratch` are mutable because the Fortran entry genuinely
/// publishes their sorted state through `.Fortran` copy-back. All shape and
/// ordering admission happens before any of those writes.
pub fn predict(
    np: usize,
    x: &[f64],
    model: &mut [f64],
    y: &mut [f64],
    scratch: &mut [f64],
) -> Result<(), Error> {
    let shape = Shape::read(model)?;
    shape.validate_buffers(np, x.len(), y.len(), scratch.len())?;
    shape.validate_projections(np, x, model)?;

    let mut stack = Vec::new();
    if shape.used > 0 {
        stack
            .try_reserve_exact(shape.observations.ilog2() as usize + 2)
            .map_err(|_| Error::Allocation)?;
        let n = shape.observations;
        let (permutation, original_curve) = scratch[..2 * n].split_at_mut(n);
        for term in 0..shape.used {
            let curve = shape.curves + term * n;
            let projection = shape.projections + term * n;
            for j in 0..n {
                permutation[j] = (j + 1) as f64 + 0.1;
                original_curve[j] = model[curve + j];
            }
            sort::sort(
                &mut model[projection..projection + n],
                permutation,
                &mut stack,
            );
            for j in 0..n {
                model[curve + j] = original_curve[permutation[j] as usize - 1];
            }
        }
    }

    let scale = model[shape.means_end];
    for input in 0..np {
        for response in 0..shape.responses {
            y[input + np * response] = 0.0;
        }
        for term in 0..shape.used {
            let mut projection = 0.0;
            for j in 0..shape.predictors {
                projection = model[shape.means_end + 1 + term * shape.predictors + j]
                    .mul_add(x[input + np * j], projection);
            }
            let first = shape.projections + term * shape.observations;
            let curve = shape.curves + term * shape.observations;
            let last = shape.observations - 1;
            let value = if projection <= model[first] {
                model[curve]
            } else if projection >= model[first + last] {
                model[curve + last]
            } else {
                let mut low = 0usize;
                let mut high = shape.observations + 1;
                loop {
                    if low + 1 >= high {
                        let lo = low - 1;
                        let hi = high - 1;
                        break model[curve + lo]
                            + (model[curve + hi] - model[curve + lo])
                                * (projection - model[first + lo])
                                / (model[first + hi] - model[first + lo]);
                    }
                    let place = (low + high) / 2;
                    let t = model[first + place - 1];
                    if projection == t {
                        break model[curve + place - 1];
                    }
                    if projection < t {
                        high = place;
                    } else {
                        low = place;
                    }
                }
            };
            for response in 0..shape.responses {
                let coefficient = model[shape.coefficients + term * shape.responses + response];
                y[input + np * response] = coefficient.mul_add(value, y[input + np * response]);
            }
        }
        for response in 0..shape.responses {
            y[input + np * response] = scale.mul_add(y[input + np * response], model[5 + response]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tied_curve_matches_pinned_neighbor() {
        // m,p,q,n,mu = 1,1,1,6,1; one mean zero, unit response scale, unit
        // projection and response coefficients, then curve/projection blocks.
        let mut model = vec![
            1.0, 1.0, 1.0, 6.0, 1.0, 0.0, 1.0, 1.0, 1.0, 20.0, 0.0, 10.0, 21.0, 1.0, 11.0, 2.0,
            0.0, 1.0, 2.0, 0.0, 1.0,
        ];
        let x = [-1.0, 0.0, 0.5, 1.0, 1.5, 2.0, 3.0];
        let mut y = vec![3.5; 8];
        let mut scratch = vec![7.75; 13];
        predict(7, &x, &mut model, &mut y, &mut scratch).unwrap();
        assert_eq!(&y[..7], &[0.0, 0.0, 5.5, 10.0, 16.0, 20.0, 20.0]);
        assert_eq!(y[7], 3.5);
        assert_eq!(scratch[12], 7.75);
        assert_eq!(
            &model[9..21],
            &[
                0.0, 1.0, 10.0, 11.0, 21.0, 20.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0
            ]
        );
    }

    #[test]
    fn zero_terms_needs_no_input_or_workspace() {
        let mut model = vec![1.0, 1.0, 1.0, 24.0, 0.0, 3.0, 1.0];
        let mut y = vec![3.5; 6];
        predict(5, &[], &mut model, &mut y, &mut []).unwrap();
        assert_eq!(&y[..5], &[3.0; 5]);
        assert_eq!(y[5], 3.5);
    }

    #[test]
    fn invalid_shape_is_rejected_before_writes() {
        let mut model = vec![1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 7.0, 0.0];
        let original = model.clone();
        let mut y = [3.5];
        let result = predict(1, &[], &mut model, &mut y, &mut []);
        assert_eq!(result, Err(Error::ShortInput));
        assert_eq!(model, original);
        assert_eq!(y, [3.5]);
    }
}
