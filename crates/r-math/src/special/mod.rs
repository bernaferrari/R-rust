// This subtree is a faithful transliteration of R's nmath special-function
// routines (and the netlib/Fortran sources they embed: TOMS 708, Cody's
// specfun, the R mathlib support layer). Two strict-gate lints conflict
// with that fidelity and are allowed here, scoped to the transliteration
// tree:
//
// - `non_snake_case` / `non_upper_case_globals`: public entrypoints keep
//   the reference C mathlib names (`Rf_gammafn`, `R_pow`, `R_PosInf`, …) —
//   the names are documentation of provenance and must not be renamed.
// - `clippy::excessive_precision` / `clippy::approx_constant`: numeric
//   literals carry the reference sources' digits verbatim. Truncating
//   them to the shortest round-trip form or replacing them with std
//   constants would churn the ported coefficient tables (and in the
//   worst case shift a constant by an ulp) for zero behavioral benefit.
// - `clippy::neg_cmp_op_on_partial_ord`: the series-convergence tests are
//   written exactly as in the reference sources, where `!(x > tol)` is
//   deliberately true for NaN operands so the loop terminates. Rewriting
//   them as direct comparisons would invert the NaN behavior.
// - `clippy::assign_op_pattern`: accumulating assignments preserve the
//   reference sources' operand order verbatim (`t = x * t`); compound
//   assignment would rewrite the arithmetic in a different operand order
//   than the original sources document.
#![allow(non_snake_case, non_upper_case_globals)]
#![allow(clippy::excessive_precision, clippy::approx_constant)]
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::assign_op_pattern)]

pub mod bd0;
pub mod bessel;
pub mod bessel_i;
pub mod bessel_j;
pub mod bessel_k;
pub mod bessel_y;
pub mod beta_util;
pub mod chebyshev;
pub mod choose;
pub mod cospi;
pub mod gamma;
pub mod gamma_cody;
pub mod gammalims;
pub mod lbeta;
pub mod lgammacor;
pub mod log1p;
pub mod mlutils;
pub mod polygamma;
pub mod stirlerr;
pub mod toms708;
