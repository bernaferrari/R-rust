#![warn(unused_unsafe)]

pub(crate) mod packages;
pub mod pure_session;
pub mod value_snapshot;
mod values;

pub mod facade;

pub use facade::AndroidRuntimePaths;
#[cfg(feature = "renderplot-device")]
pub use facade::InteractiveOutput;
pub use facade::{EvalOutput, HostCancellationToken, RSessionError, RuntimePaths};
pub use packages::RPackageInfo;
pub use values::*;
