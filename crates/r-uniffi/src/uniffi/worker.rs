//! Interpreter worker thread: bounded command queue, callback dispatcher, and
//! worker lifecycle (initialization handshake, bounded shutdown join).

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use r_runtime::embed::CancellationToken;
use r_runtime::value::eval::DEFAULT_EVAL_STACK_BUDGET;

use super::cancellation::map_eval_error;
use super::conversion::{
    AndroidRuntimePaths, DataFramePage, EvalResult, PackageInfo, ProgressUpdate, RValue,
    ResourceLimits, RuntimeInfo, null_eval_result,
};
use super::error::RError;
use super::operation::{OpOutcome, OperationResult, OperationTable, RETAINED_BYTES};
use super::plot::PlotResult;

/// Capacity of the bounded command queue between API callers and the
/// interpreter worker. `try_send` beyond capacity fails with
/// [`RError::QueueFull`] instead of growing memory without bound.
pub(crate) const QUEUE_CAPACITY: usize = 64;

/// `shutdown`/`Drop` join the worker with this bounded wait; if the worker has
/// not exited in time it is detached (a running interpreter thread cannot be
/// aborted safely).
pub(crate) const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Bounded wait for the callback dispatcher thread at shutdown.
const CALLBACK_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

// ---------------------------------------------------------------------------
// Callback interface
// ---------------------------------------------------------------------------

#[uniffi::export(callback_interface)]
/// Ordered operation notifications delivered away from the interpreter
/// thread. `operation_id` is the id returned by `eval_async` or
/// `render_async`; hosts must ignore notifications that do not match their
/// current session and operation identity. Terminal payloads remain
/// recoverable through `take_result`, so callbacks are never the sole owner.
pub trait SessionCallback: Send + Sync + 'static {
    fn on_progress(&self, operation_id: u64, update: ProgressUpdate);
    fn on_output(&self, operation_id: u64, line: String);
    fn on_plot_ready(&self, operation_id: u64, plot: PlotResult);
    fn on_eval_complete(&self, operation_id: u64, result: EvalResult);
    fn on_error(&self, operation_id: u64, error: String);
}

// ---------------------------------------------------------------------------
// Callback dispatcher
// ---------------------------------------------------------------------------

/// Callback delivery policy:
///
/// * Host callbacks are **never invoked on the interpreter thread**. The
///   worker only enqueues small [`SessionEvent`] values; a dedicated
///   dispatcher thread drains the queue and invokes the user callback. A slow
///   or re-entrant callback therefore cannot stall the interpreter or deadlock
///   the worker.
/// * R code has no path that calls back into the host: the callback interface
///   is implemented host-side and only ever fires from the dispatcher thread.
///   Re-entrant callbacks from R code are unsupported by construction, not by
///   runtime checks.
/// * Delivery is ordered (single queue, single dispatcher thread) and
///   asynchronous: events may arrive shortly after the corresponding request
///   already returned. At capacity, notifications are dropped rather than
///   blocking a reentrant callback. Hosts can poll and take retained results.
#[derive(Clone)]
pub(crate) struct CallbackDispatcher {
    inner: Arc<DispatcherInner>,
}

struct DispatcherInner {
    callback: Arc<Mutex<Option<Arc<dyn SessionCallback>>>>,
    tx: Mutex<Option<SyncSender<(SessionEvent, EventReservation)>>>,
    queued_bytes: Arc<AtomicUsize>,
    exited: Mutex<Option<Receiver<()>>>,
    join: Mutex<Option<JoinHandle<()>>>,
}
/// A permit stays charged through callback delivery, including unwind or
/// channel teardown. Only the byte total is shared with the producer.
struct EventReservation {
    total: Arc<AtomicUsize>,
    bytes: usize,
}

impl EventReservation {
    fn reserve(total: &Arc<AtomicUsize>, bytes: usize) -> Option<Self> {
        total
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|n| *n <= RETAINED_BYTES)
            })
            .ok()?;
        Some(Self {
            total: Arc::clone(total),
            bytes,
        })
    }
}

impl Drop for EventReservation {
    fn drop(&mut self) {
        self.total.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

#[test]
fn callback_budget_releases_on_drop() {
    let bytes = Arc::new(AtomicUsize::new(0));
    let permit = EventReservation::reserve(&bytes, RETAINED_BYTES).unwrap();
    assert!(EventReservation::reserve(&bytes, 1).is_none());
    drop(permit);
    assert!(EventReservation::reserve(&bytes, 1).is_some());
}

pub(crate) enum SessionEvent {
    Progress(u64, ProgressUpdate),
    Completed(u64, Arc<OperationResult>),
    Error(u64, String),
}

impl SessionEvent {
    fn deliver(self, callback: &dyn SessionCallback) {
        match self {
            SessionEvent::Progress(operation_id, update) => {
                callback.on_progress(operation_id, update)
            }
            SessionEvent::Completed(id, result) => match Arc::unwrap_or_clone(result) {
                OperationResult::Eval { result } => {
                    for line in result.output.lines() {
                        callback.on_output(id, line.to_owned());
                    }
                    callback.on_eval_complete(id, result);
                }
                OperationResult::Render { result } => callback.on_plot_ready(id, result),
            },
            SessionEvent::Error(operation_id, message) => callback.on_error(operation_id, message),
        }
    }
}

impl CallbackDispatcher {
    pub(crate) fn new() -> Self {
        let callback: Arc<Mutex<Option<Arc<dyn SessionCallback>>>> = Arc::default();
        let (tx, rx) =
            std::sync::mpsc::sync_channel::<(SessionEvent, EventReservation)>(QUEUE_CAPACITY);
        let (exited_tx, exited_rx) = channel::<()>();
        let thread_callback = Arc::clone(&callback);
        let join = std::thread::spawn(move || {
            for (event, _reservation) in rx {
                let callback = thread_callback
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(callback) = callback.as_deref() {
                    event.deliver(callback);
                }
            }
            let _ = exited_tx.send(());
        });
        Self {
            inner: Arc::new(DispatcherInner {
                callback,
                tx: Mutex::new(Some(tx)),
                queued_bytes: Arc::default(),
                exited: Mutex::new(Some(exited_rx)),
                join: Mutex::new(Some(join)),
            }),
        }
    }

    pub(crate) fn set_callback(&self, callback: Box<dyn SessionCallback>) {
        *self
            .inner
            .callback
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::from(callback));
    }

    /// Enqueue an event for asynchronous delivery; never blocks the caller.
    pub(crate) fn dispatch(&self, event: SessionEvent) {
        if self
            .inner
            .callback
            .try_lock()
            .is_ok_and(|callback| callback.is_none())
        {
            return;
        }
        let tx = self.inner.tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = tx.as_ref() {
            let bytes = match &event {
                SessionEvent::Error(_, message) => message.capacity(),
                SessionEvent::Completed(_, result) => result.retained_bytes(),
                SessionEvent::Progress(_, update) => update.message.capacity(),
            };
            if let Some(permit) = EventReservation::reserve(&self.inner.queued_bytes, bytes) {
                let _ = tx.try_send((event, permit));
            }
        }
    }

    /// Stop the dispatcher: drop the queue, wait up to
    /// [`CALLBACK_JOIN_TIMEOUT`] for the thread to finish any in-flight user
    /// callback, then join (or detach if a user callback is wedged).
    pub(crate) fn shutdown(&self) {
        *self.inner.tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let exited = self
            .inner
            .exited
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let join = self
            .inner
            .join
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(join) = join else {
            return;
        };
        let signaled = match exited.map(|exited| exited.recv_timeout(CALLBACK_JOIN_TIMEOUT)) {
            Some(Ok(())) | Some(Err(RecvTimeoutError::Disconnected)) | None => true,
            Some(Err(RecvTimeoutError::Timeout)) => false,
        };
        if signaled {
            let _ = join.join();
        } else {
            // Detach: a wedged user callback must not block teardown forever.
            drop(join);
        }
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// Per-operation handle: registry id plus this operation's private
/// cancellation token.
pub(crate) struct OpHandle {
    pub id: u64,
    pub token: CancellationToken,
}

/// Reply channel of a synchronous request; async operations carry `None` and
/// are observed via `operation_status` / `take_result` / callbacks instead.
pub(crate) type Reply<T> = Option<Sender<Result<T, RError>>>;

pub(crate) enum OpKind {
    ConfigurePaths {
        paths: AndroidRuntimePaths,
        reply: Reply<()>,
    },
    RuntimeInfo {
        reply: Reply<RuntimeInfo>,
    },
    ResourceLimits {
        reply: Reply<ResourceLimits>,
    },
    SetResourceLimits {
        limits: ResourceLimits,
        reply: Reply<()>,
    },
    PackageAvailable {
        package: String,
        reply: Reply<bool>,
    },
    PackagePath {
        package: String,
        reply: Reply<Option<String>>,
    },
    PackageInfo {
        package: String,
        reply: Reply<Option<PackageInfo>>,
    },
    InstalledPackages {
        reply: Reply<Vec<PackageInfo>>,
    },
    LoadPackage {
        package: String,
        reply: Reply<()>,
    },
    Eval {
        code: String,
        canvas: Option<(u32, u32)>,
        reply: Reply<EvalResult>,
    },
    DataFramePage {
        name: String,
        offset: u64,
        limit: u64,
        reply: Reply<DataFramePage>,
    },
    Render {
        code: String,
        width: u32,
        height: u32,
        reply: Reply<PlotResult>,
    },
}

pub(crate) enum SessionCommand {
    Op { op: OpHandle, kind: OpKind },
    Shutdown,
}

// ---------------------------------------------------------------------------
// Worker thread
// ---------------------------------------------------------------------------

/// Factory for the worker's interpreter session; injectable for tests.
pub(crate) type WorkerInit =
    Box<dyn FnOnce() -> Result<r_runtime::embed::PureSession, String> + Send>;

pub(crate) fn default_init() -> WorkerInit {
    Box::new(|| {
        // App-private roots are granted later by ConfigurePaths. Until
        // then no absolute path or relative working directory is shared.
        let mut session = r_runtime::embed::PureSession::try_new_with_path_policy(Vec::new(), "")
            .map_err(|error| error.to_string())?;
        // Android cannot measure pthread bounds. Publishing the budget of
        // our own worker lets deparse use the same limit as evaluation.
        session.set_eval_stack_budget(Some(DEFAULT_EVAL_STACK_BUDGET));
        session.set_resource_limits(r_runtime::embed::RResourceLimits {
            max_eval_depth: 1000,
            max_execution_time_ms: 15_000,
            max_alloc_bytes: 64 * 1024 * 1024,
            max_arena_nodes: 500_000,
        });
        session.set_output_limit(Some(1024 * 1024));
        session.set_result_limit(Some(1024 * 1024));
        Ok(session)
    })
}

pub(crate) struct WorkerConfig {
    pub commands: Receiver<SessionCommand>,
    pub ready: Sender<Result<(), String>>,
    pub exited: Sender<()>,
    pub table: Arc<Mutex<OperationTable>>,
    pub dispatcher: CallbackDispatcher,
    pub init: WorkerInit,
}

/// Spawn the interpreter worker and return its retained handle.
///
/// `commands` is the bounded queue's sender (kept by [`WorkerHandle`]);
/// `exited_rx` is the receiver of the worker's exit signal.
pub(crate) fn spawn_worker(
    commands: SyncSender<SessionCommand>,
    exited_rx: Receiver<()>,
    config: WorkerConfig,
) -> Result<WorkerHandle, RError> {
    // Reserve the usual 2 MiB thread stack for initialization, FFI and
    // result handling in addition to the interpreter's guarded frames.
    let join = std::thread::Builder::new()
        .name("r-interpreter".into())
        .stack_size(DEFAULT_EVAL_STACK_BUDGET + 2 * 1024 * 1024)
        .spawn(move || run_worker(config))
        .map_err(|error| RError::InitFailed(format!("cannot start interpreter worker: {error}")))?;
    Ok(WorkerHandle::new(commands, exited_rx, join))
}

fn run_worker(config: WorkerConfig) {
    let WorkerConfig {
        commands: rx,
        ready,
        exited,
        table,
        dispatcher,
        init,
    } = config;

    // Initialization handshake: build the interpreter session on this
    // thread and report the outcome exactly once.
    let initialized = catch_unwind(AssertUnwindSafe(init));
    let mut session = match initialized {
        Ok(Ok(session)) => {
            let _ = ready.send(Ok(()));
            session
        }
        Ok(Err(err)) => {
            let _ = ready.send(Err(err.to_string()));
            return;
        }
        Err(payload) => {
            let _ = ready.send(Err(panic_message(&payload)));
            return;
        }
    };

    while let Ok(command) = rx.recv() {
        match command {
            SessionCommand::Op { op, kind } => {
                let op_id = op.id;
                let executed = run_guarded(|| {
                    execute_operation(&mut session, op, kind, &table, &dispatcher);
                    Ok(())
                });
                // execute_operation is panic-free by construction; this is
                // the belt-and-braces record if that ever changes.
                if let Err(err) = executed {
                    lock(&table).complete(op_id, OpOutcome::Failed(err.to_string()));
                    dispatcher.dispatch(SessionEvent::Error(op_id, err.to_string()));
                }
            }
            SessionCommand::Shutdown => {
                session.close();
                break;
            }
        }
    }
    let _ = exited.send(());
}

/// Execute one operation: mark it running, run the interpreter call under a
/// panic guard, record the terminal outcome, deliver callbacks through the
/// dispatcher, and reply to a synchronous caller.
fn execute_operation(
    session: &mut r_runtime::embed::PureSession,
    op: OpHandle,
    kind: OpKind,
    table: &Arc<Mutex<OperationTable>>,
    dispatcher: &CallbackDispatcher,
) {
    lock(table).mark_running(op.id);

    match kind {
        OpKind::ConfigurePaths { paths, reply } => {
            let result = run_guarded(|| {
                let embed_paths = r_runtime::embed::AndroidRuntimePaths::new(
                    paths.app_files_dir,
                    paths.cache_dir,
                    paths.bundled_library_dir,
                );
                for root in [
                    Some(&embed_paths.app_files_dir),
                    Some(&embed_paths.cache_dir),
                    embed_paths.bundled_library_dir.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    let path = std::path::Path::new(root);
                    if !path.is_absolute()
                        || path.parent().is_none()
                        || path
                            .components()
                            .any(|c| c == std::path::Component::ParentDir)
                    {
                        return Err(RError::InvalidInput(
                            "expected an absolute app-private directory".into(),
                        ));
                    }
                }
                for (base, dir) in [
                    (&embed_paths.cache_dir, embed_paths.temp_dir()),
                    (&embed_paths.app_files_dir, embed_paths.user_library_dir()),
                ] {
                    let root = std::path::Path::new(base);
                    let path = std::path::Path::new(&dir);
                    if path
                        .ancestors()
                        .take_while(|p| *p != root)
                        .any(|p| p.is_symlink())
                        || embed_paths
                            .bundled_library_dir
                            .as_ref()
                            .is_some_and(|bundle| path.starts_with(bundle))
                    {
                        return Err(RError::InvalidInput("invalid app storage directory".into()));
                    }
                    std::fs::create_dir_all(dir)
                        .map_err(|error| RError::InvalidInput(error.to_string()))?;
                }
                session.configure_android_runtime(&embed_paths);
                Ok(())
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::RuntimeInfo { reply } => {
            let result = run_guarded(|| {
                let info = session.runtime_info();
                Ok(RuntimeInfo {
                    is_active: info.is_active,
                    library_paths: info.library_paths,
                    temp_dir: info.temp_dir,
                })
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::ResourceLimits { reply } => {
            let result = run_guarded(|| {
                let limits = session.resource_limits();
                Ok(ResourceLimits {
                    max_eval_depth: limits.max_eval_depth,
                    max_execution_time_ms: limits.max_execution_time_ms,
                    max_alloc_bytes: limits.max_alloc_bytes.unwrap_or(0),
                    max_arena_nodes: limits.max_arena_nodes.unwrap_or(0),
                })
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::SetResourceLimits { limits, reply } => {
            let result = run_guarded(|| {
                session.set_resource_limits(limits.into());
                Ok(())
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::PackageAvailable { package, reply } => {
            let result = run_guarded(|| Ok(session.package_available(&package)));
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::PackagePath { package, reply } => {
            let result = run_guarded(|| Ok(session.package_path(&package)));
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::PackageInfo { package, reply } => {
            let result = run_guarded(|| Ok(session.package_info(&package).map(PackageInfo::from)));
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::InstalledPackages { reply } => {
            let result = run_guarded(|| {
                Ok(session
                    .installed_packages()
                    .into_iter()
                    .map(PackageInfo::from)
                    .collect())
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::LoadPackage { package, reply } => {
            let result = run_guarded(|| {
                session
                    .load_package(&package)
                    .map_err(|err| RError::EvalError(err.to_string()))
            });
            settle(op, result, table, dispatcher, reply, null_eval_result(""));
        }
        OpKind::Eval {
            code,
            canvas,
            reply,
        } => {
            dispatcher.dispatch(SessionEvent::Progress(
                op.id,
                ProgressUpdate {
                    progress: 0.0,
                    message: "Evaluating...".to_string(),
                },
            ));
            let result = run_guarded(|| {
                let evaluated = match canvas {
                    Some((width, height)) => session
                        .eval_with_plot_cancellable(&code, width, height, &op.token)
                        .map(|(output, png)| {
                            (
                                output,
                                png.map(|png_bytes| PlotResult {
                                    width,
                                    height,
                                    png_bytes,
                                }),
                            )
                        }),
                    None => session
                        .eval_result_cancellable(&code, &op.token)
                        .map(|output| (output, None)),
                };
                evaluated
                    .map(|(output, plot)| {
                        let mut text = output.output;
                        if text.ends_with('\n') {
                            text.pop();
                        }
                        EvalResult {
                            plot,
                            output: text,
                            value: RValue::from(output.value),
                        }
                    })
                    .map_err(map_eval_error)
            });
            match result {
                Ok(eval_result) => {
                    let payload = Arc::new(OperationResult::Eval {
                        result: eval_result,
                    });
                    if reply.is_none() && payload.retained_bytes() > RETAINED_BYTES {
                        settle_error(
                            op,
                            RError::InvalidInput(
                                "asynchronous result exceeds retention limit".into(),
                            ),
                            table,
                            dispatcher,
                            reply,
                        );
                        return;
                    }
                    // Publish before the terminal callback so a reentrant host can take it.
                    lock(table).complete(op.id, OpOutcome::Succeeded(Arc::clone(&payload)));
                    dispatcher.dispatch(SessionEvent::Progress(
                        op.id,
                        ProgressUpdate {
                            progress: 1.0,
                            message: "Complete".into(),
                        },
                    ));
                    dispatcher.dispatch(SessionEvent::Completed(op.id, Arc::clone(&payload)));
                    if let Some(reply) = reply
                        && let OperationResult::Eval { result } = Arc::unwrap_or_clone(payload)
                    {
                        let _ = reply.send(Ok(result));
                    }
                }
                Err(err) => settle_error(op, err, table, dispatcher, reply),
            }
        }
        OpKind::DataFramePage {
            name,
            offset,
            limit,
            reply,
        } => {
            let result = run_guarded(|| {
                let name = quote_r_string(&name);
                let count = session
                    .eval_result_cancellable(
                        &format!("nrow(get({name}, envir = .GlobalEnv))"),
                        &op.token,
                    )
                    .map_err(map_table_eval_error)?;
                let total_rows = nonnegative_integer(&count.value).ok_or_else(|| {
                    RError::InvalidInput("object is not a rectangular table".to_string())
                })?;
                let end = offset.saturating_add(limit).min(total_rows);
                let slice = if offset >= total_rows {
                    format!("get({name}, envir = .GlobalEnv)[FALSE, , drop = FALSE]")
                } else {
                    format!(
                        "get({name}, envir = .GlobalEnv)[seq.int({}, {}), , drop = FALSE]",
                        offset + 1,
                        end,
                    )
                };
                // Only the typed slice crosses the boundary. Auto-printing also runs
                // user-defined print methods and can fail on an otherwise valid table.
                let page = session
                    .eval_result_cancellable(&format!("base::invisible({slice})"), &op.token)
                    .map_err(map_table_eval_error)?;
                Ok(DataFramePage {
                    value: RValue::from(page.value),
                    total_rows,
                    offset,
                })
            });
            match result {
                Ok(page) => {
                    lock(table).complete(
                        op.id,
                        OpOutcome::Succeeded(
                            OperationResult::Eval {
                                result: null_eval_result(""),
                            }
                            .into(),
                        ),
                    );
                    fire_reply(reply, Ok(page));
                }
                Err(err) => settle_error(op, err, table, dispatcher, reply),
            }
        }
        OpKind::Render {
            code,
            width,
            height,
            reply,
        } => {
            dispatcher.dispatch(SessionEvent::Progress(
                op.id,
                ProgressUpdate {
                    progress: 0.0,
                    message: "Rendering...".to_string(),
                },
            ));
            // Rendering has no mid-flight cancellation hook: honor a token
            // that is already cancelled, otherwise run to completion.
            let result = if op.token.is_cancelled() {
                Err(RError::Cancelled)
            } else {
                run_guarded(|| {
                    session
                        .render_with_dimensions(&code, width, height)
                        .map(|png_bytes| PlotResult {
                            width,
                            height,
                            png_bytes,
                        })
                        .map_err(|err| RError::RenderError(err.to_string()))
                })
            };
            // Rendering cannot currently be interrupted mid-device call, but
            // a cancellation requested while it was running still wins at
            // the operation seam: discard the late plot instead of reporting
            // a cancelled operation as successful.
            let result = if op.token.is_cancelled() {
                Err(RError::Cancelled)
            } else {
                result
            };
            match result {
                Ok(plot) => {
                    let payload = Arc::new(OperationResult::Render { result: plot });
                    if reply.is_none() && payload.retained_bytes() > RETAINED_BYTES {
                        settle_error(
                            op,
                            RError::InvalidInput(
                                "asynchronous result exceeds retention limit".into(),
                            ),
                            table,
                            dispatcher,
                            reply,
                        );
                        return;
                    }
                    // Publish before the terminal callback so a reentrant host can take it.
                    lock(table).complete(op.id, OpOutcome::Succeeded(Arc::clone(&payload)));
                    dispatcher.dispatch(SessionEvent::Progress(
                        op.id,
                        ProgressUpdate {
                            progress: 1.0,
                            message: "Complete".into(),
                        },
                    ));
                    dispatcher.dispatch(SessionEvent::Completed(op.id, Arc::clone(&payload)));
                    if let Some(reply) = reply
                        && let OperationResult::Render { result } = Arc::unwrap_or_clone(payload)
                    {
                        let _ = reply.send(Ok(result));
                    }
                }
                Err(err) => settle_error(op, err, table, dispatcher, reply),
            }
        }
    }
}

fn quote_r_string(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('\"', "\\\"")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    )
}

fn map_table_eval_error(error: r_runtime::embed::RSessionError) -> RError {
    match map_eval_error(error) {
        RError::Cancelled => RError::Cancelled,
        _ => RError::InvalidInput("object is not a rectangular table".to_string()),
    }
}

fn nonnegative_integer(value: &r_runtime::embed::RValue) -> Option<u64> {
    match value {
        r_runtime::embed::RValue::Integer(Some(value)) if *value >= 0 => Some(*value as u64),
        r_runtime::embed::RValue::Real(Some(value))
            if value.is_finite() && *value >= 0.0 && value.fract() == 0.0 =>
        {
            Some(*value as u64)
        }
        r_runtime::embed::RValue::Attributed { value, .. } => nonnegative_integer(value),
        _ => None,
    }
}

/// Record the outcome and reply for commands without dedicated callbacks.
fn settle<T>(
    op: OpHandle,
    result: Result<T, RError>,
    table: &Arc<Mutex<OperationTable>>,
    dispatcher: &CallbackDispatcher,
    reply: Reply<T>,
    success_payload: EvalResult,
) {
    match result {
        Ok(value) => {
            lock(table).complete(
                op.id,
                OpOutcome::Succeeded(
                    OperationResult::Eval {
                        result: success_payload,
                    }
                    .into(),
                ),
            );
            fire_reply(reply, Ok(value));
        }
        Err(err) => settle_error(op, err, table, dispatcher, reply),
    }
}

fn settle_error<T>(
    op: OpHandle,
    err: RError,
    table: &Arc<Mutex<OperationTable>>,
    dispatcher: &CallbackDispatcher,
    reply: Reply<T>,
) {
    lock(table).complete(op.id, failed_outcome(&err));
    dispatcher.dispatch(SessionEvent::Error(op.id, err.to_string()));
    fire_reply(reply, Err(err));
}

fn failed_outcome(err: &RError) -> OpOutcome {
    match err {
        RError::Cancelled => OpOutcome::Cancelled,
        other => OpOutcome::Failed(other.to_string()),
    }
}

fn fire_reply<T>(reply: Reply<T>, result: Result<T, RError>) {
    if let Some(reply) = reply {
        let _ = reply.send(result);
    }
}

fn run_guarded<T>(execute: impl FnOnce() -> Result<T, RError>) -> Result<T, RError> {
    catch_unwind(AssertUnwindSafe(execute))
        .unwrap_or_else(|payload| Err(RError::InternalError(panic_message(&payload))))
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_else(|| "interpreter worker panicked".to_string())
}

/// Lock a mutex, recovering from poisoning: the guarded data is a state
/// machine with no cross-field invariants, so a panicked holder must not
/// deadlock the session forever.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// Worker handle
// ---------------------------------------------------------------------------

/// Retained handle for the interpreter worker: the bounded command sender,
/// the exit signal receiver, and the join handle.
pub(crate) struct WorkerHandle {
    commands: Option<SyncSender<SessionCommand>>,
    exited: Mutex<Receiver<()>>,
    join: Option<JoinHandle<()>>,
    detached: bool,
}

impl WorkerHandle {
    pub(crate) fn new(
        commands: SyncSender<SessionCommand>,
        exited: Receiver<()>,
        join: JoinHandle<()>,
    ) -> Self {
        Self {
            commands: Some(commands),
            exited: Mutex::new(exited),
            join: Some(join),
            detached: false,
        }
    }
    /// Enqueue without ever blocking; a full queue surfaces as
    /// [`RError::QueueFull`] at the caller.
    #[allow(clippy::result_large_err)] // returns std::sync::mpsc::TrySendError directly to preserve the failed command
    pub(crate) fn try_send(
        &self,
        command: SessionCommand,
    ) -> Result<(), TrySendError<SessionCommand>> {
        match &self.commands {
            Some(commands) => commands.try_send(command),
            None => Err(TrySendError::Disconnected(command)),
        }
    }

    /// Send `Shutdown`, wait [`SHUTDOWN_JOIN_TIMEOUT`] for exit, then join.
    /// If the worker is wedged (e.g. inside a non-cancellable render), detach
    /// instead of blocking the caller forever.
    pub(crate) fn shutdown(&mut self) {
        if let Some(commands) = self.commands.take() {
            // A full queue cannot accept Shutdown; dropping `commands` closes
            // the queue and the worker exits after draining the pending
            // operations (whose tokens the caller cancelled first).
            let _ = commands.try_send(SessionCommand::Shutdown);
        }
        self.join_bounded(SHUTDOWN_JOIN_TIMEOUT);
    }

    /// Release a worker whose initialization never completed: close the
    /// command queue and detach. The thread exits on its own once `init`
    /// returns; a hung init cannot be aborted safely.
    pub(crate) fn detach(mut self) {
        drop(self.commands.take());
        // Drop the exit receiver so the worker's exit signal is not left
        // pending on a channel nobody reads.
        let exited = self.exited.get_mut().unwrap_or_else(|e| e.into_inner());
        *exited = channel::<()>().1;
        drop(self.join.take());
        self.detached = true;
    }

    fn join_bounded(&mut self, timeout: Duration) -> bool {
        let signaled = {
            let exited = self.exited.lock().unwrap_or_else(|e| e.into_inner());
            match exited.recv_timeout(timeout) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
                Err(RecvTimeoutError::Timeout) => false,
            }
        };
        if signaled {
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        } else {
            // Detach: a running thread cannot be aborted; leave it alone.
            drop(self.join.take());
        }
        signaled
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        if self.detached {
            return;
        }
        self.commands = None; // close the queue so the worker can exit
        self.join_bounded(SHUTDOWN_JOIN_TIMEOUT);
    }
}
