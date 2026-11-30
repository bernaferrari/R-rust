#![allow(
    clippy::self_assignment,
    clippy::never_loop,
    clippy::redundant_closure_call,
    clippy::needless_late_init
)]
#![allow(clippy::comparison_chain)]
#![allow(clippy::manual_memcpy, clippy::comparison_to_empty)]
#![allow(dead_code)]
// Port of R's src/appl/lbfgsb.c to Rust
//
// L-BFGS-B (version 2.3) - A limited memory algorithm for bound constrained optimization
//
// Original Fortran by Ciyou Zhu, in collaboration with R.H. Byrd, P. Lu-Chen and J. Nocedal.
// f2c translation, then hand-edited.
//
// Byrd, R. H., Lu, P., Nocedal, J. and Zhu, C. (1995) A limited
// memory algorithm for bound constrained optimization.
// SIAM J. Scientific Computing, 16, 1190--1208.
//
//! Reverse-communication: the caller drives the
//! task lattice, evaluating the objective only on FG requests.

use std::os::raw::{c_char, c_int};

#[inline(always)]
pub(crate) fn fabs(x: f64) -> f64 {
    x.abs()
}
#[inline(always)]
pub(crate) fn sqrt(x: f64) -> f64 {
    x.sqrt()
}
#[inline(always)]
pub(crate) fn powi(x: f64, n: i32) -> f64 {
    x.powi(n)
}

pub mod mainlb;
pub mod subsolvers;

pub use mainlb::*;
// Every subsolvers item is pub(crate) — the reexport matches that
// visibility rather than advertising a vacuous pub surface.
pub(crate) use subsolvers::*;
