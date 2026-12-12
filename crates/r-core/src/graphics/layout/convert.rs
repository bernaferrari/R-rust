//! GNU graphics.c's one-dimensional location conversions. Every conversion
//! goes through device coordinates, even when both units are the same.
//! This matters for a zero window scale before the first plot, and for
//! signed zero on devices whose Y axis points down.

use super::{LayoutResult, LayoutState};

#[derive(Clone, Copy)]
struct Map {
    origin: f64,
    scale: f64,
}

impl Map {
    fn at(self, x: f64) -> f64 {
        self.origin + x * self.scale
    }
    fn inverse(self, x: f64) -> f64 {
        (x - self.origin) / self.scale
    }
}

impl LayoutState {
    /// GMapWin2Fig runs when the window changes. A later GReset, e.g.
    /// par(mex=...), updates the plot region without remapping the window.
    pub(in crate::graphics) fn map_window(
        &mut self,
        horizontal: bool,
        [lo, hi]: [f64; 2],
        log: bool,
    ) {
        let i = if horizontal { 0 } else { 2 };
        let span = self.plt[i + 1] - self.plt[i];
        let scale = if log {
            span / (hi - lo)
        } else {
            // The full difference can overflow for opposite finite limits.
            span / (hi * 0.5 - lo * 0.5) * 0.5
        };
        self.win2fig[i] = self.plt[i] - scale * lo;
        self.win2fig[i + 1] = scale;
    }

    /// Convert one axis using the one-based indices of graphics:::.units.
    /// The unnamed margin units are reachable through the native entry points.
    pub fn convert_locations(
        &self,
        values: &mut [f64],
        from: i32,
        to: i32,
        horizontal: bool,
        log: bool,
        y_down: bool,
    ) -> LayoutResult<()> {
        let (i, offset, extent, inch, line, chars) = if horizontal {
            (
                0,
                self.x_origin,
                self.width,
                self.x_ndc_per_inch,
                self.x_ndc_per_line,
                self.x_ndc_per_char,
            )
        } else {
            (
                2,
                self.y_origin,
                self.height,
                self.y_ndc_per_inch,
                self.y_ndc_per_line,
                self.y_ndc_per_char,
            )
        };
        let device = |origin, scale| {
            if !horizontal && y_down {
                let start = extent - offset - origin;
                Map {
                    origin: start,
                    scale: extent - offset - (origin + scale) - start,
                }
            } else {
                Map {
                    origin: offset + origin,
                    scale,
                }
            }
        };
        let ndc = device(0.0, extent);
        let inner = device(self.inner2dev[i], self.inner2dev[i + 1]);
        let figure = device(self.fig2dev[i], self.fig2dev[i + 1]);
        let window = Map {
            origin: self.win2fig[i],
            scale: self.win2fig[i + 1],
        };
        let plot = Map {
            origin: self.plt[i],
            scale: self.plt[i + 1] - self.plt[i],
        };
        let bad_units = || {
            format!(
                "bad units specified in 'GConvert{}'",
                if horizontal { "X" } else { "Y" }
            )
        };
        let canonical = |unit| match unit {
            3 | 5 if horizontal => 7,   // OMA1/3 span the inner region
            9 | 11 if horizontal => 13, // MAR1/3 span the user window
            _ => unit,
        };
        let (from, to) = (canonical(from), canonical(to));
        for x in values {
            let dev = match from {
                1 => *x,
                2 => ndc.at(*x),
                3 => ndc.at((self.oma[0] - *x) * line),
                5 => ndc.at(1.0 - ndc.inverse(ndc.at((self.oma[2] - *x) * line))),
                7 => inner.at(*x),
                8 => figure.at(*x),
                9 => figure.at(self.plt[2] - *x * line * ndc.scale.abs() / figure.scale.abs()),
                11 => figure.at(self.plt[3] + *x * line * ndc.scale.abs() / figure.scale.abs()),
                13 => figure.at(window.at(if log { x.log10() } else { *x })),
                14 => ndc.at(*x * inch),
                15 => ndc.at(*x * line),
                16 => ndc.at(*x * chars),
                17 => figure.at(plot.at(*x)),
                _ => return Err(bad_units()),
            };
            let converted = match to {
                1 => dev,
                2 => ndc.inverse(dev),
                3 => self.oma[0] - ndc.inverse(dev) / line,
                5 => self.oma[2] - (1.0 - ndc.inverse(dev)) / line,
                7 => inner.inverse(dev),
                8 => figure.inverse(dev),
                9 => self.oma[0] + self.mar[0] - ndc.inverse(dev) / line,
                11 => {
                    self.mar[2]
                        - (1.0 - figure.inverse(dev)) * figure.scale.abs() / ndc.scale.abs() / line
                }
                13 => {
                    let user = window.inverse(figure.inverse(dev));
                    if log { 10.0_f64.powf(user) } else { user }
                }
                14 => ndc.inverse(dev) / inch,
                15 => ndc.inverse(dev) / line,
                16 => ndc.inverse(dev) / chars,
                17 => plot.inverse(figure.inverse(dev)),
                _ => return Err(bad_units()),
            };
            if !crate::object::is_na_real(*x) {
                *x = converted;
            }
        }
        Ok(())
    }
}
