//! Host libm entry points used where GNU's C source delegates rounding to
//! the platform math library. Rust's intrinsics are correctly rounded for
//! many inputs but are not bit-identical to the host libm for tanh/atanh.
//! This is the workspace's single audited FFI adapter for those routines.
//! Non-hosted targets retain the intrinsic fallback so the portable wasm
//! build keeps compiling; GNU bit-exactness is a hosted-platform contract.

/// Apply KernSmooth's linear binning kernel to a caller-owned output buffer.
///
/// This is a safe Rust translation of linbin.f from KernSmooth 2.23-27.
/// Copyright (C) 1995 M. P. Wand. Unlimited use and distribution.
pub fn kernsmooth_linbin(
    values: &[f64],
    lower: f64,
    upper: f64,
    truncate: bool,
    bins: &mut [f64],
) -> Option<()> {
    let count = bins.len();
    if count < 2 || !values.iter().all(|value| value.is_finite()) {
        return None;
    }
    let delta = (upper - lower) / (count - 1) as f64;
    if !delta.is_finite() || delta <= 0.0 {
        return None;
    }

    bins.fill(0.0);
    let countf = count as f64;
    for &value in values {
        let location = (value - lower) / delta + 1.0;
        if location >= 1.0 && location < countf {
            let index = location as usize;
            let fraction = location - index as f64;
            bins[index - 1] += 1.0 - fraction;
            bins[index] += fraction;
        } else if !truncate {
            bins[if location < 1.0 { 0 } else { count - 1 }] += 1.0;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::kernsmooth_linbin;

    #[test]
    fn linbin_splits_mass_between_neighboring_bins() {
        let mut bins = [99.0; 5];
        assert_eq!(
            kernsmooth_linbin(&[0.375], 0.0, 1.0, true, &mut bins),
            Some(())
        );
        assert_eq!(bins, [0.0, 0.5, 0.5, 0.0, 0.0]);
    }

    #[test]
    fn linbin_places_exact_grid_points_in_their_bin() {
        let mut bins = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin(&[0.5], 0.0, 1.0, true, &mut bins),
            Some(())
        );
        assert_eq!(bins, [0.0, 0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn linbin_truncates_or_accumulates_outside_values() {
        let mut truncated = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin(&[-1.0, 2.0], 0.0, 1.0, true, &mut truncated),
            Some(())
        );
        assert_eq!(truncated, [0.0; 5]);

        let mut kept = [0.0; 5];
        assert_eq!(
            kernsmooth_linbin(&[-1.0, 2.0], 0.0, 1.0, false, &mut kept),
            Some(())
        );
        assert_eq!(kept, [1.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn linbin_rejects_invalid_input_without_touching_bins() {
        let mut bins = [7.0; 5];
        assert_eq!(kernsmooth_linbin(&[0.4], 1.0, 1.0, true, &mut bins), None);
        assert_eq!(
            kernsmooth_linbin(&[f64::NAN], 0.0, 1.0, true, &mut bins),
            None
        );
        assert_eq!(
            kernsmooth_linbin(&[0.4], 0.0, 1.0, true, &mut bins[..1]),
            None
        );
        assert_eq!(bins, [7.0; 5]);
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "windows")))]
unsafe extern "C" {
    fn tanh(x: f64) -> f64;
    fn atanh(x: f64) -> f64;
    fn log(x: f64) -> f64;
    fn exp(x: f64) -> f64;
}

#[cfg(not(any(target_arch = "wasm32", target_os = "windows")))]
pub fn host_tanh(x: f64) -> f64 {
    unsafe { tanh(x) }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "windows")))]
pub fn host_atanh(x: f64) -> f64 {
    unsafe { atanh(x) }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "windows")))]
pub fn host_log(x: f64) -> f64 {
    unsafe { log(x) }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "windows")))]
pub fn host_exp(x: f64) -> f64 {
    unsafe { exp(x) }
}

#[cfg(any(target_arch = "wasm32", target_os = "windows"))]
pub fn host_tanh(x: f64) -> f64 {
    x.tanh()
}

#[cfg(any(target_arch = "wasm32", target_os = "windows"))]
pub fn host_atanh(x: f64) -> f64 {
    x.atanh()
}

#[cfg(any(target_arch = "wasm32", target_os = "windows"))]
pub fn host_log(x: f64) -> f64 {
    x.ln()
}

#[cfg(any(target_arch = "wasm32", target_os = "windows"))]
pub fn host_exp(x: f64) -> f64 {
    x.exp()
}
