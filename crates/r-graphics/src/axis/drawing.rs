//! Convert a validated axis to device coordinates without changing par.
use super::*;

pub(super) fn operations(
    heap: &Heap,
    options: &AxisOptions,
    scale: &AxisScale,
    ticks: &Ticks,
) -> Result<Vec<DrawOperation>, RSignal> {
    let layout = Layout::new(heap, options, scale);
    let mut operations = Vec::new();
    if options.ticks {
        layout.draw_ticks(heap, options, &ticks.positions, &mut operations)?;
    }
    if !ticks.labels.is_empty() {
        layout.draw_labels(heap, options, ticks, &mut operations);
    }
    Ok(operations)
}

struct Layout {
    horizontal: bool,
    reversed: bool,
    low: f64,
    high: f64,
    base: f64,
    tick: f64,
    label: f64,
}

impl Layout {
    fn new(heap: &Heap, options: &AxisOptions, scale: &AxisScale) -> Self {
        let side = options.side;
        let x_axis = options.horizontal();
        let regions = heap.graphics.layout.regions();
        let plot = regions.plot;
        let mex = par_real(heap, "mex", 1.0);
        let cexbase = par_real(heap, "cex", 1.);
        let line_h = mex * cexbase * 1.2 * heap.graphics.device_pointsize();
        let mgp = &options.style.mgp;
        let line = if options.line.is_finite() {
            options.line
        } else {
            mgp[2]
        };
        let pos = options.pos;
        let lineoff = if options.line.is_finite() || pos.is_finite() {
            0.
        } else {
            line
        };
        let (low, high) = scale.clip_limits(heap, options.style.xpd);
        // Device y increases downwards. Outward is positive on bottom and right.
        let outward = if matches!(side, 1 | 4) { 1.0 } else { -1.0 };
        let rect = if options.outer { regions.inner } else { plot };
        let edge = rect[match side {
            1 => 3,
            2 => 0,
            3 => 1,
            _ => 2,
        }];
        let axis_base = if pos.is_finite() {
            if x_axis {
                f64::from(heap.graphics.user_to_device(1.0, pos).1)
            } else {
                f64::from(heap.graphics.user_to_device(pos, 1.0).0)
            }
        } else {
            edge + outward * line * line_h
        };

        let tck = options.style.tck;
        let tcl = options.style.tcl;
        let pin = par_reals(heap, "pin");
        // Tick offset, inward positive exactly as GNU's NFC tck_offset.
        let tick_inward = if tck.is_finite() {
            let plot_extent = if x_axis {
                plot[3] - plot[1]
            } else {
                plot[2] - plot[0]
            };
            if tck > 0.5 {
                tck * plot_extent
            } else {
                let xu = tck * pin.first().copied().unwrap_or(1.0);
                let yu = tck * pin.get(1).copied().unwrap_or(1.0);
                (if xu.abs() < yu.abs() { xu } else { yu }) * 72.0
            }
        } else {
            tcl * line_h
        };
        let axis_tick = axis_base - outward * tick_inward;

        let base_lines = (axis_base - edge) * outward / line_h;
        let axis_lab = base_lines + mgp[1] - lineoff;
        let ylbias = par_real(heap, "ylbias", 0.2);
        let label = edge + outward * (axis_lab + ylbias) * line_h;
        Self {
            horizontal: x_axis,
            reversed: scale.data[0] > scale.data[1],
            low,
            high,
            base: axis_base,
            tick: axis_tick,
            label,
        }
    }

    fn to_device(&self, heap: &Heap, v: f64) -> f64 {
        if self.horizontal {
            f64::from(heap.graphics.user_to_device(v, 1.).0)
        } else {
            f64::from(heap.graphics.user_to_device(1., v).1)
        }
    }

    fn point(&self, along: f64, across: f64) -> (f32, f32) {
        if self.horizontal {
            (along as f32, across as f32)
        } else {
            (across as f32, along as f32)
        }
    }

    fn draw_ticks(
        &self,
        heap: &Heap,
        options: &AxisOptions,
        at: &[f64],
        operations: &mut Vec<DrawOperation>,
    ) -> Result<(), RSignal> {
        let (lwd, lwd_ticks) = (options.lwd, options.lwd_ticks);
        if lwd == f64::INFINITY || lwd_ticks == f64::INFINITY {
            return Err(EvalError::TypeError("'lwd' must be non-negative and finite").into());
        }
        let mut path = |commands: Vec<PathCommand>, color: &str, width| {
            if commands.is_empty() {
                return;
            }
            let stroke = crate::drawing::stroke_with_line_style(
                heap,
                color_of_name(color),
                Some(width),
                Some(options.lty.clone()),
            );
            operations.push(DrawOperation::Path(Path {
                commands,
                stroke,
                anti_alias: true,
                ..Default::default()
            }));
        };
        // Ignore trailing infinities and missing values for the line only.
        if lwd > 0.
            && let Some(&last) = at.iter().rfind(|v| v.is_finite())
        {
            let endpoint = |v: f64| {
                self.point(
                    self.to_device(heap, self.high.min(self.low.max(v))),
                    self.base,
                )
            };
            let (x0, y0) = endpoint(at[0]);
            let (x1, y1) = endpoint(last);
            path(
                vec![PathCommand::MoveTo(x0, y0), PathCommand::LineTo(x1, y1)],
                &options.col,
                lwd,
            );
        }
        if lwd_ticks > 0. {
            let mut commands = Vec::new();
            for &v in at {
                if self.low <= v && v <= self.high {
                    let d = self.to_device(heap, v);
                    let (x0, y0) = self.point(d, self.base);
                    let (x1, y1) = self.point(d, self.tick);
                    commands.push(PathCommand::MoveTo(x0, y0));
                    commands.push(PathCommand::LineTo(x1, y1));
                }
            }
            path(commands, &options.col_ticks, lwd_ticks);
        }
        Ok(())
    }

    fn draw_labels(
        &self,
        heap: &Heap,
        options: &AxisOptions,
        ticks: &Ticks,
        operations: &mut Vec<DrawOperation>,
    ) {
        let side = options.side;
        let perpendicular = options.perpendicular;
        let face = font_face(options.font);
        let ps = par_real(heap, "ps", heap.graphics.device_pointsize());
        let cexbase = par_real(heap, "cex", 1.);
        let size = (ps * cexbase * options.style.cex_axis) as f32;
        let book = r_graphics_engine::default_font_book();
        let m_metrics = book.measure_text("m", size, face);
        let gap_dev = options.gap
            * if perpendicular {
                f64::from(m_metrics.ascent + m_metrics.descent)
            } else {
                f64::from(m_metrics.width)
            };
        let adj = if options.hadj.is_finite() {
            options.hadj
        } else if perpendicular {
            if side == 1 || side == 2 { 1.0 } else { 0.0 }
        } else {
            0.5
        };

        let color = color_of_name(&options.style.col_axis);
        let padj = &options.padj;
        let mut previous_end = f64::NEG_INFINITY;
        let n = ticks.positions.len();
        // Visit in device order without allocating a second index vector.
        for step in 0..n {
            let i = if self.reversed { n - 1 - step } else { step };
            let v = ticks.positions[i];
            if !(self.low < v && v < self.high) {
                continue;
            }
            let Some(text) = &ticks.labels[i] else {
                continue;
            };
            let padjval = compute_padj(padj[i % padj.len()], side, options.style.las);
            let metrics = book.measure_text(text, size, face);
            let along = self.to_device(heap, v);
            let labw = if perpendicular {
                f64::from(metrics.ascent + metrics.descent)
            } else {
                f64::from(metrics.width)
            };
            // Overlap test along increasing device coordinate.
            let center = if self.horizontal { along } else { -along };
            let start = center - 0.5 * labw;
            if start - previous_end < gap_dev {
                continue;
            }
            previous_end = center + 0.5 * labw;
            let height = f64::from(metrics.ascent);

            let (position, angle) = self.label_position(along, padjval * height, perpendicular);
            let anchor = TextAnchor::Adjust(adj as f32);
            operations.push(DrawOperation::Text {
                text: text.clone(),
                position: Point {
                    x: position.0,
                    y: position.1,
                },
                params: PlotParameters {
                    font_face: face,
                    font_size: size,
                    text_color: color,
                    dpi: 72.0,
                    text_anchor: anchor,
                    text_angle: angle,
                    ..Default::default()
                },
            });
        }
    }

    fn label_position(&self, along: f64, shift: f64, perpendicular: bool) -> ((f32, f32), f32) {
        // padj moves along the text's up axis, which rotates with the label.
        let point = if perpendicular {
            self.point(along + shift, self.label)
        } else {
            self.point(along, self.label + shift)
        };
        let angle = if self.horizontal == perpendicular {
            90.
        } else {
            0.
        };
        (point, angle)
    }
}

impl AxisScale {
    fn clip_limits(&self, heap: &Heap, xpd: i32) -> (f64, f64) {
        let regions = heap.graphics.layout.regions();
        let plot = regions.plot;
        let x_axis = self.horizontal;
        let usr = self.data;
        let logflag = self.log;
        // Clip limits (getxlimits/getylimits) in user units.
        let limits = match xpd {
            0 => usr,
            region => {
                let rect = if region == 1 {
                    regions.figure
                } else {
                    regions.device
                };
                let (lo_dev, hi_dev) = if x_axis {
                    (rect[0], rect[2])
                } else {
                    (rect[3], rect[1])
                };
                let (p_lo, p_hi) = if x_axis {
                    (plot[0], plot[2])
                } else {
                    (plot[3], plot[1])
                };
                let [l0, l1] = self.limits;
                let map = |d: f64| {
                    let v = l0 + (d - p_lo) / (p_hi - p_lo) * (l1 - l0);
                    if logflag { 10f64.powf(v) } else { v }
                };
                [map(lo_dev), map(hi_dev)]
            }
        };

        get_axis_limits(limits[0], limits[1], logflag)
    }
}
