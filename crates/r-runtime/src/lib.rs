//! Rust port of R's core runtime and host embedding surface.
//!
//! This crate is a full Rust port of R's core runtime — parser, evaluator,
//! SEXP arena and object model, base/stats library slices, and the
//! Android/embedding facade. The faithful translations of the nmath
//! statistical routines (`dist`, `dpq`, `special`, `nmath`) live in the
//! dedicated `r-math` crate and are re-exported here as `r_runtime::nmath`.
//! See `docs/rust-r-port-architecture.md` for the layering and ownership
//! model.

#![forbid(unsafe_code)]
// Lint policy: the strict `clippy::all` gate plus rustc's warnings is the
// project standard under `-D warnings`. The opt-in `clippy::pedantic` group
// is intentionally not enabled for this C-to-Rust transliteration tree, for
// the same documented reason as r-math: reference-shaped control flow and
// naming would make those style findings suppression noise rather than a
// lint policy.
#![warn(clippy::all)]
#![warn(unused_unsafe)]

pub mod embed;
pub mod host;

pub use r_math as nmath;
pub use value::support::{MAX_BROWSER_FILE_BYTES, MAX_BROWSER_FILE_PATH_BYTES};

pub mod value;
