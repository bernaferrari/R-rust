//! Statistics builtins exactly as GNU's stats package organizes them —
//! the dpq distribution surface, random samplers, sampling algorithms,
//! statistical summaries, and the loess/predict modeling chain, extracted
//! from the flat registry as the second domain module.

#![forbid(unsafe_code)]

// Trigonometric and hyperbolic family — real inputs produce real outputs
// exactly as the other unary math; complex inputs evaluate through the
// standard real-part compositions GNU's complex trig derives from.

/// Density/distribution family over nmath's pure-Rust cores — GNU's exact
/// positional+named argument resolution with scalar parameter defaults,
/// vectorized over the first argument exactly as GNU's DPQ dispatch.
pub mod lbfgsb;
pub mod arima0eval;
pub mod optimbfgs;
pub mod optimcg;
pub mod optimnm;
pub mod optimsann;
pub mod optimlbfgsb;
pub mod starma;
pub mod linpack;
pub mod lm;
pub mod qr;
pub mod loglin;
pub mod nlm;
pub mod spline;
pub mod loessf;
pub mod loess_native;

mod contingency;
mod dpq;
mod eigen;
mod loess;
mod random;
mod summaries;

pub use contingency::{r2dtable_primitive, rcont2, rsmirnov_primitive};
pub use dpq::{
    bessel_j_primitive, dhyper_primitive, dpq_primitive, phyper_primitive, ptukey_primitive,
    qhyper_primitive,
};
pub use eigen::eigen_general_primitive;
pub use loess::{loess_core_fit, loess_primitive, predict_primitive};
pub use random::{
    import_random_seed, rbeta_primitive, rbinom_primitive, rcauchy_primitive, rchisq_primitive,
    rexp_primitive, rf_primitive, rgamma_primitive, rgeom_primitive, rhyper_primitive,
    rlogis_primitive, rlnorm_primitive, rnbinom_primitive, rngkind_primitive, rnorm_primitive,
    rpois_primitive, rt_primitive, runif_primitive, rweibull_primitive, r_zoo, sample_primitive,
    set_seed_primitive, sync_random_seed, walker_sample_pure, weighted_sample_indices_pure,
};
pub use summaries::{
    cor_primitive, cov_primitive, finite_pairs, mad_primitive, quantile_primitive,
    weighted_mean_primitive,
};
