//! Statistics builtins exactly as GNU's stats package organizes them —
//! the dpq distribution surface, random samplers, sampling algorithms,
//! statistical summaries, and the loess/predict modeling chain, extracted
//! from the flat registry as the second domain module.

#![forbid(unsafe_code)]

// Trigonometric and hyperbolic family — real inputs produce real outputs
// exactly as the other unary math; complex inputs evaluate through the
// standard real-part compositions GNU's complex trig derives from.

pub mod ansari;
pub mod arima;
pub mod arima0eval;
pub mod correlation;
pub mod cpoly;
pub mod deriv;
pub mod fftc;
pub mod hclust;
pub mod holtwinters;
pub mod integrate;
pub mod kmns;
/// Density/distribution family over nmath's pure-Rust cores — GNU's exact
/// positional+named argument resolution with scalar parameter defaults,
/// vectorized over the first argument exactly as GNU's DPQ dispatch.
pub mod lbfgsb;
pub mod linpack;
pub mod lm;
pub mod loess_native;
pub mod loessf;
pub mod loglin;
pub mod mar_multi_burg;
pub mod nlm;
pub mod optimbfgs;
pub mod optimcg;
pub mod optimlbfgsb;
pub mod optimnm;
pub mod optimsann;
pub mod port;
pub mod ppr_predict;
pub mod qr;
pub mod smart;
pub mod spline;
pub mod splines;
pub mod starma;
pub mod stl;
pub mod supsmu;
pub mod wishart;

mod contingency;
mod dpq;
mod eigen;
mod loess;
mod random;
mod summaries;

// GNU's reference Fortran BLAS contracts multiply-add on arm64. Its
// baseline Linux x86-64 build rounds the product before addition.
const FUSED_BLAS: bool = !cfg!(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
));

/// Accumulate a real product using the pinned reference BLAS rounding policy.
#[inline]
pub fn blas_madd(x: f64, y: f64, sum: f64) -> f64 {
    if FUSED_BLAS {
        x.mul_add(y, sum)
    } else {
        x * y + sum
    }
}

// Strict Wasm emulates fused operations in software. Use the two
// instructions of a non-contracting C build there, retaining native FMA.
#[inline]
pub(crate) fn kernel_madd(x: f64, y: f64, sum: f64) -> f64 {
    if cfg!(target_arch = "wasm32") {
        x * y + sum
    } else {
        x.mul_add(y, sum)
    }
}

/// Matrix products, QR, symmetric reduction and Euclidean distances use
/// separate product and addition rounding on Wasm.
/// Strict Wasm has no fused instruction and would emulate each FMA in software.
/// Other statistical routines retain their existing rounding policy.
#[inline]
pub fn matrix_madd(x: f64, y: f64, sum: f64) -> f64 {
    if cfg!(target_arch = "wasm32") {
        x * y + sum
    } else {
        blas_madd(x, y, sum)
    }
}

pub use contingency::{r2dtable_native, r2dtable_primitive, rcont2, rsmirnov_primitive};
pub use dpq::{
    bessel_i_primitive, bessel_j_primitive, bessel_k_primitive, bessel_y_primitive, dpq_primitive,
    ptukey_primitive,
};
pub use eigen::{eigen_general_primitive, symmetric_eigen};
pub use loess::{loess_core_fit, loess_primitive, predict_primitive};
pub use random::{
    import_random_seed, r_zoo, rank_random, rbeta_primitive, rbinom_primitive, rcauchy_primitive,
    rchisq_primitive, rexp_primitive, rf_primitive, rgamma_primitive, rgeom_primitive,
    rhyper_primitive, rlnorm_primitive, rlogis_primitive, rnbinom_primitive, rngkind_primitive,
    rnorm_primitive, rpois_primitive, rt_primitive, runif_primitive, rweibull_primitive,
    sample_primitive, set_seed_primitive, sync_random_seed, walker_sample_pure,
    weighted_sample_indices_pure,
};
pub use summaries::{
    cor_primitive, cov_primitive, finite_pairs, mad_primitive, quantile_primitive,
    weighted_mean_primitive,
};
