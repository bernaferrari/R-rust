//! Session-owned math state for the distribution samplers.
//!
//! R's nmath routines carry continuation caches (beta/gamma sampler memo
//! tables, the Wilcoxon/signrank rank tables). In this port that state is
//! explicit: the host runtime owns a [`MathState`] per session and passes it
//! through the sampler call chain, so concurrent sessions never share
//! sampler caches.

mod rank;
pub use rank::RankError;

/// Per-session continuation state used by the nmath distribution samplers.
#[derive(Debug, Default)]
pub struct MathState {
    signrank_cache: rank::RankTable,
    wilcox_cache: rank::RankTable,
    rank_limit: Option<usize>,
    rank_error: Option<RankError>,
    /// Binomial sampler cache.
    pub binom_state: crate::dist::binomial::RbinomState,
    /// Poisson sampler cache.
    pub pois_state: crate::dist::poisson::RpoisState,
    /// Hypergeometric sampler cache.
    pub hyper_state: crate::dist::hypergeometric::RhyperState,
    /// Gamma sampler cache.
    pub gamma_state: crate::dist::gamma::GammaState,
    /// Beta sampler cache.
    pub beta_state: crate::dist::beta::BetaState,
    /// GNU's binom.kind session state — false is the corrected BTPE
    /// (the default since R 4.6), true PR#19049's pre-fix behavior kept
    /// so old streams replay exactly.
    pub btpe_buggy: bool,
    /// Deferred mathlib warnings collected during this session's numerical
    /// evaluation. Hosts drain the sink at the primitive boundary and
    /// re-signal the messages through R's condition machinery.
    pub warnings: crate::error::WarningSink,
}
