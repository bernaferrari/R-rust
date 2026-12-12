//! Owned matrix operations and GNU-style Householder QR without projections.
#![forbid(unsafe_code)]
use super::{Error, Result, zeros};

pub(super) struct Matrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}
impl Matrix {
    pub fn zero(rows: usize, cols: usize) -> Result<Self> {
        Ok(Self {
            rows,
            cols,
            data: zeros(rows.checked_mul(cols).ok_or(Error::Overflow)?)?,
        })
    }
    pub fn from_slice(rows: usize, cols: usize, data: &[f64]) -> Result<Self> {
        let mut result = Self::zero(rows, cols)?;
        if result.data.len() != data.len() {
            return Err(Error::Storage);
        }
        result.data.copy_from_slice(data);
        Ok(result)
    }
    pub fn copy(&self) -> Result<Self> {
        Self::from_slice(self.rows, self.cols, &self.data)
    }
    pub fn get(&self, row: usize, col: usize) -> f64 {
        self.data[row * self.cols + col]
    }
    pub fn set(&mut self, row: usize, col: usize, value: f64) {
        self.data[row * self.cols + col] = value;
    }
    pub fn identity(n: usize) -> Result<Self> {
        let mut result = Self::zero(n, n)?;
        for i in 0..n {
            result.set(i, i, 1.);
        }
        Ok(result)
    }
    pub fn transpose(&self) -> Result<Self> {
        let mut result = Self::zero(self.cols, self.rows)?;
        for i in 0..self.rows {
            for j in 0..self.cols {
                result.set(j, i, self.get(i, j));
            }
        }
        Ok(result)
    }
    pub fn product(
        &self,
        other: &Self,
        transpose_left: bool,
        transpose_right: bool,
    ) -> Result<Self> {
        let (rows, inner) = if transpose_left {
            (self.cols, self.rows)
        } else {
            (self.rows, self.cols)
        };
        let (other_inner, cols) = if transpose_right {
            (other.cols, other.rows)
        } else {
            (other.rows, other.cols)
        };
        if inner != other_inner {
            return Err(Error::Storage);
        }
        let mut result = Self::zero(rows, cols)?;
        for i in 0..rows {
            for j in 0..cols {
                let mut sum = 0.;
                for k in 0..inner {
                    let left = if transpose_left {
                        self.get(k, i)
                    } else {
                        self.get(i, k)
                    };
                    let right = if transpose_right {
                        other.get(j, k)
                    } else {
                        other.get(k, j)
                    };
                    sum = crate::blas_madd(left, right, sum);
                }
                result.set(i, j, sum);
            }
        }
        Ok(result)
    }
    pub fn add(&mut self, other: &Self, subtract: bool) -> Result<()> {
        if self.rows != other.rows || self.cols != other.cols {
            return Err(Error::Storage);
        }
        for (left, right) in self.data.iter_mut().zip(&other.data) {
            if subtract {
                *left -= right;
            } else {
                *left += right;
            }
        }
        Ok(())
    }
    pub fn divide(&mut self, denominator: f64) {
        for value in &mut self.data {
            *value /= denominator;
        }
    }
    pub fn solve(&self, rhs: &Self) -> Result<Self> {
        if self.rows != self.cols || rhs.rows != self.rows {
            return Err(Error::Storage);
        }
        // GNU qr_solve transposes the row-major matrix for LINPACK.
        let columns = self.transpose()?;
        let factor = Qr::factor(self.rows, &columns.data, Error::SingularQr)?;
        let mut result = Self::zero(self.cols, rhs.cols)?;
        for column in 0..rhs.cols {
            let mut input = zeros(self.rows)?;
            for (row, value) in input.iter_mut().enumerate() {
                *value = rhs.get(row, column);
            }
            let coefficients = factor.solve(&input)?;
            for (row, value) in coefficients.iter().enumerate() {
                result.set(row, column, *value);
            }
        }
        Ok(result)
    }
    pub fn log_determinant(&self) -> Result<f64> {
        if self.rows != self.cols {
            return Err(Error::Storage);
        }
        // GNU ldet gives the row-major backing to LINPACK directly. This
        // factors its transpose; preserving it also preserves summation order.
        let factor = Qr::factor(self.rows, &self.data, Error::SingularDet)?;
        let mut sum = 0.;
        for i in 0..self.rows {
            sum += factor.data[i + i * self.rows].abs().ln();
        }
        Ok(sum)
    }
}

struct Qr {
    size: usize,
    data: Vec<f64>,
    auxiliary: Vec<f64>,
}
impl Qr {
    fn factor(size: usize, data: &[f64], singular: Error) -> Result<Self> {
        if size == 0 || data.len() != size.checked_mul(size).ok_or(Error::Overflow)? {
            return Err(Error::Storage);
        }
        let mut result = Self {
            size,
            data: zeros(data.len())?,
            auxiliary: zeros(size)?,
        };
        result.data.copy_from_slice(data);
        let mut work = zeros(2 * size)?;
        let mut pivot = Vec::new();
        pivot
            .try_reserve_exact(size)
            .map_err(|_| Error::Allocation)?;
        pivot.extend(1..=i32::try_from(size).map_err(|_| Error::Overflow)?);
        let mut rank = 0;
        crate::qr::dqrdc2_impl(
            &mut result.data,
            size,
            size,
            size,
            1e-7,
            &mut rank,
            &mut result.auxiliary,
            &mut pivot,
            &mut work,
        );
        if rank as usize != size {
            return Err(singular);
        }
        Ok(result)
    }

    fn solve(&self, input: &[f64]) -> Result<Vec<f64>> {
        if input.len() != self.size {
            return Err(Error::Storage);
        }
        let mut result = zeros(self.size)?;
        result.copy_from_slice(input);
        crate::qr::linpack_apply(
            &self.data,
            self.size,
            &self.auxiliary,
            self.size,
            &mut result,
            true,
        );
        crate::qr::linpack_backsolve(&self.data, self.size, self.size, &mut result)
            .map_err(|_| Error::SingularQr)?;
        Ok(result)
    }
}
