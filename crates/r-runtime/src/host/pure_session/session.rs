//! Session lifecycle, evaluation, resource limits, runtime paths, and
//! direct result construction.

use crate::value::session::Session;

use super::super::value_snapshot::bounded_snapshot;
use super::super::values::{RResult, RValue};
use super::types::{PureArenaStats, PureResourceLimits, PureRuntimeInfo, PureSession};

static NEXT_PURE_SESSION_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

// A slot/generation pair is unique only within its original heap. Allocate
// opaque session and numeric root identities from the same process serial.
// No state is published through the counter, so relaxed ordering suffices.
pub(super) fn next_host_id() -> Option<u64> {
    use std::sync::atomic::Ordering;
    NEXT_PURE_SESSION_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .ok()
}

impl Default for PureSession {
    fn default() -> Self {
        Self::new()
    }
}

fn limit_result_output(mut output: String, limit: Option<usize>) -> String {
    if let Some(limit) = limit
        && output.len() > limit
    {
        let mut boundary = limit;
        while !output.is_char_boundary(boundary) {
            boundary -= 1;
        }
        output.truncate(boundary);
        output.push_str("\n[result output truncated by runtime limit]");
        output.shrink_to_fit();
    }
    output
}

impl PureSession {
    /// # Panics
    /// Panics if session initialization fails. Use [`Self::try_new`] when
    /// the host can report initialization failures to its caller.
    pub fn new() -> Self {
        Self::try_new().unwrap_or_else(|error| unreachable!("{error}"))
    }

    /// Construct the session only after installing all required R sources.
    pub fn try_new() -> Result<Self, super::facade::RSessionError> {
        use super::facade::RSessionError::InitFailed;
        // std::env::temp_dir panics on wasm32-unknown-unknown; browser
        // sessions sandbox every path through the virtual store anyway.
        #[cfg(target_arch = "wasm32")]
        let host_temp = "/tmp".to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        let host_temp = std::env::temp_dir().to_string_lossy().into_owned();
        let runtime_paths =
            super::facade::RuntimePaths::new(host_temp.clone(), host_temp, None::<String>);
        let mut session = Session::try_new().map_err(|error| InitFailed(error.to_string()))?;
        session.heap.packages.lib_paths = runtime_paths.library_paths();
        let session_id = next_host_id()
            .ok_or_else(|| InitFailed("session identifier space exhausted".into()))?;
        Ok(PureSession {
            session,
            max_execution_time_ms: 0,
            result_limit: None,
            session_id,
            retained: Default::default(),
            runtime_paths,
        })
    }

    /// Enable the browser file store exactly as the facade's contract —
    /// the virtual store becomes the filesystem: reads never fall through
    /// to the host, writes never escape. Host-side imports before or after
    /// enabling are visible to R code immediately.
    pub fn enable_browser_files(&mut self) {
        r_core::vfile::enable_browser_files(&mut self.session.heap);
        // The virtual store is the filesystem in browser mode — host
        // library scan paths are meaningless and the R-visible truth
        // is exactly the empty set the portable profile pins.
        self.session.heap.packages.lib_paths.clear();
    }

    /// Create a session confined to a virtual filesystem root exactly as
    /// the facade's browser sandbox contracts — host paths resolve
    /// through the policy gate before any filesystem access. The
    /// permissive constructor is `new` exactly as the native default.
    pub fn new_with_path_policy(allowed_roots: Vec<String>, virtual_root: &str) -> Self {
        Self::new().with_path_policy(allowed_roots, virtual_root)
    }

    /// Initialize the interpreter and apply the filesystem policy before
    /// the host receives a session.
    pub fn try_new_with_path_policy(
        allowed_roots: Vec<String>,
        virtual_root: &str,
    ) -> Result<Self, super::facade::RSessionError> {
        Ok(Self::try_new()?.with_path_policy(allowed_roots, virtual_root))
    }

    fn with_path_policy(mut self, allowed_roots: Vec<String>, virtual_root: &str) -> Self {
        let policy = crate::value::path_policy::PathPolicy::new(allowed_roots, virtual_root);
        self.session
            .heap
            .packages
            .lib_paths
            .retain(|path| policy.resolve(path).is_ok());
        self.session.heap.io.path_policy = Some(policy);
        self
    }

    /// Parse and evaluate R source into the facade's result contract:
    /// the typed snapshot of the final value, the numeric scalar view,
    /// the separated Rscript streams, and the user-emission transcript.
    pub fn eval(&mut self, code: &str) -> RResult {
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        let typed = match (full.error, full.value) {
            (Some(message), _) => RValue::Error(limit_result_output(message, self.result_limit)),
            (None, Some(value)) => match bounded_snapshot(
                &self.session.heap,
                &self.session.interner,
                value,
                self.result_limit,
            ) {
                Ok(snapshot) => snapshot,
                // Invisible assignments can succeed without exporting an
                // oversized host copy. Their bindings remain accessible.
                Err(_) if !full.visible => RValue::Null,
                Err(message) => RValue::Error(message),
            },
            (None, None) => RValue::Null,
        };
        let mut stdout_bytes = full.stdout_bytes;
        if let Some(limit) = self.result_limit
            && stdout_bytes.len() > limit
        {
            stdout_bytes.truncate(limit);
            stdout_bytes.shrink_to_fit();
        }
        let value = typed.numeric_scalar_value();
        RResult {
            value,
            typed,
            output: limit_result_output(full.output, self.result_limit),
            stdout: limit_result_output(full.stdout, self.result_limit),
            emission_output: limit_result_output(full.emission_output, self.result_limit),
            stdout_bytes,
            stderr: limit_result_output(full.stderr, self.result_limit),
        }
    }

    /// Read-only access to the underlying evaluator session — migration
    /// instrumentation inspects heap state through here.
    pub fn inner(&self) -> &Session {
        &self.session
    }

    /// Evaluate and return output exactly as the facade's string eval —
    /// the fire-and-forget shape the CLI's history plumbing consumes.
    pub fn eval_output(&mut self, code: &str) -> Result<String, String> {
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        match full.error {
            Some(message) => Err(message),
            None => Ok(full.output),
        }
    }

    /// The facade's EvalOutput shape — output transcript plus the typed
    /// final value, matching `eval_result_cancellable`. The
    /// pure world has no cancellation machinery yet; Ctrl-C during
    /// evaluation is the documented follow-up slice.
    pub fn eval_result(
        &mut self,
        code: &str,
    ) -> Result<super::facade::EvalOutput, super::facade::RSessionError> {
        Self::into_eval_output(self.eval(code))
    }

    fn into_eval_output(
        result: RResult,
    ) -> Result<super::facade::EvalOutput, super::facade::RSessionError> {
        match result.typed {
            RValue::Error(message) => Err(super::facade::RSessionError::EvalError(message)),
            value => Ok(super::facade::EvalOutput {
                output: result.output,
                value,
            }),
        }
    }

    /// Evaluate with the host's cancellation token observing SIGINT —
    /// the facade's cancellable entry point exactly. The token cell rides
    /// the heap for the evaluation's duration and clears afterward so a
    /// later non-cancellable eval never inherits a stale watch.
    pub fn eval_result_cancellable(
        &mut self,
        code: &str,
        cancellation: &super::facade::HostCancellationToken,
    ) -> Result<super::facade::EvalOutput, super::facade::RSessionError> {
        Self::into_eval_output(self.eval_cancellable(code, cancellation))
    }

    /// Forward console fragments synchronously as evaluation emits them.
    /// The listener receives (is_stderr, native_bytes) after sink diversion
    /// and output admission. It must not re-enter this session. R errors
    /// return false and writer errors are reported once cleanup completes.
    pub fn eval_streaming(
        &mut self,
        code: &str,
        cancellation: &super::facade::HostCancellationToken,
        listener: impl FnMut(bool, &[u8]) -> std::io::Result<()> + 'static,
    ) -> std::io::Result<bool> {
        self.begin_evaluation();
        self.session.heap.limits.cancellation = Some(cancellation.shared_flag());
        self.session.heap.io.start_console_stream(listener);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.session.eval_full(code).error.is_none()
        }));
        self.session.heap.limits.cancellation = None;
        let written = self.session.heap.io.finish_console_stream();
        match outcome {
            Ok(success) => written.map(|()| success),
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    /// Consume the exit status recorded by `q()` / `quit()`, if any.
    pub fn take_quit_status(&mut self) -> Option<i32> {
        self.session.take_quit_status()
    }

    /// Evaluate a native script with ordered stdout and diagnostic writes.
    /// Returns false on an R error after delivering its diagnostics.
    pub fn eval_to_streams(
        &mut self,
        code: &str,
        cancellation: &super::facade::HostCancellationToken,
        stdout: &mut impl std::io::Write,
        stderr: &mut impl std::io::Write,
    ) -> std::io::Result<bool> {
        self.begin_evaluation();
        self.session.heap.limits.cancellation = Some(cancellation.shared_flag());
        let result = self.session.eval_to_streams(code, stdout, stderr);
        self.session.heap.limits.cancellation = None;
        result
    }

    /// Evaluate with cancellation and keep the stdout and stderr streams even on error.
    pub fn eval_cancellable(
        &mut self,
        code: &str,
        cancellation: &super::facade::HostCancellationToken,
    ) -> RResult {
        self.session.heap.limits.cancellation = Some(cancellation.shared_flag());
        let result = self.eval(code);
        self.session.heap.limits.cancellation = None;
        result
    }

    /// Whether `code` is a syntactically complete R input — incomplete
    /// means the parser reached end-of-input mid-construct exactly as
    /// GNU's continuation-prompt discipline detects.
    pub fn is_input_complete(&mut self, code: &str) -> Result<bool, String> {
        use crate::value::parser::parse_native_expressions;
        // Parse against the scratch state of the live heap: incomplete
        // input never mutates the environment, and a complete input's
        // parse artifacts collect with the next evaluation exactly as
        // GNU's parser allocations do.
        match parse_native_expressions(code, &mut self.session.heap, &mut self.session.interner) {
            Ok(_) => Ok(true),
            Err(error) => Ok(!error.is_incomplete()),
        }
    }

    /// The user-visible binding names of the global environment — the
    /// completion pool, matching the facade's enumeration.
    pub fn global_binding_names(&self) -> Vec<String> {
        // Sorted as required by the facade contract and GNU's ls() —
        // frame order is insertion order, meaningless to
        // the embedder snapshotting its workspace.
        let mut names: Vec<String> =
            crate::value::env::frame_symbols(&self.session.heap, self.session.global_env)
                .iter()
                .map(|sym| self.session.interner.symbol_name(*sym).to_string())
                .collect();
        names.sort();
        names
    }

    /// Configure the embedder's resource limits — the facade's
    /// contract exactly: eval-depth ceiling (zero for the GNU default,
    /// contemporary R's expressions=5000),
    /// wall-clock execution deadline derived from the millisecond
    /// budget, and the memory caps wired into the heap's admission
    /// control. Zero means unlimited on each measure exactly as the
    /// facade's zero-configures-default contract.
    pub fn set_resource_limits(&mut self, limits: super::values::RResourceLimits) {
        self.max_execution_time_ms = limits.max_execution_time_ms;
        self.session.heap.limits.max_eval_depth = limits.max_eval_depth as usize;
        self.session.heap.limits.eval_deadline = None;
        self.set_memory_cap_bytes(if limits.max_alloc_bytes == 0 {
            None
        } else {
            Some(limits.max_alloc_bytes as usize)
        });
        self.session.heap.limits.node_cap = if limits.max_arena_nodes == 0 {
            None
        } else {
            Some(limits.max_arena_nodes as usize)
        };
    }

    pub(super) fn begin_evaluation(&mut self) {
        self.session.heap.limits.eval_deadline = if self.max_execution_time_ms == 0 {
            None
        } else {
            web_time::Instant::now()
                .checked_add(std::time::Duration::from_millis(self.max_execution_time_ms))
        };
    }

    /// Live heap occupancy for the embedder's memory pressure
    /// instrumentation — node count and payload bytes exactly as the
    /// facade's memory usage surface reports them.
    pub fn heap_live_nodes(&self) -> usize {
        self.session.heap.live_count()
    }

    /// The output byte budget — emission past the cap drops silently
    /// exactly as the facade's output limit contract.
    pub fn set_output_limit(&mut self, max_bytes: Option<usize>) {
        self.session.heap.io.output_byte_cap = max_bytes;
    }

    /// The result export budget — the typed snapshot's measured cost must
    /// fit, else evaluation returns an error per the facade's
    /// admission check.
    pub fn set_result_limit(&mut self, max_bytes: Option<usize>) {
        self.result_limit = max_bytes;
    }

    /// The host memory ceiling in payload bytes — allocation pressure
    /// past the cap unwinds evaluation with a memory-limit error exactly
    /// as the facade's arena cap contract.
    pub fn set_memory_cap_bytes(&mut self, cap: Option<usize>) {
        self.session.heap.set_resident_limit(cap);
    }

    /// Current heap payload bytes — the occupancy measure the cap polls.
    /// The arena occupancy snapshot the facade's arena_stats exposes —
    /// live objects and payload bytes, the two measures embedders
    /// budget against.
    pub fn arena_stats(&self) -> PureArenaStats {
        PureArenaStats {
            active_nodes: self.session.heap.live_count() as u64,
            retained_bytes: self.session.heap.payload_bytes() as u64,
        }
    }

    pub fn runtime_info(&self) -> PureRuntimeInfo {
        PureRuntimeInfo {
            is_active: true,
            library_paths: self.session.heap.packages.lib_paths.clone(),
            temp_dir: self.temp_dir(),
        }
    }

    /// The configured resource ceilings exactly as the facade's
    /// resource_limits reports them — the embedder reads back what it
    /// configured.
    pub fn resource_limits(&self) -> PureResourceLimits {
        PureResourceLimits {
            max_eval_depth: self.session.heap.limits.max_eval_depth as u64,
            max_execution_time_ms: self.max_execution_time_ms,
            max_alloc_bytes: self.session.heap.limits.memory_cap_bytes.map(|v| v as u64),
            max_arena_nodes: self.session.heap.limits.node_cap.map(|v| v as u64),
        }
    }

    /// The node ceiling rides the same cooperative poll as the byte
    /// cap exactly as the facade's arena-node budget.
    pub fn set_node_cap(&mut self, cap: Option<usize>) {
        self.session.heap.limits.node_cap = cap;
    }

    /// The evaluation stack budget in bytes — the measured native-stack
    /// consumption one evaluation may use below its outermost entry
    /// before unwinding with GNU's node-stack error, exactly as GNU's
    /// R_CStackLimit bounds C recursion. None restores the conservative
    /// portable default (safe for 512 KiB embedder threads); embedders
    /// on larger threads raise it for recursion capacity, embedders on
    /// smaller threads lower it for survival margin.
    pub fn set_eval_stack_budget(&mut self, budget: Option<usize>) {
        self.session.heap.limits.eval_stack_budget = budget;
    }

    pub fn payload_bytes(&self) -> usize {
        self.session.heap.payload_bytes()
    }

    /// Construct an integer scalar result without evaluation — the
    /// facade's eval_integer exactly: direct typed construction for host
    /// callers that already hold the value.
    pub fn eval_integer(&mut self, value: i32) -> RResult {
        let typed = RValue::Integer(Some(value));
        RResult {
            value: value as f64,
            typed,
            output: String::new(),
            stdout: String::new(),
            emission_output: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
        }
    }

    /// Construct a real scalar result without evaluation.
    pub fn eval_real(&mut self, value: f64) -> RResult {
        RResult {
            value,
            typed: RValue::Real(Some(value)),
            output: String::new(),
            stdout: String::new(),
            emission_output: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
        }
    }

    /// Construct an integer vector result without evaluation.
    pub fn eval_int_vector(&mut self, values: &[i32]) -> RResult {
        let typed = RValue::IntegerVector(values.iter().map(|v| Some(*v)).collect());
        let scalar = values.first().copied().unwrap_or(0) as f64;
        RResult {
            value: scalar,
            typed,
            output: String::new(),
            stdout: String::new(),
            emission_output: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
        }
    }

    /// Construct a real vector result without evaluation.
    pub fn eval_real_vector(&mut self, values: &[f64]) -> RResult {
        let typed = RValue::RealVector(values.iter().map(|v| Some(*v)).collect());
        let scalar = values.first().copied().unwrap_or(0.0);
        RResult {
            value: scalar,
            typed,
            output: String::new(),
            stdout: String::new(),
            emission_output: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
        }
    }

    /// Set the R-visible interaction mode independently of host permissions.
    pub fn set_interactive(&mut self, interactive: bool) {
        self.session.heap.io.interactive = interactive;
    }

    /// Allow trusted native scripts to launch processes and change the host
    /// working directory. Confined, Android and Wasm sessions always refuse.
    pub fn enable_host_process_capabilities(&mut self) {
        self.session.enable_host_process_capabilities();
    }

    /// Close the session — the pure world's heap is plain owned memory,
    /// so closing is a no-op beyond dropping.
    /// Configure the host runtime paths exactly as the facade's embedded
    /// contexts do — the user library and temp locations derive from the
    /// application directories.
    pub fn configure_runtime_paths(&mut self, paths: super::facade::RuntimePaths) {
        self.session.heap.packages.lib_paths = paths.library_paths();
        self.session.heap.io.temp_dir = Some(paths.temp_dir());
        self.runtime_paths = paths;
    }

    /// Publish argument data without parsing any argument as R source.
    pub fn set_command_args(&mut self, args: Vec<String>) {
        self.session.heap.io.command_args = args;
    }

    /// The user-writable package library location exactly as the facade
    /// computes it.
    pub fn user_library_dir(&self) -> String {
        self.runtime_paths.user_library_dir()
    }

    /// The session temp directory exactly as the facade computes it.
    pub fn temp_dir(&self) -> String {
        self.session
            .heap
            .io
            .temporary_directory()
            .unwrap_or_default()
    }

    /// Library search paths exactly as the facade orders them — user
    /// library first, bundled library last when present.
    pub fn library_paths(&self) -> Vec<String> {
        self.runtime_paths.library_paths()
    }

    /// Restrict host I/O to app-owned files, cache and the optional
    /// read-only package tree. Relative paths start in app_files_dir.
    pub fn configure_android_runtime(&mut self, paths: &super::facade::AndroidRuntimePaths) {
        let mut roots = vec![paths.app_files_dir.clone(), paths.cache_dir.clone()];
        roots.extend(paths.bundled_library_dir.iter().cloned());
        let mut policy = crate::value::path_policy::PathPolicy::new(roots, &paths.app_files_dir);
        policy.read_only_root = paths.bundled_library_dir.clone();
        self.session.heap.io.path_policy = Some(policy);
        self.configure_runtime_paths(paths.clone());
    }
}
