//! Graphics builtins exactly as GNU's grDevices/engine layer organizes
//! them — the device-state consumers extracted from the flat registry as
//! the first domain module of the r-base internal split.

#![forbid(unsafe_code)]

mod colors;
mod devices;
mod drawing;
mod grid;
mod par;
mod plots;
mod pretty;
mod raster;

pub use colors::*;
pub use devices::*;
pub use drawing::*;
pub use grid::grid_device;
pub use par::*;
pub use plots::*;
pub use pretty::*;
pub use raster::raster_image_primitive;
