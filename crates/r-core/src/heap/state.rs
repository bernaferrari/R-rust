//! State owned by individual runtime subsystems.

use super::{
    CallingHandlerEntry, NamespaceRuntime, PrimitiveDispatcher, RestartEntry, S4ClassTable,
};
use crate::id::ValueId;

#[derive(Debug, Default)]
pub struct PrimitiveMethods {
    pub generic: Option<ValueId>,
    pub table: Option<ValueId>,
    pub suppressed: bool,
}

/// The session clock GNU initializes as `StartTime`. CPU usage is a
/// process measure, but elapsed time belongs to the session's creation:
/// embedded hosts can run several independent sessions in one process and
/// each one answers proc.time against its own start exactly as one GNU R
/// process answers against `InitUnix`. GNU uses the wall clock rather
/// than a monotonic clock and rounds the measure to milliseconds exactly
/// as sys-unix.c's `R_getProcTime` arranges.
#[derive(Debug)]
pub struct SessionClock {
    started_at: web_time::SystemTime,
}

fn wall_clock_now() -> web_time::SystemTime {
    #[cfg(miri)]
    {
        web_time::SystemTime::UNIX_EPOCH
    }
    #[cfg(not(miri))]
    {
        web_time::SystemTime::now()
    }
}

impl Default for SessionClock {
    fn default() -> Self {
        Self {
            started_at: wall_clock_now(),
        }
    }
}

impl SessionClock {
    pub fn elapsed_seconds(&self) -> f64 {
        let elapsed = match wall_clock_now().duration_since(self.started_at) {
            Ok(duration) => duration.as_secs_f64(),
            Err(error) => -error.duration().as_secs_f64(),
        };
        libm::rint(elapsed * 1000.0) * 1e-3
    }
}

/// Session-owned statistics Fortran COMMON state. GNU keeps these values in
/// linker-shared `/pprpar/`, `/pprz01/`, `/spsmooth/`, `/spans/` and
/// `/consts/` blocks. They are plain numeric control data — never object
/// ownership — so the pure runtime stores them outside the arena where GC is
/// irrelevant, with one copy per session exactly as a process-local COMMON
/// block arranged in GNU.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatsFortranCommon {
    // /pprpar/
    pub ifl: i32,
    pub lf: i32,
    pub span: f64,
    pub alpha: f64,
    pub big: f64,
    // /pprz01/
    pub conv: f64,
    pub maxit: i32,
    pub mitone: i32,
    pub cutmin: f64,
    pub fdel: f64,
    pub cjeps: f64,
    pub mitcj: i32,
    // /spsmooth/
    pub df: f64,
    pub gcvpen: f64,
    pub ismethod: i32,
    pub trace: bool,
    // /spans/ and /consts/; no registered entry mutates these, but keeping
    // them in the same session-owned record makes the COMMON ownership explicit.
    pub supsmu_spans: [f64; 3],
    pub supsmu_big: f64,
    pub supsmu_sml: f64,
    pub supsmu_eps: f64,
}

impl Default for StatsFortranCommon {
    fn default() -> Self {
        Self {
            ifl: 6,
            lf: 2,
            span: 0.0,
            alpha: 0.0,
            big: 1.0e20,
            conv: 0.005,
            maxit: 20,
            mitone: 20,
            cutmin: 0.1,
            fdel: 0.02,
            cjeps: 0.001,
            mitcj: 1,
            df: 4.0,
            gcvpen: 1.0,
            ismethod: 0,
            trace: false,
            supsmu_spans: [0.05, 0.2, 0.5],
            supsmu_big: 1.0e20,
            supsmu_sml: 1.0e-7,
            supsmu_eps: 1.0e-3,
        }
    }
}

impl StatsFortranCommon {
    /// ppr.f's `setsmu`: reset only the smoothing method and trace switch;
    /// the PPR span/bass/optlevel and spline controls deliberately survive.
    pub fn setsmu(&mut self, trace: i32) {
        self.ismethod = 0;
        self.trace = trace != 0;
    }

    /// ppr.f's `setppr`: negative method encodes tracing as `-(ism + 1)`.
    pub fn setppr(&mut self, span: f64, alpha: f64, optlevel: i32, ism: i32, df: f64, gcvpen: f64) {
        self.span = span;
        self.lf = optlevel;
        self.alpha = alpha;
        if ism >= 0 {
            self.ismethod = ism;
            self.trace = false;
        } else {
            self.ismethod = -(ism + 1);
            self.trace = true;
        }
        self.df = df;
        self.gcvpen = gcvpen;
    }
}

/// Exact payload identity of one interned symbol object: print name plus
/// GNU's value/internal lanes.
pub(crate) type CanonicalSymbolKey = (crate::intern::SymId, ValueId, ValueId);

/// A session-owned host rendering can alias the current errbuf while
/// they have identical contents. Only a distinct rendering owns storage.
#[derive(Debug, Default)]
pub(super) enum Uncaught {
    #[default]
    Empty,
    Shared,
    Owned(Vec<u8>),
    Denied,
}

/// Generational slots, garbage collection and live allocation counters.
#[derive(Debug, Default)]
pub struct Arena {
    pub(super) constants: super::constants::Registry,
    /// Non-slot payload retained for geterrmessage(), charged until replaced.
    pub(super) err_message: Vec<u8>,
    pub(super) uncaught: Uncaught,
    pub(super) workspace_bytes: std::rc::Rc<std::cell::Cell<usize>>,
    pub(crate) slots: super::storage::Slots,
    pub(crate) marks: Vec<u32>,
    pub(crate) padding: usize,
    pub(super) borrowed_storage: Option<(usize, usize, usize)>,
    pub(super) account_storage: bool,
    /// A nonzero generation identifies a live atomic slot with no edges.
    /// Mutable access clears the entry before attributes or type can change.
    pub(crate) atomic_leaf_generations: Vec<u32>,
    /// Exact sequence summaries for dense vectors built by a range producer.
    pub(super) sequence_sums: std::collections::HashMap<ValueId, f64>,
    /// The base binding updated after every top-level evaluation. Its
    /// current value is traced separately from stable package edges.
    pub(crate) last_value_binding: Option<(ValueId, crate::intern::SymId)>,
    pub(crate) package_reachability: Option<crate::gc::PackageReachability>,
    /// Canonical symbol objects keyed by their exact payload fields. The
    /// table is a reuse cache rather than a root: entries are validated
    /// through the generational handle before reuse, and dead entries are
    /// harmless because a miss simply allocates the symbol again.
    pub(crate) canonical_symbols: std::collections::HashMap<CanonicalSymbolKey, crate::id::ValueId>,
    pub free_head: Option<u32>,
    pub(super) live_count: usize,
    /// High-water mark of simultaneously live slots since the last reset —
    /// the measurement long-running evaluation uses to prove collection
    /// bounds occupancy rather than merely sweeping at the statement end.
    pub(super) peak_live_count: usize,
    /// Bytes of vector payload data, used as a GC pressure heuristic.
    pub(super) payload_bytes: usize,
    /// User-invoked gc() flags one collection request. The next transparent
    /// safepoint — a loop-iteration boundary whose evaluator temporaries
    /// are all rooted, or the statement boundary — performs the round with
    /// full root knowledge; the flag clears when the round runs. Opaque
    /// primitive extents veto mid-evaluation rounds without clearing the
    /// latch, so a gc() inside deep primitive nesting still collects at the
    /// first transparent point afterward.
    pub gc_requested: bool,
    /// Accumulate wall time only while this session has gc.time() enabled.
    pub gc_timing: bool,
    pub gc_elapsed: std::time::Duration,
    pub gc_timed_collections: usize,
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
    pub(super) surviving_payload_bytes: usize,
    pub(super) allocations_since_gc: usize,
    /// High-water mark of live payload bytes since the last reset — the
    /// honest memory-bound measurement: object counts proxy allocation
    /// churn, payload bytes are the actual occupancy loop collection
    /// must plateau.
    pub(super) peak_payload_bytes: usize,
    /// Completed mark/sweep rounds — instrumentation for the collector's
    /// dynamic-trigger contract and the mid-evaluation safepoint probes.
    pub(super) collection_count: usize,
    /// Rounds run at transparent loop-iteration safepoints rather than
    /// statement boundaries. This separates proof of mid-evaluation
    /// collection from the boundary maintenance that has always existed.
    pub(super) mid_eval_collection_count: usize,
    /// gcinfo reporting state — the primitive returns the PRIOR value exactly as GNU.
    pub gcinfo_state: bool,
    /// Both torture entry points share one per-session allocation schedule.
    pub gctorture_gap: i32,
    pub gctorture_wait: i32,
    /// Long-lived host roots — retained FFI values stay live across
    /// collections exactly as the facade's retained surface needs.
    pub retained_roots: crate::roots::RootTable,
    /// Weak-reference finalizers whose keys died in completed collections —
    /// `(weakref, finalizer)` pairs queued heap-side because the collector
    /// itself must never evaluate user code mid-sweep. The statement
    /// boundary drains the queue exactly as GNU runs pending finalizers at
    /// opportune points. No constructor for weak references exists yet, so
    /// the queue is empty in practice; the execution contract lands with
    /// the constructor surface.
    pub pending_finalizers: Vec<(crate::id::ValueId, crate::id::ValueId)>,
    /// Imported GNU compiled closure → its bytecode object. GNU stores the
    /// byte-compiled body in the closure's body slot directly; the pure world
    /// executes the source expression carried in constant zero instead, so
    /// the association lives here exactly as a body-slot shadow — the
    /// collector keeps the bytecode alive while its closure is reachable and
    /// drops the entry when the closure dies, reproducing the reachability
    /// GNU's body edge arranges. `compiler::disassemble` reads the original
    /// opcode and constant tables back through this table.
    pub(crate) compiled_bodies: std::collections::HashMap<ValueId, ValueId>,
    /// Registration order for live weak references, newest-first ordering
    /// reproducing GNU's head-inserted weakref chain when several keys die
    /// in one collection. Handles are generation-checked, so slot reuse can
    /// never collide with a stale registration entry.
    pub(super) weakref_epochs: std::collections::HashMap<crate::id::ValueId, u64>,
    /// Monotonic source for weakref registration order. GNU's ordering is
    /// a linked-list prepend; the pure heap keeps the same ordering as data
    /// because its object graph has no intrusive next pointer.
    pub(super) next_weakref_epoch: u64,
}

/// One registered top-level task callback (`addTaskCallback`).
#[derive(Debug, Clone)]
pub struct TaskCallbackEntry {
    pub id: u64,
    pub name: String,
    pub func: ValueId,
    pub data: Option<ValueId>,
}

/// Call frames and dynamic state used while evaluating R code.
#[derive(Debug, Default)]
pub struct EvalState {
    pub jit: crate::eval::jit::Jit,
    /// The closure context stack GNU's sys.* family reads — one entry per
    /// active closure application, innermost last.
    pub contexts: Vec<crate::heap::ContextFrame>,
    /// The upper crate's primitive dispatch, installed at session construction.
    pub primitive_dispatcher: Option<PrimitiveDispatcher>,
    pub warning_dispatcher: Option<super::WarningDispatcher>,
    /// Resolve names in serialized builtin and special function records.
    pub primitive_lookup: Option<fn(&str) -> Option<crate::primitive_ids::PrimitiveId>>,
    /// Primitive activations whose Rust locals the evaluator cannot inspect.
    /// Control forms implemented by the core evaluator stay outside this
    /// count; loop safepoints collect only when it is zero, so opaque
    /// primitive temporaries can never be swept early. The shared cell lets
    /// the RAII guard own a reference independent of the heap borrow, so
    /// the decrement is panic-safe exactly as the root frames are.
    pub(super) opaque_primitive_depth: std::rc::Rc<std::cell::Cell<usize>>,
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
    /// Argument chain and last selected class while NextMethod resumes a group generic.
    pub group_continuation: Option<(crate::id::ValueId, crate::intern::SymId)>,
    pub s3_dispatch: Vec<(String, crate::id::ValueId, Vec<String>)>,
    /// S4 class registry — name → (ordered slots with types, contains
    /// parent) exactly as GNU's class table.
    pub s4_classes: S4ClassTable,
    /// NULL and emptyenv() have no arena header. Their marker, like a
    /// reference object's S4 bit, belongs to one interpreter session.
    pub null_is_s4: bool,
    pub empty_env_is_s4: bool,
    /// GNU `.cache_class` S4→S3 inheritance cache — S4 class name → full
    /// class vector (`extendsForS3`) consulted by `UseMethod` and `.class2`.
    pub s4_s3_extends: std::collections::HashMap<String, Vec<String>>,
    pub primitive_methods:
        std::collections::HashMap<crate::primitive_ids::PrimitiveId, PrimitiveMethods>,
    pub primitive_methods_disabled: bool,
    pub methods_dispatch_disabled: bool,
    /// Debug-marked closures — the .Internal debug machinery's state.
    pub debugged: std::collections::HashSet<crate::id::ValueId>,
    /// GNU `debuggingState()` toggle (inverted so `Default` starts enabled).
    pub debugging_disabled: bool,
    /// Per-session `mem.maxNSize` / `mem.maxVSize` limits (`None` means `Inf`).
    pub mem_max_nsize: Option<f64>,
    pub mem_max_vsize: Option<f64>,
    /// Interrupt suspension flag — GNU's interruptsSuspended state.
    pub interrupts_suspended: bool,
    /// The visibility flag — GNU's R_Visible exactly. Evaluation sets it
    /// true; invisible-returning forms (assignment, loops, print/cat,
    /// invisible()) clear it after their inner evaluations complete, so the
    /// flag left standing after any evaluation is that evaluation's
    /// visibility. Closure application inherits the body's final visibility
    /// with no machinery — exactly as GNU.
    pub visible: bool,
    /// Each active loop's evaluation environment, innermost last.
    /// A delayed expression can be forced by another closure or loop.
    pub loop_frames: Vec<crate::id::ValueId>,
    /// The actual call expression of the primitive currently dispatching
    /// — replace/restore across the dispatch exactly as GNU's Rf_printcall
    /// discipline arranges: mathlib warning attribution deparses the
    /// user's own invocation (alias head included), never a synthesized
    /// canonical reconstruction. Transient mid-evaluation state exactly
    /// as error_call — always restored before expression boundaries, so
    /// the collector never observes it.
    pub primitive_call: crate::id::ValueId,
    /// Lexical caller of a special .Internal evaluating raw expressions.
    /// This is an identity check only. The evaluation itself roots the caller.
    pub(crate) special_internal_env: Option<ValueId>,
    /// Active synthetic setter and the source assignment it represents.
    /// Both are rooted by eval_replacement_setter until the setter unwinds.
    pub replacement_call: Option<(ValueId, ValueId)>,
    pub(super) replacement_context: Option<super::scopes::ReplacementContext>,
    /// Session options as insertion-ordered name/value pairs — GNU's
    /// options list in miniature; reads fall back to width's default.
    pub options: Vec<(String, ValueId)>,
    pub(crate) expressions_index: std::cell::Cell<usize>,
    /// Prevent recursive page creation in a user-supplied device callback.
    pub opening_default_device: bool,
    /// The lazily-allocated width fallback value — 80 exactly as GNU's
    /// default, allocated on first use so the heap owns the object.
    pub options_width_fallback: Option<ValueId>,
    /// Pending return value of the currently exiting closure context while its
    /// `on.exit()` handlers run — GNU's `R_ExitContext->returnValue`.
    pub exit_return_value: Option<ValueId>,
    /// A closure removed from contexts can still return during on.exit.
    /// finish_closure_activation keeps these frames rooted until cleanup.
    pub exiting_frames: Vec<ValueId>,
    /// Active source reference during expression/block/closure evaluation —
    /// GNU's `R_Srcref`.
    pub current_srcref: ValueId,
    /// Registered top-level task callbacks (`addTaskCallback` / `removeTaskCallback`).
    pub task_callbacks: Vec<TaskCallbackEntry>,
    /// Monotonic counter for generating default task callback names/ids.
    pub next_task_callback_id: u64,
}

/// Errors, warnings, handlers and restart state for this session.
#[derive(Debug, Default)]
pub struct ConditionState {
    /// GNU warns once per session about the upcoming sequence recycling default.
    pub warned_sequence_recycle: bool,
    /// Deferred warning texts — GNU's end-of-task warning queue. The harness
    /// drains this into `Warning message:` blocks after each top-level task.
    pub pending_warnings: Vec<(Vec<u8>, Option<String>)>,
    /// Absolute sequence numbers prevent a setter warning from changing
    /// an unrelated warning after a handler flushed the original queue.
    pub warnings_queued: u64,
    /// Setter heads and warning numbers for the currently active setter.
    /// No language object or promise survives in the diagnostic queue.
    pub setter_warnings: Vec<(u64, crate::intern::SymId)>,
    /// Parse-time literal warnings keyed by top-level expression index —
    /// GNU attaches each warning to the expression carrying the literal,
    /// flushing it at that expression's end-of-task exactly as the REPL.
    pub parse_warning_schedule: Vec<(usize, String)>,
    /// suppressWarnings dynamic state — warnings raised while true are dropped.
    pub warn_suppressed: bool,
    /// The call expression of the innermost raising frame while an error
    /// propagates — GNU's context-stack conditionCall discipline exactly:
    /// attached once at the frame that raised, never overwritten as the
    /// error unwinds outward, cleared when the condition is handled or
    /// reaches the top level. NIL means no error in flight.
    pub error_call: crate::id::ValueId,
    /// The admitted stack snapshot belongs to this error, including
    /// while its closure frames unwind and collections run.
    pub error_traceback: crate::eval::ErrorTraceback,
    /// Failed argument matching and genuine primitive calls have a diagnostic
    /// call but no additional closure frame for the concise traceback.
    pub error_before_entry: bool,
    /// The dynamic restart registry — withRestarts frames push entries,
    /// invokeRestart unwinds to them. Innermost last exactly as GNU.
    pub restart_stack: Vec<RestartEntry>,
    pub(crate) restart_context: Option<super::RestartContext>,
    /// The calling-handler chain — withCallingHandlers frames consult at
    /// signal time without unwinding exactly as GNU.
    pub calling_handlers: Vec<CallingHandlerEntry>,
    pub global_handlers: Vec<CallingHandlerEntry>,
    pub error_signaled: bool,
    /// Fresh restart identity source.
    pub next_restart_id: u64,
    /// Message suppression depth — suppressMessages increments while its
    /// expression evaluates; message() is silent above zero exactly as GNU.
    pub message_suppressed: i32,
}

/// Lifecycle of a connection after it stops being an output sink.
#[derive(Debug, Default)]
pub enum SinkOwnership {
    #[default]
    Borrowed,
    Opened,
    Created,
}

#[derive(Debug, Default)]
pub struct OutputDiversion {
    pub ownership: SinkOwnership,
    pub connection: ValueId,
    pub text: String,
    pub split: bool,
}

type ConsoleListener = dyn FnMut(bool, &[u8]) -> std::io::Result<()>;

#[derive(Default)]
pub(super) struct ConsoleStream {
    listener: Option<Box<ConsoleListener>>,
    error: Option<std::io::Error>,
}

impl std::fmt::Debug for ConsoleStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConsoleStream")
            .field("active", &self.listener.is_some())
            .field("error", &self.error)
            .finish()
    }
}

impl ConsoleStream {
    fn send(&mut self, diagnostic: bool, bytes: &[u8]) {
        if !bytes.is_empty()
            && self.error.is_none()
            && let Some(listener) = &mut self.listener
        {
            self.error = listener(diagnostic, bytes).err();
        }
    }
}

/// Live byte cursor backing `stdin()` while executing a script file, so
/// inline `readLines(n = ...)` calls consume the immediately following lines
/// from the script stream before parsing resumes — matching GNU `Rscript`.
#[derive(Debug, Default)]
pub struct ScriptStdin {
    pub bytes: Vec<u8>,
    pub cursor: usize,
}

#[derive(Debug, Default)]
pub struct IoState {
    pub(super) console_stream: ConsoleStream,
    /// Active script byte stream when executing a file via `eval_full_bytes`.
    pub script_stdin: Option<ScriptStdin>,
    /// The process umask shadow GNU's Sys.umask mutates — applied
    /// explicitly at file/dir creation since the test harness shares the
    /// real process mask.
    pub umask_state: i64,
    /// bindtextdomain registry — domain to translation directory.
    pub text_domains: std::collections::HashMap<String, String>,
    /// Session environment overrides — the pure-safe answer to Sys.setenv
    /// being process-global unsafe mutation in modern Rust. Writes land in
    /// this map, along with the session's initial locale settings. None
    /// marks an explicit unset. See environment_value for fallback policy.
    pub env_vars: std::collections::HashMap<String, Option<String>>,
    /// Cached independently on the first defaulted save and serialization.
    pub save_version: Option<u32>,
    pub serialize_version: Option<u32>,
    /// gram.y latches pipe binding after its first successful feature check.
    pub pipebind_enabled: bool,
    /// GNU coerce.c caches this setting on the first same-mode list or expression conversion.
    pub as_vector_experiments: Option<bool>,
    /// Output capture — kept `pub(super)` so all emissions flow through `emit*`
    /// and text/byte/transcript lanes cannot desync.
    pub(super) output: String,
    /// True only for a host running a live R prompt.
    pub interactive: bool,
    /// Byte-exact stdout capture parallel to `output`. Rprintf-style native
    /// output is a byte stream in GNU and can be invalid UTF-8; the String
    /// lane remains the embedder-facing Unicode projection, while native
    /// hosts drain this lane when byte fidelity matters.
    pub(super) output_bytes: Vec<u8>,
    /// GNU's message lane before it is drained onto stderr.
    pub(super) message_output: String,
    /// Byte ranges in the current transcript when the host requests
    /// separate, chronologically ordered streams.
    pub(super) message_ranges: Option<Vec<std::ops::Range<usize>>>,
    /// Chronological console transcript across stdout and message emissions.
    pub(super) transcript: String,
    /// Byte-exact chronological transcript parallel to `transcript`. GNU's
    /// console is a byte stream: invalid native bytes keep their order here
    /// even though the String projection replaces them for embedders.
    pub(super) transcript_bytes: Vec<u8>,
    /// The LC_CTYPE locale selected when the session was initialized.
    pub locale_ctype: String,
    /// The LC_COLLATE locale selected when the session was initialized —
    /// GNU's Scollate ordering (sort/order/factor levels/character
    /// relational operators) resolves through it.
    pub locale_collate: String,
    /// LC_NUMERIC starts at C independently of the process environment.
    pub locale_numeric: crate::locale::formatting::FormattingLocale,
    pub locale_monetary: crate::locale::formatting::FormattingLocale,
    /// Kept separately for LC_ALL queries. Changing monetary state cannot
    /// implicitly change the timestamp or message locale.
    pub locale_time: String,
    pub locale_messages: String,
    /// The session's native codeset family for translateChar/mkChar semantics.
    pub native_encoding: crate::locale::NativeEncoding,
    /// Output sinks stack and may split into their predecessor. The
    /// independently replaceable message channel never splits.
    pub output_diversions: Vec<OutputDiversion>,
    pub message_diversion: Option<OutputDiversion>,
    pub text_connection_targets:
        std::collections::HashMap<usize, (crate::id::ValueId, crate::intern::SymId)>,
    /// Last issued connection identity. Zero denotes a null pointer.
    pub connection_serial: u64,
    /// GNU's integer-indexed user-connection table. Entries hold the
    /// connection-identity external object; indexes 0 through 2 are the
    /// standard terminal connections and never appear here.
    pub connection_table: Vec<Option<crate::id::ValueId>>,
    /// The embedder's virtual file store — browser files persist
    /// bytes by path exactly as the wasm/android hosts consume them.
    pub browser_files: std::collections::HashMap<String, Vec<u8>>,
    /// The browser-file keys the runtime itself provisioned (R_HOME
    /// resources and baked library files) rather than the host imported
    /// or the session wrote. R-level directory listing sees the union
    /// exactly as reads hit those paths; the host file-management
    /// contract enumerates only the embedder's own files, so these keys
    /// must be distinguishable. enable_browser_files re-keys this set
    /// in lockstep with the store exactly as it re-keys the files.
    pub runtime_resource_keys: std::collections::HashSet<String>,
    /// Explicit metadata for existing virtual entries only. Default files
    /// and directories need no extra allocation.
    pub(crate) browser_metadata: std::collections::HashMap<String, crate::vfile::BrowserMetadata>,
    pub browser_directories: std::collections::HashSet<String>,
    pub browser_cwd: String,
    /// Arguments explicitly supplied by the embedder. Never inherit the
    /// hosting application's argv in confined or embedded sessions.
    pub command_args: Vec<String>,
    /// Lazily created for standalone native sessions. Dropping the session
    /// cleans up only this directory, never an embedder-supplied path.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) session_temp: std::cell::OnceCell<SessionTemp>,
    /// Application-owned temporary directory, when configured.
    pub temp_dir: Option<String>,
    /// When set, the virtual store IS the filesystem exactly as the
    /// browser facade's contract: reads never fall through to the host,
    /// writes never escape — the confined-session semantics wasm needs.
    pub browser_files_enabled: bool,
    /// Only trusted native script hosts can grant process access.
    pub(super) host_process_enabled: bool,
    /// Host filesystem confinement exactly as the facade's runtime path
    /// policy contracts: when set, absolute paths and paths escaping the
    /// virtual root are refused before any host access. None is the
    /// permissive native default.
    pub path_policy: Option<crate::path_policy::PathPolicy>,
    /// The host-configured output byte budget — emission past the
    /// cap drops silently, the memory protection exactly as the
    /// facade's output limit. Both console and diversion buffers
    /// share this single per-emission charge.
    pub output_byte_cap: Option<usize>,
    /// Whether the cap dropped emission this evaluation — the transcript
    /// marker decision rides this exactly as the facade's truncated flag.
    pub output_capture_truncated: bool,
    /// Cumulative bytes emitted this evaluation — the cap measures the
    /// eval's total output, not the drained buffer's momentary length,
    /// exactly as the facade's per-eval limit contract needs. The session
    /// resets the counter at each eval boundary.
    pub output_bytes_emitted: usize,
}

/// Base and global environments, package namespaces and library search paths.
#[derive(Debug, Default)]
pub struct PackageState {
    /// Weak identity guards for bundled default methods with native kernels.
    /// The method, formals, body and lexical environment must all still match.
    /// Never root these handles or use them to resolve a method.
    pub default_methods: std::collections::HashMap<crate::intern::SymId, [ValueId; 4]>,
    /// Library search path — GNU's .libPaths() state, scanned by
    /// find.package and system.file exactly as the loader does.
    pub lib_paths: Vec<String>,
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
    /// Session-owned .Devices pairlist. Updating it never mutates a
    /// replacement supplied by user code through an unlocked base binding.
    pub device_list: Option<crate::id::ValueId>,
    /// Parsed stats wrapper expressions belong to this heap. Their argument
    /// bindings and evaluation environments are fresh on every invocation.
    pub rate_reciprocal: Option<ValueId>,
    pub rate_scale_deviation: Option<ValueId>,
    /// Parameters of the active nnet model, retained only until unset.
    pub nnet_layout: Option<[crate::id::ValueId; 8]>,
    /// Row count, training matrix and case weights used by VR_dfunc.
    pub nnet_training: Option<[crate::id::ValueId; 3]>,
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
    pub loading_source_packages: std::collections::HashSet<String>,
    pub namespace_runtime: std::collections::HashMap<String, NamespaceRuntime>,
}

/// Host budgets, cancellation and measurements used to enforce them.
#[derive(Debug, Default)]
pub struct ResourceLimits {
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
}

impl PackageState {
    /// Replace an existing binding in place and append newly loaded names once.
    pub fn register_loaded_namespace(&mut self, name: &str, namespace: ValueId) {
        if self
            .package_registry
            .insert(name.to_owned(), namespace)
            .is_none()
        {
            self.loaded_namespace_order.push(name.to_owned());
        }
    }
}

impl IoState {
    /// Confinement takes precedence even if enabled after the grant.
    pub fn host_process_allowed(&self) -> bool {
        !cfg!(any(target_arch = "wasm32", target_os = "android"))
            && self.host_process_enabled
            && !self.browser_files_enabled
            && self.path_policy.is_none()
    }

    /// Explicit session values and explicit unsets always win. Check the
    /// capability on every fallback since a host may enable confinement
    /// after granting native process access.
    pub fn environment_value(&self, name: &str) -> Option<String> {
        if let Some(value) = self.env_vars.get(name) {
            return value.clone();
        }
        if name == "R_SESSION_TMPDIR" {
            return self.temporary_directory().ok();
        }
        if !self.host_process_allowed() || name.is_empty() || name.contains(['=', '\0']) {
            return None;
        }
        std::env::var(name).ok()
    }

    /// Session-owned tempdir, shared by R, child processes and the embedder.
    /// Browser and application directories never require a host temp lookup.
    pub fn temporary_directory(&self) -> std::io::Result<String> {
        if self.browser_files_enabled {
            return Ok("/tmp".to_owned());
        }
        if let Some(temp) = &self.temp_dir {
            return Ok(temp.clone());
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok("/tmp".to_owned())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session_temp_path()?
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| std::io::ErrorKind::InvalidData.into())
        }
    }

    pub fn enable_host_process_capabilities(&mut self) {
        self.host_process_enabled = true;
    }

    /// One synchronous observer, installed only for the evaluation that
    /// owns it. A failed writer sees no more fragments.
    pub fn start_console_stream(
        &mut self,
        listener: impl FnMut(bool, &[u8]) -> std::io::Result<()> + 'static,
    ) {
        self.console_stream = ConsoleStream {
            listener: Some(Box::new(listener)),
            error: None,
        };
    }

    pub fn finish_console_stream(&mut self) -> std::io::Result<()> {
        std::mem::take(&mut self.console_stream)
            .error
            .map_or(Ok(()), Err)
    }

    /// Post-evaluation diagnostic and truncation fragments have already
    /// been admitted by the session; do not charge or divert them twice.
    pub fn stream_fragment(&mut self, diagnostic: bool, bytes: &[u8]) {
        self.console_stream.send(diagnostic, bytes);
    }

    /// Emit output bytes: diverted to the sink file while one is active,
    /// the capture buffer otherwise — GNU's sink() diversion point.
    pub fn emit(&mut self, text: &str) {
        self.emit_channel(text, false);
    }

    pub fn emit_message(&mut self, text: &str) {
        self.emit_channel(text, true);
    }

    /// Emit one byte-oriented native-output fragment. GNU's Rprintf lane is
    /// not constrained to valid UTF-8. The byte lane preserves the fragment
    /// exactly for native hosts; the legacy String lane receives the same
    /// lossy projection embedders can represent.
    pub fn emit_bytes(&mut self, bytes: &[u8]) {
        self.emit_native(bytes, false);
    }

    pub fn emit_message_bytes(&mut self, bytes: &[u8]) {
        self.emit_native(bytes, true);
    }

    fn emit_native(&mut self, bytes: &[u8], message: bool) {
        let diverted = if message {
            self.message_diversion.is_some()
        } else {
            !self.output_diversions.is_empty()
        };
        if diverted {
            // Text sinks retain their existing Unicode projection.
            self.emit_channel(&String::from_utf8_lossy(bytes), message);
            return;
        }
        let remaining = self.output_byte_cap.map_or(usize::MAX, |cap| {
            cap.saturating_sub(self.output_bytes_emitted)
        });
        let end = bytes.len().min(remaining);
        self.output_capture_truncated |= end < bytes.len();
        self.output_bytes_emitted += end;
        let bytes = &bytes[..end];
        self.console_stream.send(message, bytes);
        let projected = String::from_utf8_lossy(bytes);
        if message {
            self.message_output.push_str(&projected);
            Self::record_message(&mut self.message_ranges, self.transcript_bytes.len(), end);
        } else {
            self.output_bytes.extend_from_slice(bytes);
            self.output.push_str(&projected);
        }
        self.transcript_bytes.extend_from_slice(bytes);
        self.transcript.push_str(&projected);
    }

    fn record_message(ranges: &mut Option<Vec<std::ops::Range<usize>>>, start: usize, len: usize) {
        if len != 0
            && let Some(ranges) = ranges
        {
            let end = start + len;
            if let Some(last) = ranges.last_mut().filter(|r| r.end == start) {
                last.end = end;
            } else {
                ranges.push(start..end);
            }
        }
    }

    fn emit_channel(&mut self, text: &str, message: bool) {
        let remaining = self.output_byte_cap.map_or(usize::MAX, |cap| {
            cap.saturating_sub(self.output_bytes_emitted)
        });
        let mut end = text.len().min(remaining);
        if end < text.len() {
            self.output_capture_truncated = true;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
        }
        self.output_bytes_emitted += end;
        let added = &text[..end];
        if message {
            if let Some(capture) = &mut self.message_diversion {
                capture.text.push_str(added);
            } else {
                self.message_output.push_str(added);
                self.console_stream.send(true, added.as_bytes());
                Self::record_message(
                    &mut self.message_ranges,
                    self.transcript_bytes.len(),
                    added.len(),
                );
                self.transcript_bytes.extend_from_slice(added.as_bytes());
                self.transcript.push_str(added);
            }
            return;
        }
        for destination in self.output_diversions.iter_mut().rev() {
            destination.text.push_str(added);
            if !destination.split {
                return;
            }
        }
        self.output.push_str(added);
        self.console_stream.send(false, added.as_bytes());
        self.output_bytes.extend_from_slice(added.as_bytes());
        self.transcript_bytes.extend_from_slice(added.as_bytes());
        self.transcript.push_str(added);
    }

    pub fn set_track_message_ranges(&mut self, enabled: bool) {
        self.message_ranges = enabled.then(Vec::new);
    }

    pub fn tracking_message_ranges(&self) -> bool {
        self.message_ranges.is_some()
    }

    /// Take all synchronized console capture lanes atomically.
    pub fn take_capture(&mut self) -> ConsoleCaptureSnapshot {
        ConsoleCaptureSnapshot {
            stdout: std::mem::take(&mut self.output),
            stdout_bytes: std::mem::take(&mut self.output_bytes),
            messages: std::mem::take(&mut self.message_output),
            transcript: std::mem::take(&mut self.transcript),
            transcript_bytes: std::mem::take(&mut self.transcript_bytes),
            message_ranges: self
                .message_ranges
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default(),
        }
    }
}

/// Snapshot drained from [`IoState::take_capture`].
#[derive(Debug, Default)]
pub struct ConsoleCaptureSnapshot {
    pub stdout: String,
    pub stdout_bytes: Vec<u8>,
    pub messages: String,
    pub transcript: String,
    pub transcript_bytes: Vec<u8>,
    pub message_ranges: Vec<std::ops::Range<usize>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(super) struct SessionTemp(tempfile::TempDir);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for SessionTemp {
    fn drop(&mut self) {
        // setwd() is process-wide on native hosts. Never invalidate the
        // working directory of a still-running host or another session.
        if std::env::current_dir().is_ok_and(|cwd| cwd.starts_with(self.0.path())) {
            self.0.disable_cleanup(true);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl IoState {
    pub fn session_temp_path(&self) -> std::io::Result<&std::path::Path> {
        if let Some(SessionTemp(dir)) = self.session_temp.get() {
            return Ok(dir.path());
        }
        if self.path_policy.is_some() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let mut builder = tempfile::Builder::new();
        builder.prefix("Rtmp").rand_bytes(12);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.tempdir_in(std::env::temp_dir().canonicalize()?)?;
        Ok(self.session_temp.get_or_init(|| SessionTemp(dir)).0.path())
    }
}
