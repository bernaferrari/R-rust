//! Session lifecycle, evaluation, resource limits, runtime paths, and
//! direct result construction.

use crate::value::session::Session;

use super::super::value_snapshot::snapshot_value;
use super::super::values::{RResult, RValue};
use super::types::{PureArenaStats, PureResourceLimits, PureRuntimeInfo, PureSession};

// A host session whose evaluation runs entirely on the new-world heap —
/// no SEXP, no slab allocator, no panic-based control flow.
/// Admission check over the owned snapshot — the facade's cost model
/// exactly: per-element formatting overhead, depth-capped, occurrences
/// counted rather than unique objects since export expands sharing.
fn admit_rvalue(value: &RValue, limit: usize) -> Result<(), String> {
    fn cost_of(value: &RValue) -> (usize, Vec<&RValue>) {
        let (len, children): (usize, Vec<&RValue>) = match value {
            RValue::List(items) => (items.len().max(1), items.iter().collect()),
            RValue::StringVector(items) => (items.len().max(1), Vec::new()),
            RValue::IntegerVector(items) => (items.len().max(1), Vec::new()),
            RValue::RealVector(items) => (items.len().max(1), Vec::new()),
            RValue::LogicalVector(items) => (items.len().max(1), Vec::new()),
            RValue::RawVector(items) => (items.len().max(1), Vec::new()),
            RValue::ComplexVector(items) => (items.len().max(1), Vec::new()),
            RValue::Attributed {
                value: base,
                metadata,
            } => {
                let mut children: Vec<&RValue> =
                    metadata.attributes.iter().map(|attr| &attr.value).collect();
                children.push(base);
                (2, children)
            }
            _ => (1, Vec::new()),
        };
        (len.saturating_mul(64).saturating_add(128), children)
    }
    let mut remaining = limit;
    let mut pending: Vec<(&RValue, usize)> = vec![(value, 0)];
    while let Some((value, depth)) = pending.pop() {
        if depth > 64 {
            return Err("result nesting exceeds export limit (64)".to_string());
        }
        let (cost, children) = cost_of(value);
        remaining = remaining
            .checked_sub(cost)
            .ok_or_else(|| "result exceeds export budget".to_string())?;
        for child in children {
            pending.push((child, depth + 1));
        }
    }
    Ok(())
}

static NEXT_PURE_SESSION_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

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
    }
    output
}

impl PureSession {
    pub fn new() -> Self {
        // std::env::temp_dir panics on wasm32-unknown-unknown; browser
        // sessions sandbox every path through the virtual store anyway.
        #[cfg(target_arch = "wasm32")]
        let host_temp = "/tmp".to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        let host_temp = std::env::temp_dir().to_string_lossy().into_owned();
        let runtime_paths =
            super::facade::RuntimePaths::new(host_temp.clone(), host_temp, None::<String>);
        let mut session = Session::new();
        session.heap.packages.lib_paths = runtime_paths.library_paths();
        PureSession {
            session,
            max_execution_time_ms: 0,
            result_limit: None,
            session_id: NEXT_PURE_SESSION_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            runtime_paths,
        }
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
        let mut session = Self::new();
        let policy = crate::value::path_policy::PathPolicy::new(allowed_roots, virtual_root);
        session
            .session
            .heap
            .packages
            .lib_paths
            .retain(|path| policy.resolve(path).is_ok());
        session.session.heap.io.path_policy = Some(policy);
        session
    }

    /// Parse and evaluate R source into the facade's result contract:
    /// the typed snapshot of the final value, the numeric scalar view,
    /// the separated Rscript streams, and the user-emission transcript.
    pub fn eval(&mut self, code: &str) -> RResult {
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        let typed = match (&full.error, full.value) {
            (Some(message), _) => RValue::Error(message.clone()),
            (None, Some(value)) => {
                let snapshot = snapshot_value(&self.session.heap, &self.session.interner, value);
                // The export budget admits visible results exactly as the
                // facade's admission check — an invisible value (the
                // assignment's own answer, say) crosses as nothing the
                // host inspects, so its size never enters the budget.
                if !full.visible {
                    snapshot
                } else {
                    match self.result_limit {
                        Some(limit) => match admit_rvalue(&snapshot, limit) {
                            Ok(()) => snapshot,
                            Err(message) => RValue::Error(message),
                        },
                        None => snapshot,
                    }
                }
            }
            (None, None) => RValue::Null,
        };
        let value = typed.numeric_scalar_value();
        RResult {
            value,
            typed,
            output: limit_result_output(full.output, self.result_limit),
            stdout: limit_result_output(full.stdout, self.result_limit),
            emission_output: limit_result_output(full.emission_output, self.result_limit),
            stdout_bytes: full.stdout_bytes,
            stderr: full.stderr,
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
    /// final value exactly as `eval_result_cancellable` answers it. The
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
            Err(error) => {
                let text = format!("{error}");
                if text.contains("end of input") {
                    Ok(false)
                } else {
                    // A complete-but-invalid input is complete exactly as
                    // GNU's REPL treats it — the syntax error surfaces at
                    // evaluation, not as a continuation prompt.
                    Ok(true)
                }
            }
        }
    }

    /// The user-visible binding names of the global environment — the
    /// completion pool exactly as the facade's enumeration answers it.
    pub fn global_binding_names(&self) -> Vec<String> {
        // Sorted exactly as the facade contract pins and GNU's ls()
        // answers — frame order is insertion order, meaningless to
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
        self.session.heap.limits.memory_cap_bytes = if limits.max_alloc_bytes == 0 {
            None
        } else {
            Some(limits.max_alloc_bytes as usize)
        };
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
    /// fit, else the evaluation answers an error exactly as the facade's
    /// admission check.
    pub fn set_result_limit(&mut self, max_bytes: Option<usize>) {
        self.result_limit = max_bytes;
    }

    /// The host memory ceiling in payload bytes — allocation pressure
    /// past the cap unwinds evaluation with a memory-limit error exactly
    /// as the facade's arena cap contract.
    pub fn set_memory_cap_bytes(&mut self, cap: Option<usize>) {
        self.session.heap.limits.memory_cap_bytes = cap;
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
            temp_dir: self.runtime_paths.temp_dir(),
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
        self.runtime_paths = paths;
    }

    /// The user-writable package library location exactly as the facade
    /// computes it.
    pub fn user_library_dir(&self) -> String {
        self.runtime_paths.user_library_dir()
    }

    /// The session temp directory exactly as the facade computes it.
    pub fn temp_dir(&self) -> String {
        self.runtime_paths.temp_dir()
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
        self.session.heap.io.temp_dir = Some(paths.temp_dir());
        self.configure_runtime_paths(paths.clone());
    }
}
