#![forbid(unsafe_code)]
//! GNU's 657-entry color name database, canonical in the pure world.
//! `Rcolor` is RGBA packed into u32 exactly as GNU's colorspace machinery.

mod database;

pub use database::{COLOR_DATA, COLOR_DATA_BASE, ColorDataBaseEntry};
