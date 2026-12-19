//! High-level plotting builtins — histograms, boxplots, curves, matplot,
//! pie and strip charts, dotcharts, density objects, reference grids, rugs,
//! stem displays, barplots, and `plot` itself.
//!
//! In GNU R these plot-facing compositions are primarily R-level functions
//! in the graphics package, layered over lower-level plot and engine entry
//! points. This crate ports those compositions directly to Rust primitives,
//! so the correspondence is to GNU's graphics-package R sources rather than
//! to one monolithic C file.

mod annotations;
mod barplot_pie;
mod categorical;
mod curves;
mod density;
mod hist;
mod scatter;

pub use annotations::{grid_primitive, rug_primitive};
pub use barplot_pie::{barplot_primitive, pie_primitive};
pub use categorical::{boxplot_primitive, dotchart_primitive, stripchart_primitive};
pub use curves::{curve_primitive, matplot_primitive};
pub use density::{density_primitive, stem_primitive};
pub use hist::hist_primitive;
pub use scatter::{PlotCallSite, plot_primitive, plot_xy_external};
