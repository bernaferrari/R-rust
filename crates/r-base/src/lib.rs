#![forbid(unsafe_code)]
//! The primitive registry: base, stats, and graphics builtins over the
//! r-core substrate. Staging crate of the rmath monolith split
//! (rport-c2v5f.15) — the domain separation into r-stats/r-graphics
//! follows as the next internal wave.

pub mod assets;
pub mod datasets;
pub mod lapack;
pub mod lazyload;
pub mod native_inventory;
#[cfg(test)]
mod native_inventory_export;
pub mod packages;
pub mod primitive_rehoming;
pub mod primitives;
pub mod session;
pub mod strptime;
pub(crate) mod tztables;

pub use r_stats::{ansari, arima, cpoly, deriv, fftc, splines, stl};

pub use primitives::{call_primitive, primitive_id_for_name, primitive_ids, primitive_names};
