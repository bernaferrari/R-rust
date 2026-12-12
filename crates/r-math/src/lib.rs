//! Rust implementations of R's numerical routines for distributions,
//! special functions, and random sampling.
//!
//! Callers own the random-number stream ([`RngState`]) and the sampler
//! continuation caches ([`MathState`]). The interpreter keeps this state
//! per session.

#![deny(unsafe_code)]
// Lint policy: the strict `clippy::all` gate (correctness, suspicious,
// style, complexity, perf) plus rustc's default warnings is enforced
// workspace-wide with `-D warnings`. The opt-in `clippy::pedantic` group
// is intentionally not enabled: several of its lints are fundamentally
// incompatible with a faithful numeric transliteration — coefficient
// tables must carry the reference sources' digits verbatim, exact float
// comparisons mirror the originals' NaN semantics, and single-letter
// bindings mirror the mathematical notation — so every one of those
// warnings would be suppressed rather than fixed, which is suppression
// theater rather than a lint policy.
//
// Lints in the strict gate that conflict with verbatim transliteration
// (ported symbol names, reference literal precision) are allowed with
// justification scoped to the transliteration trees — see `dist/mod.rs`
// and `special/mod.rs` — never crate-wide, so the non-ported support
// modules below remain fully linted.
#![warn(clippy::all)]

pub mod constants;
pub mod diagnostics;
pub mod dist;
pub mod dpq;
pub mod error;
pub mod fprec;
pub mod rng;
pub mod special;
pub mod state;
pub mod sysmath;
pub mod utils;
#[cfg(any(test, target_arch = "wasm32"))]
pub mod wasm_real;

pub use rng::RngState;
pub use state::MathState;
