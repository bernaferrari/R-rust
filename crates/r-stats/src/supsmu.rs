//! Friedman's super smoother exactly as the Fortran in ppr.f arranges —
//! running-line fits at the three tweeter/midrange/woofer spans,
//! cross-validated span selection with the bass tone adjustment, the PPR
//! smoothing-spline branch, and GNU's optional smoother trace events.
//!
//! The mutable `/spsmooth/` controls arrive as an immutable snapshot of the
//! session-owned COMMON record. Numerical code never reaches back into runtime
//! state; it returns owned trace events for the adapter to publish.

// The Fortran port keeps the original's indexed loop shapes exactly.
#![allow(clippy::needless_range_loop)]

use r_core::heap::StatsFortranCommon;

/// One trace line emitted by ppr.f's smooth/spline helpers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TraceEvent {
    Smooth {
        span: f64,
        iper: i32,
        variance: f64,
        covariance: f64,
    },
    Spline {
        df: f64,
        gcvpen: f64,
        ismethod: i32,
        lambda: f64,
        edf: f64,
    },
}

#[derive(Clone, Copy)]
struct Input<'a> {
    x: &'a [f64],
    y: &'a [f64],
    weights: &'a [f64],
}

#[derive(Clone, Copy)]
struct Plan {
    periodic: bool,
    variance: f64,
    span: f64,
    bandwidth: usize,
    crossvalidate: bool,
}

impl Plan {
    fn new(
        n: usize,
        span: f64,
        periodic: bool,
        variance: f64,
        crossvalidate: bool,
    ) -> Option<Self> {
        let bandwidth = (0.5 * span * n as f64 + 0.5).trunc().max(2.0);
        if !bandwidth.is_finite()
            || bandwidth > i32::MAX as f64
            || (periodic && bandwidth >= n as f64)
        {
            return None;
        }
        Some(Self {
            periodic,
            variance,
            span,
            bandwidth: bandwidth as usize,
            crossvalidate,
        })
    }
}

/// The running-lines smoother exactly as the Fortran smooth arranges. The
/// online mean/variance recurrence uses explicit fused multiply-adds in the
/// same operand order as the pinned AArch64 build; this is the distinction
/// between GNU's exact running-window rounding and a mathematically
/// equivalent but visibly different IEEE lane.
fn smooth(
    input: Input<'_>,
    plan: Plan,
    smo: &mut [f64],
    acvr: &mut [f64],
    trace: Option<&mut Vec<TraceEvent>>,
) {
    let n = input.x.len();
    let bw = plan.bandwidth as i64;
    let ni = n as i64;
    let (mut xm, mut ym, mut var, mut cvar, mut total) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let count = (2 * plan.bandwidth + 1).min(n);
    for i in 1..=count {
        let j = if plan.periodic {
            i as i64 - bw - 1
        } else {
            i as i64
        };
        let (index, x) = if j >= 1 {
            let index = (j - 1) as usize;
            (index, input.x[index])
        } else {
            let index = (ni + j - 1) as usize;
            (index, input.x[index] - 1.0)
        };
        let w = input.weights[index];
        let before = total;
        total += w;
        if total > 0.0 {
            xm = before.mul_add(xm, w * x) / total;
            ym = before.mul_add(ym, w * input.y[index]) / total;
        }
        let delta = if before > 0.0 {
            total * w * (x - xm) / before
        } else {
            0.0
        };
        var = delta.mul_add(x - xm, var);
        cvar = delta.mul_add(input.y[index] - ym, cvar);
    }

    for j in 1..=n {
        let out = j as i64 - bw - 1;
        let new = j as i64 + bw;
        if plan.periodic || (out >= 1 && new <= ni) {
            let (out, new, xo, xi) = if out < 1 {
                let out = (ni + out - 1) as usize;
                let new = (new - 1) as usize;
                (out, new, input.x[out] - 1.0, input.x[new])
            } else if new > ni {
                let out = (out - 1) as usize;
                let new = (new - ni - 1) as usize;
                (out, new, input.x[out], input.x[new] + 1.0)
            } else {
                let out = (out - 1) as usize;
                let new = (new - 1) as usize;
                (out, new, input.x[out], input.x[new])
            };
            let w = input.weights[out];
            let before = total;
            total -= w;
            let delta = if total > 0.0 {
                before * w * (xo - xm) / total
            } else {
                0.0
            };
            var = (-delta).mul_add(xo - xm, var);
            cvar = (-delta).mul_add(input.y[out] - ym, cvar);
            if total > 0.0 {
                xm = before.mul_add(xm, -(w * xo)) / total;
                ym = before.mul_add(ym, -(w * input.y[out])) / total;
            }
            let w = input.weights[new];
            let before = total;
            total += w;
            if total > 0.0 {
                xm = before.mul_add(xm, w * xi) / total;
                ym = before.mul_add(ym, w * input.y[new]) / total;
            }
            let delta = if before > 0.0 {
                total * w * (xi - xm) / before
            } else {
                0.0
            };
            var = delta.mul_add(xi - xm, var);
            cvar = delta.mul_add(input.y[new] - ym, cvar);
        }
        let i = j - 1;
        let slope = if var > plan.variance { cvar / var } else { 0.0 };
        smo[i] = slope.mul_add(input.x[i] - xm, ym);
        if plan.crossvalidate {
            let mut h = if total > 0.0 { 1.0 / total } else { 0.0 };
            if var > plan.variance {
                let deviation = input.x[i] - xm;
                h += deviation * deviation / var;
            }
            let a = 1.0 - input.weights[i] * h;
            acvr[i] = if a > 0.0 {
                (input.y[i] - smo[i]).abs() / a
            } else if i > 0 {
                acvr[i - 1]
            } else {
                0.0
            };
        }
    }

    if let Some(events) = trace {
        events.push(TraceEvent::Smooth {
            span: plan.span,
            iper: (if plan.crossvalidate { 1 } else { -1 }) * (if plan.periodic { 2 } else { 1 }),
            variance: var,
            covariance: cvar,
        });
    }

    // Tied-x recomputation exactly as the Fortran arranges: runs of equal
    // abscissa values answer the weighted mean of their fitted values.
    let mut j = 0usize;
    while j < n {
        let start = j;
        let mut sy = smo[j] * input.weights[j];
        let mut sum = input.weights[j];
        while j + 1 < n && input.x[j + 1] <= input.x[j] {
            j += 1;
            sy = smo[j].mul_add(input.weights[j], sy);
            sum += input.weights[j];
        }
        if j > start {
            smo[start..=j].fill(if sum > 0.0 { sy / sum } else { 0.0 });
        }
        j += 1;
    }
}

/// Admission failure for the registered ten-argument Fortran entry. GNU has
/// no validation layer; these diagnostics belong to the checked boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeError {
    ObservationCount,
    ShortBuffer,
    NonfiniteInput,
    UnorderedAbscissae,
    TooFewObservations,
    NonfiniteSpan,
    WorkspaceOverflow,
    PeriodicSpan,
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ObservationCount => {
                "supersmoother requires a positive representable observation count"
            }
            Self::ShortBuffer => "short supersmoother observation or output buffer",
            Self::NonfiniteInput => "supersmoother observations must be finite",
            Self::UnorderedAbscissae => "supersmoother abscissae must be ordered",
            Self::TooFewObservations => {
                "nonconstant supersmoother requires at least four observations"
            }
            Self::NonfiniteSpan => "supersmoother span must be finite",
            Self::WorkspaceOverflow => "supersmoother workspace overflow",
            Self::PeriodicSpan => "supersmoother periodic span exceeds its observation buffer",
        })
    }
}

impl std::error::Error for NativeError {}

#[derive(Clone, Copy)]
enum Branch {
    Constant,
    Running { span: f64 },
    Spline,
}

#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f validate_native input set
fn validate_native(
    n: usize,
    x: &[f64],
    y: &[f64],
    w: &[f64],
    iper: i32,
    span: f64,
    smo_len: usize,
    sc_len: usize,
    edf_len: usize,
    common: &StatsFortranCommon,
) -> Result<(Branch, bool, f64), NativeError> {
    if n == 0 || n > i32::MAX as usize {
        return Err(NativeError::ObservationCount);
    }
    if x.len() < n || y.len() < n || w.len() < n || smo_len < n {
        return Err(NativeError::ShortBuffer);
    }
    if x[..n]
        .iter()
        .chain(&y[..n])
        .chain(&w[..n])
        .any(|value| !value.is_finite())
    {
        return Err(NativeError::NonfiniteInput);
    }
    if x[n - 1] <= x[0] {
        return Ok((Branch::Constant, false, 0.0));
    }
    if n < 4 {
        return Err(NativeError::TooFewObservations);
    }
    if x[..n].windows(2).any(|pair| pair[0] > pair[1]) {
        return Err(NativeError::UnorderedAbscissae);
    }

    let mut i = (n / 4).max(1);
    let mut j = (3 * i).min(n);
    let mut scale = x[j - 1] - x[i - 1];
    while scale <= 0.0 {
        if j < n {
            j += 1;
        }
        if i > 1 {
            i -= 1;
        }
        scale = x[j - 1] - x[i - 1];
    }
    let scaled = common.supsmu_eps * scale;
    let variance = scaled * scaled;
    let periodic = iper == 2 && x[0] >= 0.0 && x[n - 1] <= 1.0;

    if common.ismethod != 0 {
        // splineAA's shifted local scratch uses positions n..6n-1 (1-based)
        // for dx/dy/dw/dsmo/lev, so the last column of the nominal (n,7)
        // workspace genuinely remains unread.
        if sc_len
            < 6usize
                .checked_mul(n)
                .and_then(|v| v.checked_sub(1))
                .ok_or(NativeError::WorkspaceOverflow)?
            || edf_len < 1
        {
            return Err(NativeError::ShortBuffer);
        }
        return Ok((Branch::Spline, periodic, variance));
    }

    if !span.is_finite() {
        return Err(NativeError::NonfiniteSpan);
    }
    let width = if span > 0.0 {
        n
    } else {
        n.checked_mul(7).ok_or(NativeError::WorkspaceOverflow)?
    };
    if sc_len < width {
        return Err(NativeError::ShortBuffer);
    }
    if span <= 0.0 && edf_len < 1 {
        return Err(NativeError::ShortBuffer);
    }
    let probe_span = if span > 0.0 {
        span
    } else {
        common.supsmu_spans[2]
    };
    if Plan::new(n, probe_span, periodic, variance, true).is_none() {
        return Err(NativeError::PeriodicSpan);
    }
    Ok((Branch::Running { span }, periodic, variance))
}

/// ppr.f's spline/splineAA branch. The five work arrays are contiguous but
/// shifted by n-1 in the caller's flat scratch exactly as the Fortran actual
/// arguments `sc(n,1)` through `sc(n,5)` arrange.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f spline branch scratch association
fn spline_branch(
    n: usize,
    x: &[f64],
    y: &[f64],
    w: &[f64],
    smo: &mut [f64],
    edf: &mut [f64],
    sc: &mut [f64],
    common: &StatsFortranCommon,
    trace: &mut Vec<TraceEvent>,
) {
    let start = n - 1;
    let used = &mut sc[start..start + 5 * n];
    let (dx, rest) = used.split_at_mut(n);
    let (dy, rest) = rest.split_at_mut(n);
    let (dw, rest) = rest.split_at_mut(n);
    let (dsmo, lev) = rest.split_at_mut(n);
    for i in 0..n {
        dx[i] = (x[i] - x[0]) / (x[n - 1] - x[0]);
        dy[i] = y[i];
        dw[i] = w[i];
    }
    let nk = n.min(15);
    let mut knot = [0.0_f64; 29];
    knot[..4].fill(dx[0]);
    knot[nk..nk + 4].fill(dx[n - 1]);
    for i in 5..=nk {
        // Fortran real(i-4) is single precision before the division.
        let p = ((n - 1) as f32 * (i - 4) as f32 / (nk - 3) as f32) as f64;
        let ip = p.trunc() as usize;
        let p = p - p.trunc();
        knot[i - 1] = (1.0 - p) * dx[ip] + p * dx[ip + 1];
    }
    let (icrit, df1) = if common.ismethod == 1 {
        (3, common.df)
    } else {
        (1, 0.0)
    };
    let fit = crate::spline::rbart_fit(
        common.gcvpen,
        df1,
        dx,
        dy,
        dw,
        0.0,
        &knot[..nk + 4],
        icrit,
        0,
        500,
        false,
        0.0,
        0.0,
        1.5,
        1.0e-2,
        0.000244,
        n,
        4,
        1,
    );
    smo[..n].copy_from_slice(&fit.ty[..n]);
    dsmo[..n].copy_from_slice(&fit.ty[..n]);
    lev[..n].copy_from_slice(&fit.lev[..n]);
    let edf_value = fit.lev[..n].iter().sum::<f64>();
    edf[0] = edf_value;
    if common.trace {
        trace.push(TraceEvent::Spline {
            df: common.df,
            gcvpen: common.gcvpen,
            ismethod: common.ismethod,
            lambda: fit.spar,
            edf: edf_value,
        });
    }
}

/// Run the registered Fortran entry over caller-owned buffers and return the
/// owned trace events GNU would print while it ran. `smo`, `sc`, and `edf`
/// are prefixed exactly as GNU writes them; caller tails remain the adapter's
/// responsibility.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f supsmu entrypoint signature
pub fn supsmu_native(
    n: usize,
    x: &[f64],
    y: &[f64],
    w: &[f64],
    iper: i32,
    span: f64,
    alpha: f64,
    smo: &mut [f64],
    sc: &mut [f64],
    edf: &mut [f64],
    common: &StatsFortranCommon,
) -> Result<Vec<TraceEvent>, NativeError> {
    let (branch, periodic, variance) = validate_native(
        n,
        x,
        y,
        w,
        iper,
        span,
        smo.len(),
        sc.len(),
        edf.len(),
        common,
    )?;
    let x = &x[..n];
    let y = &y[..n];
    let w = &w[..n];
    let input = Input { x, y, weights: w };
    let mut events = Vec::new();
    let mut trace = if common.trace {
        Some(&mut events)
    } else {
        None
    };

    match branch {
        Branch::Constant => {
            let mut sy = 0.0;
            let mut sw = 0.0;
            for j in 0..n {
                sy += w[j] * y[j];
                sw += w[j];
            }
            smo[..n].fill(if sw > 0.0 { sy / sw } else { 0.0 });
        }
        Branch::Spline => {
            spline_branch(n, x, y, w, smo, edf, sc, common, &mut events);
        }
        Branch::Running { span } if span > 0.0 => {
            let plan =
                Plan::new(n, span, periodic, variance, true).ok_or(NativeError::PeriodicSpan)?;
            smooth(input, plan, &mut smo[..n], &mut sc[..n], trace);
        }
        Branch::Running { .. } => {
            // Cross-validation. Column 7 first carries each raw acvr vector,
            // then the selected span; columns two and four are overwritten by
            // the smoothed span sequence and interpolation input respectively.
            let mut h = vec![0.0; n];
            {
                let scratch = &mut sc[..7 * n];
                let (columns, selected) = scratch.split_at_mut(6 * n);
                for (column, &span_i) in common.supsmu_spans.iter().enumerate() {
                    let pair = &mut columns[2 * column * n..2 * (column + 1) * n];
                    let (fit, error) = pair.split_at_mut(n);
                    let plan = Plan::new(n, span_i, periodic, variance, true)
                        .expect("default spans bounded by validated observation count");
                    smooth(input, plan, fit, selected, trace.as_deref_mut());
                    let plan = Plan::new(n, common.supsmu_spans[1], periodic, variance, false)
                        .expect("default span bounded");
                    smooth(
                        Input {
                            x,
                            y: selected,
                            weights: w,
                        },
                        plan,
                        error,
                        &mut h,
                        trace.as_deref_mut(),
                    );
                }
                for row in 0..n {
                    let mut resmin = common.supsmu_big;
                    for column in 0..3 {
                        let error = columns[(2 * column + 1) * n + row];
                        if error < resmin {
                            resmin = error;
                            selected[row] = common.supsmu_spans[column];
                        }
                    }
                    if alpha > 0.0 && alpha <= 10.0 && resmin < columns[5 * n + row] && resmin > 0.0
                    {
                        selected[row] += (common.supsmu_spans[2] - selected[row])
                            * (resmin / columns[5 * n + row])
                                .max(common.supsmu_sml)
                                .powf(10.0 - alpha);
                    }
                }
                let plan = Plan::new(n, common.supsmu_spans[1], periodic, variance, false)
                    .expect("default span bounded");
                smooth(
                    Input {
                        x,
                        y: selected,
                        weights: w,
                    },
                    plan,
                    &mut columns[n..2 * n],
                    &mut h,
                    trace.as_deref_mut(),
                );
                let (left, right) = columns.split_at_mut(3 * n);
                let (target, right) = right.split_at_mut(n);
                for row in 0..n {
                    left[n + row] =
                        left[n + row].clamp(common.supsmu_spans[0], common.supsmu_spans[2]);
                    let mut f = left[n + row] - common.supsmu_spans[1];
                    target[row] = if f < 0.0 {
                        f = -f / (common.supsmu_spans[1] - common.supsmu_spans[0]);
                        (1.0 - f) * left[2 * n + row] + f * left[row]
                    } else {
                        f /= common.supsmu_spans[2] - common.supsmu_spans[1];
                        (1.0 - f) * left[2 * n + row] + f * right[row]
                    };
                }
                let plan = Plan::new(n, common.supsmu_spans[0], periodic, variance, false)
                    .expect("default span bounded");
                smooth(
                    Input {
                        x,
                        y: target,
                        weights: w,
                    },
                    plan,
                    &mut smo[..n],
                    &mut h,
                    trace,
                );
            }
            edf[0] = 0.0;
        }
    }
    Ok(events)
}

/// The public default super smoother entry (`ismethod = 0`, no trace) used by
/// the R-level wrapper. It shares the registered kernel's exact arithmetic.
pub fn supsmu(x: &[f64], y: &[f64], w: &[f64], iper: i32, span: f64, alpha: f64) -> Vec<f64> {
    let n = x.len();
    let mut smo = vec![0.0; n];
    if n == 0 {
        return smo;
    }
    let mut sc = vec![0.0; 7 * n];
    let mut edf = vec![0.0];
    let common = StatsFortranCommon::default();
    // The historical public wrapper accepted shapes the checked native
    // boundary rejects; for valid statistical inputs this is the same kernel.
    let _ = supsmu_native(
        n, x, y, w, iper, span, alpha, &mut smo, &mut sc, &mut edf, &common,
    );
    smo
}

/// PPR's internal smoothing dispatch. `sc` is the flat seven-column scratch
/// slice passed as supsmu's workspace; spline uses its shifted contiguous
/// arrangement exactly as Fortran argument association arranges.
#[allow(clippy::too_many_arguments)] // mirrors Fortran ppr.f internal supsmu dispatch
pub(crate) fn supsmu_ppr(
    common: &StatsFortranCommon,
    n: usize,
    x: &[f64],
    y: &[f64],
    w: &[f64],
    span: f64,
    alpha: f64,
    smo: &mut [f64],
    sc: &mut [f64],
    edf: &mut f64,
    trace: &mut Vec<TraceEvent>,
) -> Result<(), NativeError> {
    if x[n - 1] <= x[0] {
        let mut sy = 0.0;
        let mut sw = 0.0;
        for j in 0..n {
            sy += w[j] * y[j];
            sw += w[j];
        }
        smo[..n].fill(if sw > 0.0 { sy / sw } else { 0.0 });
        return Ok(());
    }
    if common.ismethod != 0 {
        let mut edf_buf = [*edf];
        spline_branch(n, x, y, w, smo, &mut edf_buf, sc, common, trace);
        *edf = edf_buf[0];
        return Ok(());
    }
    // Reuse the native engine while discarding its duplicate event vector:
    // internal events must append in invocation order to the caller's stream.
    let before = trace.len();
    let mut edf_buf = [*edf];
    let events = supsmu_native(n, x, y, w, 1, span, alpha, smo, sc, &mut edf_buf, common)?;
    *edf = edf_buf[0];
    trace.splice(before..before, events);
    Ok(())
}
