//! The productized new-world evaluation session: parse → eval → print as
//! one self-contained pipeline with zero legacy-world involvement.
//!
//! `Session` owns the generational heap, the symbol interner, and the
//! bootstrapped global environment; `eval_script` reproduces GNU's script
//! semantics exactly — every visible top-level result auto-prints, NULL
//! never prints, deferred warnings flush after each expression's output
//! exactly as the REPL end-of-task discipline pins.

mod bootstrap;
mod diagnostics;
mod eval;
mod maintenance;

pub use self::bootstrap::{BootstrapError, bootstrap_env, sync_dot_options, try_bootstrap_env};
pub use self::diagnostics::{SessionError, render_eval_error};
pub use self::maintenance::FullEval;

pub(crate) use self::diagnostics::{format_warning_block, save_last_warning};

use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;

#[cfg(test)]
use self::bootstrap::{startup_env_flag, with_bootstrap_stack};
#[cfg(test)]
use self::diagnostics::{FinalizerErrors, ProjectedError, project_signal};
#[cfg(test)]
use r_core::eval::{EvalError, RSignal};
#[cfg(test)]
use r_core::parser::{ParseError, parse_native_expressions};

/// The new-world interpreter session — the unit of runtime embedding the
/// host facade migrates onto.
#[non_exhaustive]
pub struct Session {
    pub heap: r_core::heap::Runtime,
    pub interner: SymbolInterner,
    /// The user workspace — evaluation environment for every top-level
    /// expression, enclosed by the primitive-carrying base environment.
    pub global_env: ValueId,
    /// Exit status captured when `q()` / `quit()` terminated evaluation.
    last_quit_status: Option<i32>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Construct a session from the bundled installation. Embedders that
    /// need to report installation failures should use [`Self::try_new`].
    ///
    /// # Panics
    /// Panics if required bundled code or data cannot be installed.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|error| unreachable!("session bootstrap failed: {error}"))
    }

    /// A failed installation never exposes a partially initialized session.
    pub fn try_new() -> Result<Self, BootstrapError> {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let global_env = try_bootstrap_env(&mut heap, &mut interner)?;
        let mut session = Self {
            heap,
            interner,
            global_env,
            last_quit_status: None,
        };
        // Bootstrap evaluates the bundled R sources outside the normal
        // statement boundary. Reclaim their temporary allocations before
        // the first user request inherits the configured arena limits.
        session.heap.arena.gc_requested = true;
        session
            .boundary_maintenance(ValueId::NIL, &[])
            .map_err(|message| {
                BootstrapError::Setup(format!("initial garbage collection: {message}"))
            })?;
        Ok(session)
    }

    /// Grant process access to this trusted native script session.
    /// A virtual filesystem or host path policy still forbids access.
    pub fn enable_host_process_capabilities(&mut self) {
        self.heap.io.enable_host_process_capabilities();
    }

    /// Consume the exit status recorded by `q()` / `quit()`, if any.
    pub fn take_quit_status(&mut self) -> Option<i32> {
        self.last_quit_status.take()
    }

    /// The composed uncaught-error text of the most recent boundary
    /// failure — GNU's geterrmessage arrangement exactly, the host
    /// rendering the bytes verbatim exactly as Rscript's stderr does.
    pub fn uncaught_error_text(&self) -> Option<&str> {
        self.heap.uncaught_error_text()
    }
}

#[cfg(test)]
mod tests;
