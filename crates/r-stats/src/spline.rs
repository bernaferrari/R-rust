//! Cubic smoothing spline fitter — safe port of R's sbart/sslvrg/sgram/
//! stxwx with the B-spline recurrences and banded Cholesky exactly as the
//! Fortran originals arrange.

// Fortran port keeps 1-based DO-loop shapes, reference signatures, and helper bindings verbatim.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments, dead_code)]
// The banded-matrix index arithmetic keeps row zero written explicitly
// exactly as the Fortran arranges it — `abd[0 + (j + 3) * ld4]` documents
// the band row in step with rows 1..3 beside it.
#![allow(clippy::identity_op, clippy::erasing_op)]
// Names mirror the sbart.c/sslvrg.f/sgram.f reference — CRIT, BIG_f,
// c_Gold, SSPLINE_COMP, Ratio, Fparabol and the findInterval entry points
// keep the originals' spelling as provenance documentation.
#![allow(non_snake_case, non_upper_case_globals)]

#[macro_export]
macro_rules! trace_eprintln {
    ($($arg:tt)*) => {{ let _ = stringify!($($arg)*); }};
}
#[macro_export]
macro_rules! trace_eprint {
    ($($arg:tt)*) => {{ let _ = stringify!($($arg)*); }};
}
// The macros resolve through textual scope — no import needed.

// Match the contraction policy of the reference stats and BLAS builds.
// With a flat GCV objective, one rounding difference can change which
// interval the minimizer searches next. See scripts/numerical_oracle.R.
trait SplineArithmetic {
    fn spline_madd(self, factor: f64, addend: f64) -> f64;
}

impl SplineArithmetic for f64 {
    #[inline]
    fn spline_madd(self, factor: f64, addend: f64) -> f64 {
        crate::blas_madd(self, factor, addend)
    }
}

mod banded;
mod basis;
mod driver;
mod interval;
mod sbart;
mod system;
#[cfg(test)]
mod tests;

pub use banded::{dpbfa, dpbsl, sinerp};
pub use basis::{bsplvd, bvalue};
pub use driver::{SplineFitResult, bvalus, rbart_fit};
pub use interval::{findInterval, findInterval2};
