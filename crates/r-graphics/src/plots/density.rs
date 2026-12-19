//! Kernel density estimation and stem-and-leaf displays — `density` and `stem`.

use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args, reals_of_value};

/// density(x, bw, adjust, kernel, n, from, to, cut) — GNU's
/// density.default exactly: nrd0 bandwidth, the extended lo/up
/// range, BinDist linear mass binning, gaussian kernel ordinates
/// mirrored over 2n, circular convolution (direct, mathematically
/// identical to the FFT for this symmetric kernel), linear
/// interpolation onto the user grid.
pub fn density_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "bw",
            "adjust",
            "kernel",
            "weights",
            "window",
            "width",
            "give.Rkern",
            "subdensity",
            "warnWbw",
            "n",
            "from",
            "to",
            "cut",
            "ext",
        ],
    )?;
    let xs_all = reals_of_value(heap, slots[0].unwrap_or(ValueId::NIL)).map_err(RSignal::from)?;
    let xs: Vec<f64> = xs_all.iter().copied().filter(|x| x.is_finite()).collect();
    let nx = xs.len();
    let n_big = xs_all.len().max(1);
    if nx < 2 {
        return Err(EvalError::TypeError(
            "need at least 2 points to select a bandwidth automatically",
        )
        .into());
    }
    let adjust = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let cut = slots[13]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(3.0);
    let ext = slots[14]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(4.0);
    // bw.nrd0 exactly as GNU: 0.9 * min(sd, iqr/1.34) * nx^(-1/5),
    // with the zero-floor fallback to sd then to 1.
    let mean = xs.iter().sum::<f64>() / nx as f64;
    let sd = (xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (nx - 1) as f64).sqrt();
    let mut sorted = xs.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Quartiles exactly as GNU's quantile type 7 at 0.25/0.75.
    let quantile7 = |p: f64| -> f64 {
        let h = (nx - 1) as f64 * p + 1.0;
        let hf = h.floor();
        let idx = (hf as usize).saturating_sub(1).min(nx - 1);
        let nxt = (idx + 1).min(nx - 1);
        sorted[idx] + (h - hf) * (sorted[nxt] - sorted[idx])
    };
    let iqr = quantile7(0.75) - quantile7(0.25);
    let lo_bw = sd.min(iqr / 1.34);
    let base_bw = if lo_bw > 0.0 {
        lo_bw
    } else if sd > 0.0 {
        sd
    } else {
        1.0
    };
    let bw = match slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
    {
        Some(explicit) if explicit.is_finite() && explicit > 0.0 => adjust * explicit,
        _ => adjust * 0.9 * base_bw * (nx as f64).powf(-0.2),
    };
    // Grid exactly as GNU: from/to then the extended lo/up.
    let xmin = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let xmax = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let from = slots[11]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(xmin - cut * bw);
    let to = slots[12]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(xmax + cut * bw);
    let lo = from - ext * bw;
    let up = to + ext * bw;
    // n forced up to 512 then to a power of two exactly as GNU.
    let n_user = slots[10]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(512.0) as usize;
    let mut n = n_user.max(512);
    if n > 512 {
        n = 1usize << ((n as f64).log2().ceil() as usize);
    }
    // BinDist exactly as GNU: linear mass distribution into adjacent
    // bins over (lo, up) with the edge-bin rules.
    let mut binned = vec![0.0f64; 2 * n];
    let xdelta = (up - lo) / (n - 1) as f64;
    let ixmax = n as i64 - 2;
    let weights: Vec<f64> = vec![1.0 / nx as f64; nx];
    for (i, &xi) in xs.iter().enumerate() {
        let xpos = (xi - lo) / xdelta;
        let ix = xpos.floor() as i64;
        let fx = xpos - ix as f64;
        let wi = weights[i];
        if ix >= 0 && ix <= ixmax {
            binned[ix as usize] += (1.0 - fx) * wi;
            binned[(ix + 1) as usize] += fx * wi;
        } else if ix == -1 {
            binned[0] += fx * wi;
        } else if ix == ixmax + 1 {
            binned[ix as usize] += (1.0 - fx) * wi;
        }
    }
    let tot_mass = nx as f64 / n_big as f64;
    for v in binned.iter_mut() {
        *v *= tot_mass;
    }
    // Kernel ordinates exactly as GNU: seq(0, (2n-1)/(n-1)*(up-lo),
    // length 2n) with the mirrored negative second half, gaussian
    // density at sd = bw.
    let span = (2 * n - 1) as f64 / (n - 1) as f64 * (up - lo);
    let mut kords = vec![0.0f64; 2 * n];
    for (i, k) in kords.iter_mut().enumerate() {
        *k = span * i as f64 / (2 * n - 1) as f64;
    }
    for i in (n + 1)..(2 * n) {
        kords[i] = -kords[2 * n - i];
    }
    let inv_bw_sqrt2pi = 1.0 / (bw * (2.0 * std::f64::consts::PI).sqrt());
    for k in kords.iter_mut() {
        let z = *k / bw;
        *k = inv_bw_sqrt2pi * (-0.5 * z * z).exp();
    }
    // Circular convolution directly — mathematically identical to
    // GNU's FFT convolution for this symmetric kernel; divided by
    // the length exactly as the manual inverse-fft scaling.
    let two_n = 2 * n;
    let mut conv = vec![0.0f64; n];
    for (t, out) in conv.iter_mut().enumerate() {
        let mut acc = 0.0;
        for (s, &b) in binned.iter().enumerate() {
            if b != 0.0 {
                let idx = (t + two_n - s) % two_n;
                acc += b * kords[idx];
            }
        }
        // No normalization — the fft inverse's internal scaling and
        // the manual division cancel exactly in GNU's composition.
        *out = acc.max(0.0);
    }
    // xords and linear interpolation onto the user grid exactly as
    // approx(xords, kords, x).
    let xords: Vec<f64> = (0..n)
        .map(|i| lo + (up - lo) * i as f64 / (n - 1) as f64)
        .collect();
    let x_out: Vec<f64> = (0..n_user)
        .map(|i| {
            if n_user > 1 {
                from + (to - from) * i as f64 / (n_user - 1) as f64
            } else {
                from
            }
        })
        .collect();
    let y_out: Vec<f64> = x_out
        .iter()
        .map(|&xq| {
            // Linear interpolation exactly as GNU's approx.
            if xq <= xords[0] {
                return conv[0];
            }
            if xq >= xords[n - 1] {
                return conv[n - 1];
            }
            let pos = (xq - lo) / xdelta;
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(n - 1);
            let frac = pos - i0 as f64;
            conv[i0] + frac * (conv[i1] - conv[i0])
        })
        .collect();
    // The density object exactly as GNU's named structure.
    let x_obj = heap.alloc(RObject::Real(x_out));
    let y_obj = heap.alloc(RObject::Real(y_out));
    let bw_obj = heap.alloc(RObject::Real(vec![bw]));
    let n_obj = heap.alloc(RObject::Real(vec![nx as f64]));
    let list = heap.alloc(RObject::List(vec![x_obj, y_obj, bw_obj, n_obj]));
    let names_vec: Vec<r_core::intern::InternedStr> = ["x", "y", "bw", "n"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let names_obj = heap.alloc(RObject::String(names_vec));
    let result = copy_with_attrib(heap, interner, list, "names", names_obj)?;
    // class(d) == "density" exactly as GNU's structure(class) stamp.
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("density")]));
    let result = copy_with_attrib(heap, interner, result, "class", class_obj)?;
    heap.eval.visible = false;
    Ok(result)
}

/// stem(x, scale, width, atom) — GNU's stem.c ported exactly: the
/// rounding-scale selection, mu switching, cell alignment, and row
/// printing verbatim including the truncating casts.
pub fn stem_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "scale", "width", "atom"],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let mut xs: Vec<f64> = reals_of_value(heap, input)
        .map_err(RSignal::from)?
        .into_iter()
        .filter(|x| x.is_finite())
        .collect();
    let n = xs.len();
    if n == 0 {
        return Err(EvalError::TypeError("no finite and non-missing values").into());
    }
    let scale = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let width = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(80.0) as i64;
    let atom = slots[3]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1e-8);
    if scale <= 0.0 {
        return Err(EvalError::TypeError("'scale' must be positive").into());
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::from("\n");
    let mut mu = 10.0f64;
    let mut c: f64;
    if xs[n - 1] > xs[0] {
        let r = atom + (xs[n - 1] - xs[0]) / scale;
        c = 10f64.powi((1.0 - r.log10().floor()) as i32);
        let mm = (2i32).min((0i32).max((r * c / 25.0) as i32));
        let k = 3 * mm + 2 - 150 / (n as i32 + 50);
        if (k - 1) * (k - 2) * (k - 5) == 0 {
            c *= 10.0;
        }
        let mut x1 = xs[0].abs();
        let x2 = xs[n - 1].abs();
        if x2 > x1 {
            x1 = x2;
        }
        while x1 * c > i32::MAX as f64 {
            c /= 10.0;
        }
        if k * (k - 4) * (k - 8) == 0 {
            mu = 5.0;
        }
        if (k - 1) * (k - 5) * (k - 6) == 0 {
            mu = 20.0;
        }
    } else {
        let r = atom + xs[0].abs() / scale;
        c = 10f64.powi((1.0 - r.log10().floor()) as i32);
    }
    // rnd — GNU's exact truncating arithmetic: the +-0.5 shift with
    // truncation toward zero at the integer casts.
    let rnd = |u: f64, c: f64| -> f64 { if u < 0.0 { u * c - 0.5 } else { u * c + 0.5 } };
    let xlow = rnd(xs[0], c);
    let xhigh = rnd(xs[n - 1], c);
    let lo_nd = (xlow / mu).floor() * mu;
    let hi_nd = (xhigh / mu).floor() * mu;
    let ldigits = if lo_nd < 0.0 {
        (-lo_nd).log10().floor() as i64 + 1
    } else {
        0
    };
    let hdigits = if hi_nd > 0.0 {
        hi_nd.log10().floor() as i64
    } else {
        0
    };
    let ndigits = ldigits.max(hdigits);
    // Starting cell exactly as GNU's alignment.
    let mut lo = (xs[0] * c / mu).floor() * mu;
    if lo < 0.0 && (xs[0] * c).floor() == lo {
        lo -= mu;
    }
    let mut hi = lo + mu;
    if (xs[0] * c + 0.5).floor() > hi {
        lo = hi;
        hi = lo + mu;
    }
    let pdigits = 1 - (c.log10() + 0.5).floor() as i64;
    out.push_str("  The decimal point is ");
    if pdigits == 0 {
        out.push_str("at the |\n\n");
    } else {
        out.push_str(&format!(
            "{} digit(s) to the {} of the |\n\n",
            pdigits.abs(),
            if pdigits > 0 { "right" } else { "left" }
        ));
    }
    let stem_print = |close: i64, dist: i64, out: &mut String| {
        if close / 10 == 0 && dist < 0 {
            out.push_str(&format!("  {:>width$} | ", "-0", width = ndigits as usize));
        } else {
            out.push_str(&format!(
                "  {:>width$} | ",
                close / 10,
                width = ndigits as usize
            ));
        }
    };
    let mut i = 0usize;
    loop {
        if lo < 0.0 {
            stem_print(hi as i64, lo as i64, &mut out);
        } else {
            stem_print(lo as i64, hi as i64, &mut out);
        }
        let mut j = 0i64;
        loop {
            let xi = rnd(xs[i], c) as i64;
            if (hi == 0.0 && xs[i] >= 0.0)
                || (lo < 0.0 && xi > hi as i64)
                || (lo >= 0.0 && xi >= hi as i64)
            {
                break;
            }
            j += 1;
            if j <= width - 12 {
                out.push_str(&format!("{}", xi.abs() % 10));
            }
            i += 1;
            if i >= n {
                break;
            }
        }
        if j > width {
            out.push_str(&format!("+{}", j - width));
        }
        out.push('\n');
        if i >= n {
            break;
        }
        hi += mu;
        lo += mu;
    }
    // The trailing newline exactly as stem.c's final Rprintf.
    out.push('\n');
    heap.emit(&out);
    Ok(ValueId::NIL)
}
