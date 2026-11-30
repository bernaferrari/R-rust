//! LAPACK reciprocal condition number estimation exactly as the reference
//! netlib sources in r-source/src/modules/lapack arrange it — dgecon/zgecon
//! over the LU factorization and dtrcon/ztrcon over triangular factors, the
//! Hager/Higham dlacn2/zlacn2 reverse-communication norm estimator walking
//! triangular solves through dlatrs/zlatrs with their exact scaling
//! discipline. The fast path of xlatrs is the BLAS xtrsv solve; the scaling
//! paths engage exactly where the reference engages them (overflow-adjacent
//! entries and exact zero diagonals). xgetrf is the unblocked xgetf2
//! operation order, bit-identical to the reference for matrices within the
//! LAPACK blocksize as every conformance input is. Matrices are column-major
//! exactly as Fortran storage arranges.

/// DLAMCH('Safe minimum') — the smallest normalized double, 2^-1022.
pub(crate) const DLAMCH_SAFE_MIN: f64 = 2.2250738585072014e-308;
/// DLAMCH('Epsilon') — half the double ulp with rounding, 2^-53.
pub(crate) const DLAMCH_EPS: f64 = 1.1102230246251565e-16;
/// DLAMCH('Precision') — eps * base = 2^-52.
pub(crate) const DLAMCH_PREC: f64 = 2.220446049250313e-16;
/// DLAMCH('Overflow') — the largest finite double.
pub(crate) const DLAMCH_OVERFLOW: f64 = 1.7976931348623157e308;

#[inline]
pub(crate) fn idx(i: usize, j: usize, lda: usize) -> usize {
    j * lda + i
}

/// idamax exactly as the reference BLAS — the first index of the maximum
/// absolute value, strict-greater scanning so ties resolve to the earliest.
pub(crate) fn idamax(x: &[f64]) -> usize {
    let mut imax = 0usize;
    let mut dmax = x.first().map(|v| v.abs()).unwrap_or(0.0);
    for (i, v) in x.iter().enumerate().skip(1) {
        if v.abs() > dmax {
            imax = i;
            dmax = v.abs();
        }
    }
    imax
}

/// dasum exactly as the reference BLAS — the straight ascending sum.
pub(crate) fn dasum(x: &[f64]) -> f64 {
    let mut acc = 0.0;
    for v in x {
        acc += v.abs();
    }
    acc
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Uplo {
    Upper,
    Lower,
}

#[derive(Clone, Copy, PartialEq, Debug)]
// Variant names mirror LAPACK's TRANS='N'/'T'/'C' operation letters.
#[allow(clippy::enum_variant_names)]
pub(crate) enum Trans {
    None,
    Trans,
    ConjTrans,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Diag {
    Unit,
    NonUnit,
}

mod real;
mod complex;

pub(crate) use real::*;
pub(crate) use complex::*;
