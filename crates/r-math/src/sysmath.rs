//! System-libm routing exactly as GNU's mathlib linkage arranges.
//!
//! GNU R links the platform C math library for every primitive
//! transcendental inside its own mathlib implementations, so byte
//! parity requires the identical bits the host libm produces. Rust's
//! std floating-point methods lower to the same system libm calls on
//! this platform — probe-verified bitwise identical against the oracle
//! for exp/log/sin/pow — while the pure-Rust `libm` crate differs by
//! ulps. These free functions keep the call-site shape the `libm`
//! crate arranged while routing through std; functions std lacks
//! (the integer-order Bessels and erf family) bind the system library
//! directly exactly as GNU links them.

#![allow(dead_code)] // platform-gated libm wrappers kept for a uniform module surface
#![allow(unsafe_code)] // thin extern "C" bindings to platform libm for bit-exact parity

// GNU links the platform C library for everything its own mathlib does
// not reimplement — the only unsafe in the crate lives behind these
// thin wrappers, scoped here exactly as the linkage boundary arranges.
#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" {
    #[link_name = "lgamma"]
    fn c_lgamma(x: f64) -> f64;
    #[link_name = "tgamma"]
    fn c_tgamma(x: f64) -> f64;
    #[link_name = "erf"]
    fn c_erf(x: f64) -> f64;
    #[link_name = "erfc"]
    fn c_erfc(x: f64) -> f64;
    #[link_name = "j0"]
    fn c_j0(x: f64) -> f64;
    #[link_name = "j1"]
    fn c_j1(x: f64) -> f64;
    #[link_name = "y0"]
    fn c_y0(x: f64) -> f64;
    #[link_name = "y1"]
    fn c_y1(x: f64) -> f64;
    #[link_name = "rint"]
    fn c_rint(x: f64) -> f64;
    #[link_name = "exp2"]
    fn c_exp2(x: f64) -> f64;
    #[link_name = "acosh"]
    fn c_acosh(x: f64) -> f64;
    #[link_name = "asinh"]
    fn c_asinh(x: f64) -> f64;
    #[link_name = "atanh"]
    fn c_atanh(x: f64) -> f64;
}

// Bare Wasm has no host libm; route these wrappers through pure-Rust `libm`.
#[cfg(target_arch = "wasm32")]
pub use libm::{acosh, asinh, atanh, erf, erfc, exp2, j0, j1, lgamma, rint, tgamma, y0, y1};

#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn lgamma(x: f64) -> f64 {
    unsafe { c_lgamma(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn tgamma(x: f64) -> f64 {
    unsafe { c_tgamma(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn erf(x: f64) -> f64 {
    unsafe { c_erf(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn erfc(x: f64) -> f64 {
    unsafe { c_erfc(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn j0(x: f64) -> f64 {
    unsafe { c_j0(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn j1(x: f64) -> f64 {
    unsafe { c_j1(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn y0(x: f64) -> f64 {
    unsafe { c_y0(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn y1(x: f64) -> f64 {
    unsafe { c_y1(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn rint(x: f64) -> f64 {
    unsafe { c_rint(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn exp2(x: f64) -> f64 {
    unsafe { c_exp2(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn acosh(x: f64) -> f64 {
    unsafe { c_acosh(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn asinh(x: f64) -> f64 {
    unsafe { c_asinh(x) }
}
#[cfg(not(target_arch = "wasm32"))]
#[inline]
pub fn atanh(x: f64) -> f64 {
    unsafe { c_atanh(x) }
}

#[inline]
pub fn fmin(x: f64, y: f64) -> f64 {
    x.min(y)
}
#[inline]
pub fn fmax(x: f64, y: f64) -> f64 {
    x.max(y)
}
/// Mantissa-exponent decomposition exactly as the system frexp arranges —
/// the bit manipulation extracting the normal-range exponent directly.
#[inline]
pub fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    if exp_field == 0 {
        // subnormal — scale into the normal range by 2^64 exactly as the
        // system implementation's decomposition arranges, the exponent
        // answer adjusting by the same magnitude.
        let scaled = x * f64::from_bits(1087u64 << 52);
        let (m, e) = frexp(scaled);
        return (m, e - 64);
    }
    let e = exp_field - 1022;
    let mantissa_bits = (bits & !(0x7ffu64 << 52)) | (1022u64 << 52);
    (f64::from_bits(mantissa_bits), e)
}

#[inline]
pub fn fabs(x: f64) -> f64 {
    x.abs()
}
#[inline]
pub fn log(x: f64) -> f64 {
    x.ln()
}
#[inline]
pub fn exp(x: f64) -> f64 {
    x.exp()
}
#[inline]
pub fn expm1(x: f64) -> f64 {
    x.exp_m1()
}
#[inline]
pub fn log1p(x: f64) -> f64 {
    x.ln_1p()
}
#[inline]
pub fn log10(x: f64) -> f64 {
    x.log10()
}
#[inline]
pub fn log2(x: f64) -> f64 {
    x.log2()
}
#[inline]
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}
#[inline]
pub fn sin(x: f64) -> f64 {
    x.sin()
}
#[inline]
pub fn cos(x: f64) -> f64 {
    x.cos()
}
#[inline]
pub fn tan(x: f64) -> f64 {
    x.tan()
}
#[inline]
pub fn asin(x: f64) -> f64 {
    x.asin()
}
#[inline]
pub fn acos(x: f64) -> f64 {
    x.acos()
}
#[inline]
pub fn atan(x: f64) -> f64 {
    x.atan()
}
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    y.atan2(x)
}
#[inline]
pub fn sinh(x: f64) -> f64 {
    x.sinh()
}
#[inline]
pub fn cosh(x: f64) -> f64 {
    x.cosh()
}
#[inline]
pub fn tanh(x: f64) -> f64 {
    x.tanh()
}
#[inline]
pub fn floor(x: f64) -> f64 {
    x.floor()
}
#[inline]
pub fn ceil(x: f64) -> f64 {
    x.ceil()
}
#[inline]
pub fn trunc(x: f64) -> f64 {
    x.trunc()
}
#[inline]
pub fn round(x: f64) -> f64 {
    x.round()
}
#[inline]
pub fn fmod(x: f64, y: f64) -> f64 {
    x % y
}
#[inline]
pub fn fdim(x: f64, y: f64) -> f64 {
    (x - y).max(0.0)
}
#[inline]
pub fn fma(x: f64, y: f64, z: f64) -> f64 {
    x.mul_add(y, z)
}
/// Round a C multiply followed by an addition as the pinned C compiler does.
/// Explicit calls to fma retain their single-rounding contract on all targets.
#[inline]
pub(crate) fn c_madd(x: f64, y: f64, z: f64) -> f64 {
    if cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        fma(x, y, z)
    } else {
        x * y + z
    }
}

/// NMath expressions where Wasm follows the arm64 oracle's contraction.
/// Native builds follow the compiler used for their local GNU R.
#[inline]
pub(crate) fn nmath_madd(x: f64, y: f64, z: f64) -> f64 {
    if cfg!(target_arch = "wasm32") {
        fma(x, y, z)
    } else {
        c_madd(x, y, z)
    }
}

#[inline]
pub fn hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}
#[inline]
pub fn cbrt(x: f64) -> f64 {
    x.cbrt()
}
#[inline]
pub fn copysign(x: f64, y: f64) -> f64 {
    x.copysign(y)
}

/// Exact binary scaling exactly as the system ldexp arranges — the
/// power of two constructed by bit manipulation so the multiplication
/// carries no rounding of its own in the normal range.
#[inline]
pub fn ldexp(x: f64, e: i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let mut result = x;
    let mut remaining = e;
    // Scale in steps the power-of-two construction covers exactly,
    // clamping each chunk into the normal exponent range.
    while remaining != 0 {
        let step = remaining.clamp(-1022, 1023);
        let bits = ((step + 1023) as u64) << 52;
        result *= f64::from_bits(bits);
        remaining -= step;
    }
    result
}
