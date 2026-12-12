//! Public host-session types shared by the focused implementation modules.

use crate::value::session::Session;

// The arena occupancy snapshot exactly as the facade's ArenaStats —
/// the two measures every embedder budget reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PureArenaStats {
    pub active_nodes: u64,
    pub retained_bytes: u64,
}

// The runtime identity exactly as the facade's RuntimeInfo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PureRuntimeInfo {
    pub is_active: bool,
    pub library_paths: Vec<String>,
    pub temp_dir: String,
}

// The configured resource ceilings exactly as the facade's
/// ResourceLimits — unset ceilings read as None, unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PureResourceLimits {
    pub max_eval_depth: u64,
    pub max_execution_time_ms: u64,
    pub max_alloc_bytes: Option<u64>,
    pub max_arena_nodes: Option<u64>,
}

pub struct PureSession {
    pub(super) session: Session,
    pub(super) result_limit: Option<usize>,
    pub(super) session_id: u64,
    // Public u64 identities authorize access only to this session's numeric
    // handles. The root table remains the sole owner of retained values.
    pub(super) retained: std::collections::HashMap<u64, crate::value::roots::RootToken>,
    pub(super) runtime_paths: super::facade::RuntimePaths,
    pub(super) max_execution_time_ms: u64,
}

// Opaque, copyable identity for a privately retained pure-world value.
///
/// The token bits encode the root table's generational slot exactly as
/// the facade's RetainedValueId encodes its namespace/slot/generation —
/// validation rejects foreign sessions, released slots and stale
/// generations before any access. No heap reference crosses the host
/// boundary; reads materialize owned snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PureValueHandle {
    pub(super) session_id: u64,
    pub(super) token_bits: u64,
}

impl PureValueHandle {
    /// The session this handle was created by.
    pub fn owning_session(&self) -> u64 {
        self.session_id
    }
}
