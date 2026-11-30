//! rmath-nmath: Rust port of R's nmath statistical library.
//!
//! This crate is a standalone replacement for R's `libRmath.a`: faithful
//! translations of the nmath distribution routines (`dist`), special
//! functions (`special`), density/quantile/probability helpers (`dpq`,
//! `fprec`, `constants`, `error`, `utils`), and the standalone RNG facade,
//! with C-compatible FFI entrypoints.
//!
//! Session-owned state: the sampler continuation caches ([`MathState`]) and
//! the RNG seed stream ([`RngState`]) are owned by the host. The `rmath`
//! core-runtime crate embeds them in its per-session instance; standalone
//! consumers fall back to per-thread defaults.

#![forbid(unsafe_code)]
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
pub mod utils;

pub use rng::RngState;
pub use state::MathState;
