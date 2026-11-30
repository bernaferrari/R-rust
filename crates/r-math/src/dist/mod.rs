// This subtree is a faithful transliteration of R's nmath distribution
// routines (and the netlib/Fortran sources they embed). Two strict-gate
// lints conflict with that fidelity and are allowed here, scoped to the
// transliteration tree:
//
// - `non_snake_case` / `non_upper_case_globals`: public entrypoints keep
//   the reference C mathlib names (`Rf_qcauchy`, `M_SQRT_2dPI`, …) — the
//   names are documentation of provenance and must not be renamed.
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

pub mod beta;
pub mod binomial;
pub mod cauchy;
pub mod chisq;
pub mod exponential;
pub mod f_dist;
pub mod gamma;
pub mod geometric;
pub mod hypergeometric;
pub mod lnorm;
pub mod logistic;
pub mod multinom;
pub mod nbeta;
pub mod nbinom;
pub mod nchisq;
pub mod nf_dist;
pub mod normal;
pub mod nt_dist;
pub mod poisson;
pub mod signrank;
pub mod t_dist;
pub mod tukey;
pub mod uniform;
pub mod weibull;
pub mod wilcox;
