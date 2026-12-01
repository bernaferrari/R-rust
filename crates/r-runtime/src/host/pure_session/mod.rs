//! The new-world-backed host session — the migration target for the
//! facade's evaluation core.
//!
//! `PureSession` wraps `value::Session` (the generational-heap evaluator)
//! behind the facade's `RResult` contract, so consumers can cut over
//! without changing what they consume: owned typed values, separated
//! stdout/stderr, and the chronological console transcript. Capabilities
//! the old world still owns — cancellation tokens, resource limits,
//! packages, graphics — arrive slice by slice; the evaluation core is
//! already byte-exact against the GNU oracle across the conformance
//! corpus.

// The extracted implementation modules keep their original `super::facade`,
// `super::packages`, and `super::values` paths byte-for-byte. These private
// parent bindings give those paths the same host-module referents they had
// in the flat file.
use super::facade;
use super::packages;
use super::values;
#[cfg(test)]
use super::values::RValue;

mod devices;
mod files;
mod handles;
mod package_ops;
mod rendering;
mod session;
#[cfg(test)]
mod tests;
mod types;

pub use types::{
    PureArenaStats, PureResourceLimits, PureRuntimeInfo, PureSession, PureValueHandle,
};
