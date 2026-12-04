//! GNU Holt-Winters filtering over checked, borrowed Rust slices.
//!
//! Port of `r-source/src/library/stats/src/HoltWinters.c`. The kernel keeps
//! GNU's exact recurrence and its conditional first-element initialization:
//! callers provide copies of the complete native buffers, so disabled outputs
//! retain their input bytes and every unwritten tail remains untouched.

#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug)]
pub struct Parameters {
    pub alpha: f64,
    pub beta: f64,
    pub gamma: f64,
    pub start_time: usize,
    pub period: usize,
    pub additive: bool,
    pub trend: bool,
    pub seasonal: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Initial<'a> {
    pub level: f64,
    pub trend: f64,
    pub season: &'a [f64],
}

#[derive(Debug)]
pub struct Output<'a> {
    pub sse: &'a mut f64,
    pub level: &'a mut [f64],
    pub trend: &'a mut [f64],
    pub season: &'a mut [f64],
}

#[derive(Clone, Copy, Debug)]
pub struct Lengths {
    pub x: usize,
    pub seed: usize,
    pub level: usize,
    pub trend: usize,
    pub season: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterError {
    InvalidStart,
    WorkspaceOverflow,
    ShortBuffer {
        name: &'static str,
        needed: usize,
        actual: usize,
    },
}

impl std::fmt::Display for FilterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStart => f.write_str("HoltWinters start_time must be at least one"),
            Self::WorkspaceOverflow => f.write_str("HoltWinters workspace size overflow"),
            Self::ShortBuffer {
                name,
                needed,
                actual,
            } => write!(
                f,
                "HoltWinters {name} needs at least {needed} elements, received {actual}"
            ),
        }
    }
}

impl std::error::Error for FilterError {}

fn workspace(a: usize, b: usize) -> Result<usize, FilterError> {
    a.checked_add(b)
        .filter(|n| *n <= isize::MAX as usize / std::mem::size_of::<f64>())
        .ok_or(FilterError::WorkspaceOverflow)
}

fn require(name: &'static str, actual: usize, needed: usize) -> Result<(), FilterError> {
    if actual < needed {
        Err(FilterError::ShortBuffer {
            name,
            needed,
            actual,
        })
    } else {
        Ok(())
    }
}

impl Parameters {
    /// Prove every indexing obligation before any output is written. A start
    /// past the input is a valid initialization-only call, exactly as in GNU.
    pub fn validate(self, lengths: Lengths) -> Result<(), FilterError> {
        let start = self
            .start_time
            .checked_sub(1)
            .ok_or(FilterError::InvalidStart)?;
        let steps = lengths.x.saturating_sub(start);
        require("level", lengths.level, workspace(steps, 1)?)?;
        // GNU's level recurrence reads the previous trend even when trend
        // updates and forecasting are disabled. Preserve that buffer contract.
        let trend = if self.trend {
            workspace(steps, 1)?
        } else {
            steps
        };
        require("trend", lengths.trend, trend)?;
        if self.seasonal {
            require("season", lengths.season, workspace(steps, self.period)?)?;
            require("season seed", lengths.seed, self.period)?;
        }
        Ok(())
    }
}

/// Run GNU's filtering recurrence. `x` must already be the prefix selected by
/// the native length argument; extra input-vector tail elements are not read.
pub fn filter(
    x: &[f64],
    parameters: Parameters,
    initial: Initial<'_>,
    output: Output<'_>,
) -> Result<(), FilterError> {
    parameters.validate(Lengths {
        x: x.len(),
        seed: initial.season.len(),
        level: output.level.len(),
        trend: output.trend.len(),
        season: output.season.len(),
    })?;
    let Parameters {
        alpha,
        beta,
        gamma,
        start_time,
        period,
        additive,
        trend,
        seasonal,
    } = parameters;
    output.level[0] = initial.level;
    if trend {
        output.trend[0] = initial.trend;
    }
    if seasonal {
        output.season[..period].copy_from_slice(&initial.season[..period]);
    }
    let start = start_time - 1; // admitted above
    for (offset, &sample) in x.iter().skip(start).enumerate() {
        let i0 = offset + 1;
        let mut forecast = output.level[offset] + if trend { output.trend[offset] } else { 0.0 };
        let previous_season = if seasonal {
            output.season[offset]
        } else if additive {
            0.0
        } else {
            1.0
        };
        if additive {
            forecast += previous_season;
        } else {
            forecast *= previous_season;
        }
        let residual = sample - forecast;
        // The pinned AArch64 GNU build contracts each multiply-add exactly
        // as its fmadd instructions arrange. Making the fusion explicit keeps
        // the port bit-reproducible instead of relying on compiler mood.
        *output.sse = residual.mul_add(residual, *output.sse);
        let deseasonalized = if additive {
            sample - previous_season
        } else {
            sample / previous_season
        };
        output.level[i0] = alpha.mul_add(
            deseasonalized,
            (1.0 - alpha) * (output.level[offset] + output.trend[offset]),
        );
        if trend {
            output.trend[i0] = beta.mul_add(
                output.level[i0] - output.level[offset],
                (1.0 - beta) * output.trend[offset],
            );
        }
        if seasonal {
            let update = if additive {
                sample - output.level[i0]
            } else {
                sample / output.level[i0]
            };
            output.season[offset + period] = gamma.mul_add(update, (1.0 - gamma) * previous_season);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters() -> Parameters {
        Parameters {
            alpha: 0.3,
            beta: 0.1,
            gamma: 0.2,
            start_time: 1,
            period: 2,
            additive: true,
            trend: true,
            seasonal: true,
        }
    }

    #[test]
    fn checked_workspace_rejects_overflow_and_zero_start() {
        let lengths = Lengths {
            x: 4,
            seed: usize::MAX,
            level: 5,
            trend: 5,
            season: usize::MAX,
        };
        let mut p = parameters();
        p.period = usize::MAX;
        assert_eq!(p.validate(lengths), Err(FilterError::WorkspaceOverflow));
        p.period = 2;
        p.start_time = 0;
        assert_eq!(p.validate(lengths), Err(FilterError::InvalidStart));
    }

    #[test]
    fn short_workspace_leaves_all_outputs_unchanged() {
        let (mut sse, mut level, mut trend, mut season) = (7.0, [11.0; 5], [12.0; 5], [13.0; 5]);
        let result = filter(
            &[1.0; 4],
            parameters(),
            Initial {
                level: 2.0,
                trend: 3.0,
                season: &[1.0; 2],
            },
            Output {
                sse: &mut sse,
                level: &mut level,
                trend: &mut trend,
                season: &mut season,
            },
        );
        assert!(matches!(
            result,
            Err(FilterError::ShortBuffer { name: "season", .. })
        ));
        assert_eq!(
            (sse, level, trend, season),
            (7.0, [11.0; 5], [12.0; 5], [13.0; 5])
        );
    }

    #[test]
    fn initialization_only_allows_empty_disabled_workspaces() {
        let mut p = parameters();
        p.start_time = 9;
        p.trend = false;
        p.seasonal = false;
        let (mut sse, mut level) = (7.0, [11.0, 22.0]);
        filter(
            &[],
            p,
            Initial {
                level: 2.0,
                trend: 3.0,
                season: &[],
            },
            Output {
                sse: &mut sse,
                level: &mut level,
                trend: &mut [],
                season: &mut [],
            },
        )
        .unwrap();
        assert_eq!(sse, 7.0);
        assert_eq!(level, [2.0, 22.0]);
    }

    #[test]
    fn pinned_additive_recurrence_matches_gnu() {
        let x: Vec<f64> = (1..=12).map(|v| v as f64).collect();
        let mut sse = 0.0;
        let mut level = vec![0.0; 9];
        let mut trend = vec![0.0; 9];
        let mut season = vec![0.0; 12];
        filter(
            &x,
            Parameters {
                alpha: 0.3,
                beta: 0.1,
                gamma: 0.2,
                start_time: 5,
                period: 4,
                additive: true,
                trend: true,
                seasonal: true,
            },
            Initial {
                level: 2.0,
                trend: 1.0,
                season: &[0.0; 4],
            },
            Output {
                sse: &mut sse,
                level: &mut level,
                trend: &mut trend,
                season: &mut season,
            },
        )
        .unwrap();
        assert_eq!(sse.to_bits(), 6.782_000_467_141_089_f64.to_bits());
        assert_eq!(level[1].to_bits(), 3.5999999999999996f64.to_bits());
        assert_eq!(season[4].to_bits(), 0.280_000_000_000_000_1_f64.to_bits());
    }
}
