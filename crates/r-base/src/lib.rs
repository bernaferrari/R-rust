#![forbid(unsafe_code)]
//! The primitive registry: base dispatch over the `r-core` substrate,
//! delegating statistics and graphics kernels to the separate `r-stats`
//! and `r-graphics` crates.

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

pub use r_stats::{ansari, arima, cpoly, deriv, fftc, splines, stl};

pub use primitives::{call_primitive, primitive_id_for_name, primitive_ids, primitive_names};
