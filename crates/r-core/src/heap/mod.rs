#![forbid(unsafe_code)]
//! Direct O(1) generational heap.

use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{RObject, Slot};

mod alloc;
mod altrep;
mod finalizers;
mod intrinsic;
mod pressure;
mod roots;

pub use alloc::payload_estimate;
pub use altrep::AltrepMaterializeError;
pub use roots::OpaquePrimitiveGuard;

/// The evaluation context frame exactly as GNU's RCNTXT data — the
/// heap-owned call-stack record eval pushes per closure invocation.
#[derive(Clone, Copy, Debug)]
pub struct ContextFrame {
    pub frame: ValueId,
    pub call: ValueId,
    pub closure: ValueId,
    pub nargs: usize,
    /// The environment the invocation was evaluated in exactly as GNU's
    /// calling environment — parent.frame() answers from this, not the
    /// parent closure's own execution frame.
    pub callenv: ValueId,
    /// Actual argument promises in caller order with original tags for
    /// S3 rematching.
    pub supplied: ValueId,
}

/// Slot occupancy: either a live object or a free-list link. Free slots
/// retain their generation counter so reuse bumps it and stale handles fail
/// the generation check.
#[derive(Debug)]
pub enum SlotState {
    Occupied(Slot),
    Free {
        generation: u32,
        next_free: Option<u32>,
    },
}

/// One withRestarts frame entry — the handler closure and its public
/// restart object exactly as GNU's restart record.
#[derive(Debug, Clone, Copy)]
pub struct RestartEntry {
    pub id: u64,
    pub handler: crate::id::ValueId,
    pub object: crate::id::ValueId,
}

/// One withCallingHandlers entry — a condition-class name and its closure.
#[derive(Debug, Clone, Copy)]
pub struct CallingHandlerEntry {
    pub class_name: crate::intern::InternedStr,
    pub handler: crate::id::ValueId,
}

/// Runtime state for one baked/loaded package namespace. The registry
/// value is the namespace environment itself; this side table carries
/// the GNU namespace object's auxiliary environment identities and the
/// lazy database inventory without placing host-only metadata inside
/// user-visible bindings.
#[derive(Debug, Default)]
pub struct NamespaceRuntime {
    /// The namespace environment itself. Dormant baked namespaces are not
    /// in the user-visible loaded registry until loadNamespace, but their
    /// predecoded object graph must remain live and identity-stable.
    pub namespace_env: Option<ValueId>,
    pub imports_env: Option<ValueId>,
    pub exports_env: Option<ValueId>,
    pub lazydata_env: Option<ValueId>,
    pub s3methods_env: Option<ValueId>,
    pub attached_env: Option<ValueId>,
    pub variables: std::collections::HashMap<String, (u32, u32)>,
    pub references: std::collections::HashMap<String, (u32, u32)>,
    pub reference_envs: std::collections::HashMap<String, ValueId>,
    /// Reference keys whose record has already been decoded into the
    /// placeholder. Insertion happens before recursive materialization so
    /// environment cycles converge exactly as the lazy loader's envenv
    /// placeholder cache arranges.
    pub materialized_references: std::collections::HashSet<String>,
    pub references_materialized: bool,
}

/// The object heap: a flat slot vector with a free list. All access goes
/// through generation-checked `ValueId` handles — O(1) array indexing with
/// no reverse lookups, pinning, or unsafe projection.
/// The primitive dispatch inversion exactly as the DAG requires: eval
/// (in this crate) applies primitive implementations owned by the crates
/// above without a static reference — the upper crate installs its
/// dispatch function at session construction.
pub type PrimitiveDispatcher = fn(
    &mut Heap,
    &mut crate::intern::SymbolInterner,
    crate::primitive_ids::PrimitiveId,
    ValueId,
    ValueId,
) -> crate::eval::EvalResult;

/// S4 class registry shape — name → (ordered slots with types, contains
/// parent) exactly as GNU's class table.
pub type S4ClassTable = std::collections::HashMap<
    String,
    (
        Vec<(String, String)>,
        Option<String>,
        Option<crate::id::ValueId>,
    ),
>;

#[derive(Debug, Default)]
pub struct Heap {
    pub slots: Vec<SlotState>,
    pub free_head: Option<u32>,
    live_count: usize,
    /// High-water mark of simultaneously live slots since the last reset —
    /// the measurement long-running evaluation uses to prove collection
    /// bounds occupancy rather than merely sweeping at the statement end.
    peak_live_count: usize,
    /// Bytes of vector payload data, used as a GC pressure heuristic.
    payload_bytes: usize,
    /// User-invoked gc() flags one collection request. The next transparent
    /// safepoint — a loop-iteration boundary whose evaluator temporaries
    /// are all rooted, or the statement boundary — performs the round with
    /// full root knowledge; the flag clears when the round runs. Opaque
    /// primitive extents veto mid-evaluation rounds without clearing the
    /// latch, so a gc() inside deep primitive nesting still collects at the
    /// first transparent point afterward.
    pub gc_requested: bool,
    /// Allocation count at which the next collection triggers; grows
    // geometrically after each collection.
    pub next_gc_threshold: usize,
    /// Live payload bytes at which the next collection triggers — the
    /// memory-pressure measure. Vector payloads are where the bytes are:
    /// a count-only trigger measures object churn but stays blind to a
    /// hundred-thousand-iteration loop of width-100 vectors, which is
    /// exactly the occupancy mid-evaluation collection exists to bound.
    /// Grows geometrically with the surviving payload after each round.
    pub next_gc_byte_threshold: usize,
    allocations_since_gc: usize,
    /// High-water mark of live payload bytes since the last reset — the
    /// honest memory-bound measurement: object counts proxy allocation
    /// churn, payload bytes are the actual occupancy loop collection
    /// must plateau.
    peak_payload_bytes: usize,
    /// Completed mark/sweep rounds — instrumentation for the collector's
    /// dynamic-trigger contract and the mid-evaluation safepoint probes.
    collection_count: usize,
    /// Rounds run at transparent loop-iteration safepoints rather than
    /// statement boundaries. This separates proof of mid-evaluation
    /// collection from the boundary maintenance that has always existed.
    mid_eval_collection_count: usize,
    pub interner: SymbolInterner,
    /// The last error message — GNU's geterrmessage/seterrmessage state.
    pub err_message: String,
    /// Deferred warning texts — GNU's end-of-task warning queue. The harness
    /// drains this into `Warning message:` blocks after each top-level task.
    pub pending_warnings: Vec<(String, Option<String>)>,
    /// Parse-time literal warnings keyed by top-level expression index —
    /// GNU attaches each warning to the expression carrying the literal,
    /// flushing it at that expression's end-of-task exactly as the REPL.
    pub parse_warning_schedule: Vec<(usize, String)>,
    /// suppressWarnings dynamic state — warnings raised while true are dropped.
    pub warn_suppressed: bool,
    /// gcinfo reporting state — the primitive returns the PRIOR value exactly as GNU.
    pub gcinfo_state: bool,
    /// gctorture state pair — prior-value returns exactly as GNU.
    pub gctorture_state: bool,
    pub gctorture2_step: i32,
    /// The process umask shadow GNU's Sys.umask mutates — applied
    /// explicitly at file/dir creation since the test harness shares the
    /// real process mask.
    pub umask_state: i64,
    /// Library search path — GNU's .libPaths() state, scanned by
    /// find.package and system.file exactly as the loader does.
    pub lib_paths: Vec<String>,
    /// Graphics parameter state — GNU's par() machine, values as numeric
    /// vectors keyed by parameter name exactly as the device layer holds.
    /// The graphics device state exactly as GNU's per-device GPar —
    /// the layout cascade, dumb overrides, and frame progression.
    pub graphics: crate::graphics::GraphicsParState,
    /// The session-owned Mersenne stream — see value/rng.rs.
    pub rng: crate::rng::PureRng,
    /// GNU's sample.kind state — false is Rejection (the default since
    /// R 3.6.0), true the legacy Rounding branch of walker sampling.
    /// Lives session-locally exactly as the generator state does.
    pub sample_kind_rounding: bool,
    /// Per-session sampler memoization — GNU's static setup state in
    /// rbinom.c/rpois.c/rgamma.c/rbeta.c/rhyper.c and the signrank/wilcox
    /// distribution caches, owned by the session instead of thread-locals.
    pub math: r_math::state::MathState,
    /// The color palette exactly as GNU's per-device state — palette()
    /// reads and replaces it, empty falling back to the R 4.x default.
    pub palette: Vec<String>,
    /// The closure context stack GNU's sys.* family reads — one entry per
    /// active closure application, innermost last.
    pub contexts: Vec<crate::heap::ContextFrame>,
    /// The upper crate's primitive dispatch, installed at session construction.
    pub primitive_dispatcher: Option<PrimitiveDispatcher>,
    /// Primitive activations whose Rust locals the evaluator cannot inspect.
    /// Control forms implemented by the core evaluator stay outside this
    /// count; loop safepoints collect only when it is zero, so opaque
    /// primitive temporaries can never be swept early. The shared cell lets
    /// the RAII guard own a reference independent of the heap borrow, so
    /// the decrement is panic-safe exactly as the root frames are.
    opaque_primitive_depth: std::rc::Rc<std::cell::Cell<usize>>,
    /// Scoped roots owned by the evaluator itself — active expression/
    /// environment pairs plus the small control-flow temporaries (notably
    /// a for-loop's not-yet-iterated elements) that are otherwise visible
    /// only as Rust locals. Frames close in LIFO order as evaluation unwinds.
    pub eval_roots: crate::roots::RootStack,
    /// on.exit registrations keyed by the closure frame they were
    /// registered in — expressions stored unevaluated, run in order when
    /// the frame exits exactly as GNU.
    pub exit_handlers: std::collections::HashMap<crate::id::ValueId, Vec<crate::id::ValueId>>,
    /// Active S3 dispatch entries — (generic, object, remaining classes) —
    /// pushed by UseMethod/NextMethod exactly as GNU's dispatch context.
    pub s3_dispatch: Vec<(String, crate::id::ValueId, Vec<String>)>,
    /// S4 class registry — name → (ordered slots with types, contains
    /// parent) exactly as GNU's class table.
    pub s4_classes: S4ClassTable,
    /// Debug-marked closures — the .Internal debug machinery's state.
    pub debugged: std::collections::HashSet<crate::id::ValueId>,
    /// Interrupt suspension flag — GNU's interruptsSuspended state.
    pub interrupts_suspended: bool,
    /// GNU's missingness lattice exactly: formals left unsupplied by the
    /// caller record (frame, symbol) here — defaults evaluate lazily through
    /// the promise while `missing()` answers from this set.
    pub missing_formals: std::collections::HashSet<(crate::id::ValueId, crate::intern::SymId)>,
    /// bindtextdomain registry — domain to translation directory.
    pub text_domains: std::collections::HashMap<String, String>,
    /// Session environment overrides — the pure-safe answer to Sys.setenv
    /// being process-global unsafe mutation in modern Rust. Writes land in
    /// this map; reads check it first and fall back to the genuine process
    /// environment, which is exactly GNU's session-visible behavior for
    /// single-process use. None marks an explicit unset.
    pub env_vars: std::collections::HashMap<String, Option<String>>,
    /// The visibility flag — GNU's R_Visible exactly. Evaluation sets it
    /// true; invisible-returning forms (assignment, loops, print/cat,
    /// invisible()) clear it after their inner evaluations complete, so the
    /// flag left standing after any evaluation is that evaluation's
    /// visibility. Closure application inherits the body's final visibility
    /// with no machinery — exactly as GNU.
    pub visible: bool,
    /// Output capture — print/cat append GNU-formatted text here. Session
    /// output state lives with the runtime state for the migration slice;
    /// the console/connection subsystem migration owns the final shape.
    pub output: String,
    /// Output diversion: while a sink file is active every emitted byte
    /// lands there instead of the capture buffer, exactly as GNU's sink().
    pub sink_file: Option<std::fs::File>,
    /// Sink depth counter backing sink.number().
    pub sink_depth: i32,
    /// GNU's integer-indexed user-connection table. Entries hold the
    /// connection-identity external object; indexes 0 through 2 are the
    /// standard terminal connections and never appear here.
    pub connection_table: Vec<Option<crate::id::ValueId>>,
    /// The session's global environment identity — serialization
    /// maps it to the T_GLOBALENV pseudo-reference exactly as GNU
    /// writes globalenv, since the environment graph itself never
    /// crosses the wire. Recorded at bootstrap.
    pub global_env_id: Option<crate::id::ValueId>,
    /// The base environment identity — same pseudo-reference
    /// treatment for closures serialized inside base.
    pub base_env_id: Option<crate::id::ValueId>,
    /// GNU's base namespace identity. It is deliberately distinct from
    /// package:base/baseenv(): the namespace is the lexical parent of
    /// package imports while baseenv is the terminal search-path exports
    /// environment. Their bindings carry the same implementation objects.
    pub base_namespace_id: Option<crate::id::ValueId>,
    /// The loaded-package registry — package name to namespace
    /// environment exactly as GNU's loadedNamespaces. Synthetic
    /// registration seeds it today; RBG1 asset loading supplies
    /// real package content when the conversion lands.
    pub package_registry: std::collections::HashMap<String, crate::id::ValueId>,
    /// Registration order for loadedNamespaces(). HashMap iteration is
    /// deliberately not user-visible; freshly loaded namespaces append here,
    /// and bootstrap canonicalizes the initial GNU order once registration
    /// finishes.
    pub loaded_namespace_order: Vec<String>,
    /// Per-package namespace object metadata and lazy database inventory.
    pub namespace_runtime: std::collections::HashMap<String, NamespaceRuntime>,
    /// Long-lived host roots — retained FFI values stay live across
    /// collections exactly as the facade's retained surface needs.
    pub retained_roots: crate::roots::RootTable,
    /// The embedder's virtual file store — browser files persist
    /// bytes by path exactly as the wasm/android hosts consume them.
    pub browser_files: std::collections::HashMap<String, Vec<u8>>,
    /// When set, the virtual store IS the filesystem exactly as the
    /// browser facade's contract: reads never fall through to the host,
    /// writes never escape — the confined-session semantics wasm needs.
    pub browser_files_enabled: bool,
    /// Host filesystem confinement exactly as the facade's runtime path
    /// policy contracts: when set, absolute paths and paths escaping the
    /// virtual root are refused before any host access. None is the
    /// permissive native default.
    pub path_policy: Option<crate::path_policy::PathPolicy>,
    /// The live evaluation recursion depth — the resource limit
    /// embedders configure exactly as the legacy world's guard.
    pub eval_depth: usize,
    /// The configured depth ceiling; zero selects the GNU default.
    pub max_eval_depth: usize,
    /// The stack watermark baseline — the host stack pointer observed at
    /// the outermost eval entry of the current evaluation, exactly as
    /// GNU's R_CStackStart anchors its C-stack measurement. Zero means no
    /// evaluation is active; nested entries measure their usage against
    /// this origin.
    pub eval_stack_base: usize,
    /// The host-configured evaluation stack budget in bytes — the measured
    /// native-stack consumption past which evaluation unwinds with GNU's
    /// node-stack error exactly as R_CStackLimit bounds C recursion. None
    /// selects the conservative portable default; embedders on larger
    /// threads raise it for capacity, embedders on smaller threads lower
    /// it for safety.
    pub eval_stack_budget: Option<usize>,
    /// High-water mark of measured evaluation stack consumption in bytes
    /// for the statement currently evaluating — reset at each outermost
    /// eval entry, the instrumentation capacity planning and the
    /// regression probes read exactly as the heap's other high-water marks.
    pub eval_stack_high_water: usize,
    /// The host thread's measured native-stack remainder below the
    /// outermost checkpoint — the pthread-reported bytes this thread may
    /// physically grow through, captured where the usage baseline is set.
    /// The effective budget is the configured ceiling intersected with
    /// this measurement, so small embedder threads error instead of
    /// overflowing no matter what the profile default assumes. Zero means
    /// unmeasured (the platform cannot answer, or no outermost checkpoint
    /// has run) and the configured ceiling then stands alone.
    pub eval_stack_thread_remaining: usize,
    /// The host-configured output byte budget — emission past the
    /// cap drops silently, the memory protection exactly as the
    /// facade's output limit. Sink writes bypass: they never
    /// accumulate in memory.
    pub output_byte_cap: Option<usize>,
    /// Whether the cap dropped emission this evaluation — the transcript
    /// marker decision rides this exactly as the facade's truncated flag.
    pub output_capture_truncated: bool,
    /// The call expression of the innermost raising frame while an error
    /// propagates — GNU's context-stack conditionCall discipline exactly:
    /// attached once at the frame that raised, never overwritten as the
    /// error unwinds outward, cleared when the condition is handled or
    /// reaches the top level. NIL means no error in flight.
    pub error_call: crate::id::ValueId,
    /// The actual call expression of the primitive currently dispatching
    /// — replace/restore across the dispatch exactly as GNU's Rf_printcall
    /// discipline arranges: mathlib warning attribution deparses the
    /// user's own invocation (alias head included), never a synthesized
    /// canonical reconstruction. Transient mid-evaluation state exactly
    /// as error_call — always restored before expression boundaries, so
    /// the collector never observes it.
    pub primitive_call: crate::id::ValueId,
    /// The explicit warning-attribution override while a mathlib warning
    /// signals — NIL outside the mathlib drain exactly as the ordinary
    /// path's context-scanning attribution arranges.
    pub warning_call_override: crate::id::ValueId,
    /// Cumulative bytes emitted this evaluation — the cap measures the
    /// eval's total output, not the drained buffer's momentary length,
    /// exactly as the facade's per-eval limit contract needs. The session
    /// resets the counter at each eval boundary.
    pub output_bytes_emitted: usize,
    /// The host-configured memory ceiling in payload bytes, polled
    /// alongside cancellation and the deadline — allocation pressure
    /// past the cap unwinds evaluation exactly as the facade's arena
    /// limit does.
    pub memory_cap_bytes: Option<usize>,
    /// Sticky admission flags — set in `alloc` when a cap is genuinely
    /// crossed, read and cleared at evaluation boundaries. Collection
    /// reclaims the bytes without clearing the fact of the crossing.
    pub memory_cap_tripped: bool,
    /// The host-configured ceiling on live arena objects, polled
    /// alongside the byte cap exactly as the facade's max_arena_nodes
    /// bounds the old world's arena occupancy.
    pub node_cap: Option<usize>,
    pub node_cap_tripped: bool,
    /// The host-configured execution deadline, polled alongside
    /// cancellation at eval entry exactly as the time limit needs.
    pub eval_deadline: Option<web_time::Instant>,
    /// Cooperative cancellation cell — the host's token observes
    /// SIGINT exactly as the legacy world's does; eval polls it at entry.
    pub cancellation: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The dynamic restart registry — withRestarts frames push entries,
    /// invokeRestart unwinds to them. Innermost last exactly as GNU.
    pub restart_stack: Vec<RestartEntry>,
    /// The calling-handler chain — withCallingHandlers frames consult at
    /// signal time without unwinding exactly as GNU.
    pub calling_handlers: Vec<CallingHandlerEntry>,
    /// tryCatch exiting warning handlers — (restart-id, handler closure,
    /// context depth at registration) exactly as GNU's exiting entries arrange.
    pub exiting_warning_handlers: Vec<(u64, crate::id::ValueId, usize)>,
    /// Weak-reference finalizers whose keys died in completed collections —
    /// `(weakref, finalizer)` pairs queued heap-side because the collector
    /// itself must never evaluate user code mid-sweep. The statement
    /// boundary drains the queue exactly as GNU runs pending finalizers at
    /// opportune points. No constructor for weak references exists yet, so
    /// the queue is empty in practice; the execution contract lands with
    /// the constructor surface.
    pub pending_finalizers: Vec<(crate::id::ValueId, crate::id::ValueId)>,
    /// Registration order for live weak references, newest-first ordering
    /// reproducing GNU's head-inserted weakref chain when several keys die
    /// in one collection. Handles are generation-checked, so slot reuse can
    /// never collide with a stale registration entry.
    weakref_epochs: std::collections::HashMap<crate::id::ValueId, u64>,
    /// Monotonic source for weakref registration order. GNU's ordering is
    /// a linked-list prepend; the pure heap keeps the same ordering as data
    /// because its object graph has no intrusive next pointer.
    next_weakref_epoch: u64,
    /// Fresh restart identity source.
    pub next_restart_id: u64,
    /// Message suppression depth — suppressMessages increments while its
    /// expression evaluates; message() is silent above zero exactly as GNU.
    pub message_suppressed: i32,
    /// Session options as insertion-ordered name/value pairs — GNU's
    /// options list in miniature; reads fall back to width's default.
    pub options: Vec<(String, ValueId)>,
    /// The lazily-allocated width fallback value — 80 exactly as GNU's
    /// default, allocated on first use so the heap owns the object.
    pub options_width_fallback: Option<ValueId>,
}

impl Heap {
    pub fn new() -> Heap {
        Heap {
            gc_requested: false,
            next_gc_threshold: 1024,
            next_gc_byte_threshold: 256 * 1024,
            visible: true,
            umask_state: 0o022,
            palette: vec![
                "black".to_string(),
                "#DF536B".to_string(),
                "#61D04F".to_string(),
                "#2297E6".to_string(),
                "#28E2E5".to_string(),
                "#CD0BBC".to_string(),
                "#F5C710".to_string(),
                "gray62".to_string(),
            ],
            ..Heap::default()
        }
    }

    /// Register one loaded namespace exactly once, preserving the
    /// user-visible load order independently of hash-table iteration.
    pub fn register_loaded_namespace(&mut self, name: &str, namespace: crate::id::ValueId) {
        if self
            .package_registry
            .insert(name.to_string(), namespace)
            .is_none()
        {
            self.loaded_namespace_order.push(name.to_string());
        } else {
            self.package_registry.insert(name.to_string(), namespace);
        }
    }

    /// Allocate a new object and return its handle.
    /// Emit output bytes: diverted to the sink file while one is active,
    /// the capture buffer otherwise — GNU's sink() diversion point.
    pub fn emit(&mut self, text: &str) {
        if let Some(file) = &mut self.sink_file {
            use std::io::Write;
            let _ = file.write_all(text.as_bytes());
            return;
        }
        // The output cap drops emission past the budget — evaluation
        // continues exactly as the facade's limit contract; the buffer
        // simply stops growing, the memory protection the embedder needs.
        if let Some(cap) = self.output_byte_cap {
            if self.output_bytes_emitted >= cap {
                self.output_capture_truncated = true;
                return;
            }
            let remaining = cap - self.output_bytes_emitted;
            if text.len() > remaining {
                self.output_capture_truncated = true;
                // Truncate at a character boundary — the budget is bytes,
                // the buffer is UTF-8.
                let mut end = remaining.min(text.len());
                while end > 0 && !text.is_char_boundary(end) {
                    end -= 1;
                }
                self.output.push_str(&text[..end]);
                self.output_bytes_emitted += end;
                return;
            }
        }
        self.output_bytes_emitted += text.len();
        self.output.push_str(text);
    }

    /// Generation-checked immutable access. Returns `None` for stale or
    /// sentinel handles.
    pub fn get(&self, id: ValueId) -> Option<&Slot> {
        let index = id.slot_index()?;
        match self.slots.get(index)? {
            SlotState::Occupied(slot) if slot.generation == id.generation() => Some(slot),
            _ => None,
        }
    }

    /// Generation-checked mutable access.
    pub fn get_mut(&mut self, id: ValueId) -> Option<&mut Slot> {
        let index = id.slot_index()?;
        match self.slots.get_mut(index)? {
            SlotState::Occupied(slot) if slot.generation == id.generation() => Some(slot),
            _ => None,
        }
    }

    /// Immutable access to just the payload.
    pub fn object(&self, id: ValueId) -> Option<&RObject> {
        self.get(id).map(|slot| &slot.body)
    }

    /// Mutable access to just the payload.
    pub fn object_mut(&mut self, id: ValueId) -> Option<&mut RObject> {
        self.get_mut(id).map(|slot| &mut slot.body)
    }

    pub fn is_live(&self, id: ValueId) -> bool {
        if id.is_sentinel() {
            return true;
        }
        self.get(id).is_some()
    }
}
