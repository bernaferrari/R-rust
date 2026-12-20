//! Host entry points used where GNU's C source delegates numerical behavior
//! to the platform math library or process timing to the operating system.
//! Rust's intrinsics are correctly rounded for many inputs but are not
//! bit-identical to the host libm for tanh/atanh. This is the workspace's
//! audited FFI adapter for those host routines. Non-hosted targets retain
//! portable fallbacks so the wasm build keeps compiling; GNU bit-exactness
//! and process-resource measurement are hosted-platform contracts.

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

/// CPU time charged to the host process, shaped exactly as Unix
/// `getrusage` feeds GNU's `R_getProcTime`: self user/system first and
/// waited-for children separately. Values are milliseconds-truncated —
/// GNU divides `tv_usec` by 1000 in integer arithmetic rather than using
/// the kernel's full microsecond precision.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessCpuTime {
    pub user_seconds: f64,
    pub system_seconds: f64,
    pub child_user_seconds: f64,
    pub child_system_seconds: f64,
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn rusage_cpu_pair(who: libc::c_int) -> Option<(f64, f64)> {
    // `rusage` is a plain C data record whose every field is valid in any
    // byte representation; successful getrusage then overwrites the two
    // fields read here. Zero initialization avoids exposing padding or
    // unwritten platform-extension fields to Rust.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(who, &mut usage) } != 0 {
        return None;
    }
    let user = usage.ru_utime.tv_sec as f64 + ((usage.ru_utime.tv_usec / 1000) as f64) * 1e-3;
    let system = usage.ru_stime.tv_sec as f64 + ((usage.ru_stime.tv_usec / 1000) as f64) * 1e-3;
    Some((user, system))
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
pub fn process_cpu_time() -> Option<ProcessCpuTime> {
    let (user_seconds, system_seconds) = rusage_cpu_pair(libc::RUSAGE_SELF)?;
    let (child_user_seconds, child_system_seconds) =
        rusage_cpu_pair(libc::RUSAGE_CHILDREN).unwrap_or((0.0, 0.0));
    Some(ProcessCpuTime {
        user_seconds,
        system_seconds,
        child_user_seconds,
        child_system_seconds,
    })
}

#[cfg(not(all(unix, not(target_arch = "wasm32"))))]
pub fn process_cpu_time() -> Option<ProcessCpuTime> {
    None
}
