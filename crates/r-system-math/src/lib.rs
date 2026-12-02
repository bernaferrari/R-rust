//! Host libm entry points used where GNU's C source delegates rounding to
//! the platform math library. Rust's intrinsics are correctly rounded for
//! many inputs but are not bit-identical to the host libm for tanh/atanh.
//! This is the workspace's single audited FFI adapter for those routines.
//! Non-hosted targets retain the intrinsic fallback so the portable wasm
//! build keeps compiling; GNU bit-exactness is a hosted-platform contract.

unsafe extern "C" {
    fn rport_kernsmooth_linbin(
        values: *const f64,
        length: u32,
        lower: f64,
        upper: f64,
        count: u32,
        truncate: i32,
        bins: *mut f64,
    );
}

/// Apply KernSmooth's linear binning kernel to a caller-owned output buffer.
pub fn kernsmooth_linbin(
    values: &[f64],
    lower: f64,
    upper: f64,
    truncate: bool,
    bins: &mut [f64],
) -> Option<()> {
    let length = u32::try_from(values.len()).ok()?;
    let count = u32::try_from(bins.len()).ok()?;
    if count < 2 || !values.iter().all(|value| value.is_finite()) {
        return None;
    }
    let delta = (upper - lower) / f64::from(count - 1);
    if !delta.is_finite() || delta <= 0.0 {
        return None;
    }
    // The slice lengths bound every C read and write. The routine keeps
    // no pointers, and Rust's exclusive borrow prevents output aliasing.
    unsafe {
        rport_kernsmooth_linbin(
            values.as_ptr(),
            length,
            lower,
            upper,
            count,
            i32::from(truncate),
            bins.as_mut_ptr(),
        )
    };
    Some(())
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
