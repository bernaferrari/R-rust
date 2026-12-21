//! `wasm-bindgen` session boundary over [`r_runtime::embed::PureSession`] (M2).
//!
//! This crate is the browser/Node entry point to the R interpreter:
//! [`WasmRSession`] exposes `eval` (display output), `is_input_complete`
//! (continuation-prompt probe), `global_binding_names` (owned snapshot), and
//! `close`. No UniFFI, no async runtime, and no raw `SEXP` crosses the
//! boundary — every value is an owned Rust/JS string.
//!
//! Console wiring: output capture is session-owned inside `r-runtime` (the same
//! channel the native oracle test uses), so `eval` returns exactly the text a
//! native embed sees; no JS console callbacks are required.
//!
//! Native `cargo check -p r-wasm` type-checks the same session code through a
//! cfg-gated non-bindgen shim (`JsError` stand-in), since `wasm-bindgen` is a
//! wasm32-only dependency here.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;
#[cfg(all(target_arch = "wasm32", feature = "vello-gpu"))]
use web_sys::HtmlCanvasElement;

#[cfg(not(target_arch = "wasm32"))]
mod native_shim {
    //! Stand-in for `wasm_bindgen::JsError` so the crate type-checks on
    //! native targets (see the crate docs).

    #[derive(Debug, Clone)]
    pub struct JsError(pub String);

    impl std::fmt::Display for JsError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    impl std::error::Error for JsError {}

    impl JsError {
        pub fn new(message: &str) -> Self {
            JsError(message.into())
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
use native_shim::JsError;

/// A wasm-boundary R session.
///
/// Thin wrapper around [`r_runtime::embed::PureSession`]; one instance owns one isolated
/// interpreter (arena, environments, RNG, output capture). Create it on the
/// JS side with `new WasmRSession()`.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WasmRSession {
    // Every access is exclusive: JavaScript's run-to-completion model means
    // one request finishes before another can enter.
    inner: Option<r_runtime::embed::PureSession>,
}

/// Owned result from one interactive evaluation.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WasmInteractiveOutput {
    output: String,
    png: Option<Vec<u8>>,
    error: Option<String>,
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WasmInteractiveOutput {
    pub fn output(&self) -> String {
        self.output.clone()
    }
    pub fn has_png(&self) -> bool {
        self.png.is_some()
    }
    /// Return PNG bytes, or an empty byte array when this evaluation drew no plot.
    pub fn png(&self) -> Vec<u8> {
        self.png.clone().unwrap_or_default()
    }
    pub fn has_error(&self) -> bool {
        self.error.is_some()
    }
    pub fn error(&self) -> String {
        self.error.clone().unwrap_or_default()
    }
}

const WASM_OUTPUT_LIMIT_BYTES: usize = 1024 * 1024;

fn validate_upload_path(path: &str) -> Result<(), JsError> {
    if path.len() > r_runtime::embed::MAX_BROWSER_FILE_PATH_BYTES
        || path.contains(['\\', ':'])
        || path.bytes().any(|byte| byte < 0x20)
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(JsError::new(
            "browser file paths must be non-empty relative paths",
        ));
    }
    Ok(())
}

/// Keep earlier output on a failed evaluation without duplicating the
/// diagnostic already rendered into the combined transcript. Always leave
/// room for the failure reason when the console capture is full.
fn evaluation_failure(mut output: String, message: &str) -> String {
    let limit = WASM_OUTPUT_LIMIT_BYTES.saturating_sub(message.len().saturating_add(8));
    if output.len() > limit {
        let mut end = limit;
        while !output.is_char_boundary(end) {
            end -= 1;
        }
        output.truncate(end);
    }
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    output.push_str("Error: ");
    output.push_str(message);
    output
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WasmRSession {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_file(&mut self, path: String, bytes: Vec<u8>) -> Result<(), JsError> {
        self.with_session(|s| {
            validate_upload_path(&path)?;
            s.try_import_file(&path, bytes)
                .map_err(|error| JsError::new(&error))
        })
    }

    /// Borrow the incoming JS objects and check their sizes before copying
    /// either into the linear heap.
    #[cfg(target_arch = "wasm32")]
    pub fn import_file(
        &mut self,
        path: &js_sys::JsString,
        bytes: &js_sys::Uint8Array,
    ) -> Result<(), JsError> {
        self.with_session(|session| {
            let length = bytes.length();
            let limit = r_runtime::embed::MAX_BROWSER_FILE_BYTES;
            if length as usize > limit {
                return Err(JsError::new(&format!(
                    "browser file exceeds {limit} byte limit"
                )));
            }
            if path.length() as usize > r_runtime::embed::MAX_BROWSER_FILE_PATH_BYTES {
                return Err(JsError::new(
                    "browser file paths must be non-empty relative paths",
                ));
            }
            let path = path
                .as_string()
                .ok_or_else(|| JsError::new("browser file path must be a string"))?;
            validate_upload_path(&path)?;
            // A view with an explicit length keeps this copy bounded if the
            // source view tracks the length of a growable shared buffer.
            let view = js_sys::Uint8Array::new_with_byte_offset_and_length(
                &bytes.buffer(),
                bytes.byte_offset(),
                length,
            );
            let mut data = Vec::new();
            data.try_reserve_exact(length as usize)
                .map_err(|_| JsError::new("could not allocate browser file upload"))?;
            data.resize(length as usize, 0);
            view.copy_to(&mut data);
            session
                .try_import_file(&path, data)
                .map_err(|error| JsError::new(&error))
        })
    }
    pub fn export_file(&mut self, path: String) -> Result<Vec<u8>, JsError> {
        self.with_session(|s| {
            s.export_file(&path)
                .map_err(|e| JsError::new(&e.to_string()))
        })
    }
    pub fn list_files(&mut self) -> Result<Vec<String>, JsError> {
        self.with_session(|s| Ok(s.list_files()))
    }
    pub fn remove_file(&mut self, path: String) -> Result<(), JsError> {
        self.with_session(|s| {
            if s.remove_file(&path) {
                Ok(())
            } else {
                Err(JsError::new("browser file not found"))
            }
        })
    }
    /// Create a session.
    ///
    /// Throws a `JsError` when interpreter initialization fails.
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Result<Self, JsError> {
        // The browser facade must not discover installed host R libraries on
        // native test hosts. Use the same real portable initialization profile
        // on every target before applying the browser's resource budget.
        // Temporary files belong to the bounded virtual file store, whose
        // keys are relative paths on every browser-facade target.
        let mut inner = r_runtime::embed::PureSession::try_new_with_path_policy(Vec::new(), "tmp")
            .map_err(|error| JsError::new(&error.to_string()))?;
        inner.enable_browser_files();
        inner.set_output_limit(Some(WASM_OUTPUT_LIMIT_BYTES));
        inner.set_result_limit(Some(WASM_OUTPUT_LIMIT_BYTES));
        inner.set_resource_limits(r_runtime::embed::RResourceLimits {
            max_eval_depth: 1000,
            max_execution_time_ms: 15_000,
            max_alloc_bytes: 64 * 1024 * 1024,
            max_arena_nodes: 500_000,
        });
        // Wasm's linear-memory stack excludes engine call frames. In V8
        // recursive calls can exhaust the engine stack before the native
        // default budget triggers. Bound measured descent independently
        // of the host depth limit, reserving room to unwind into tryCatch.
        #[cfg(target_arch = "wasm32")]
        inner.set_eval_stack_budget(Some(r_runtime::value::eval::EVAL_STACK_RESERVE + 96 * 1024));
        Ok(WasmRSession { inner: Some(inner) })
    }

    /// Evaluate R code and return its display output.
    ///
    /// The string is the same text a native embed sees (printed output, then
    /// the auto-printed value of the final visible expression). A failed
    /// evaluation returns the rendered error text as the string.
    pub fn eval(&mut self, code: &str) -> String {
        self.with_session(|session| {
            let result = session.eval(code);
            Ok(match result.typed {
                r_runtime::embed::RValue::Error(message) => {
                    evaluation_failure(result.emission_output, &message)
                }
                _ => result.output,
            })
        })
        .unwrap_or_else(|_| "Error: session closed after an unexpected failure".to_owned())
    }

    /// Evaluate, rejecting the JavaScript promise when R reports an error.
    /// The checked boundary returns user emissions in chronological order —
    /// stdout plus uncaptured message() output exactly as the portable public
    /// contracts arrange — while deferred warnings remain stderr diagnostics
    /// rather than contaminating machine-compared output.
    pub fn eval_checked(&mut self, code: &str) -> Result<String, JsError> {
        self.with_session(|session| {
            let result = session.eval(code);
            match result.typed {
                r_runtime::embed::RValue::Error(message) => Err(JsError::new(&evaluation_failure(
                    result.emission_output,
                    &message,
                ))),
                _ => Ok(result.emission_output),
            }
        })
    }

    /// Return an owned scalar character value without parsing console output.
    pub fn eval_string(&mut self, code: &str) -> Result<String, JsError> {
        let result = self.with_session(|session| {
            session
                .eval_result(code)
                .map_err(|e| JsError::new(&e.to_string()))
        })?;
        match result.value {
            r_runtime::embed::RValue::StringVector(mut values) if values.len() == 1 => values
                .pop()
                .flatten()
                .ok_or_else(|| JsError::new("Expected a non-NA character scalar")),
            _ => Err(JsError::new("Expected a character scalar")),
        }
    }

    /// Render ordinary R evaluation into an owned PNG.
    pub fn render_png(&mut self, code: &str, width: u32, height: u32) -> Result<Vec<u8>, JsError> {
        self.with_session(|session| {
            session
                .render_with_dimensions(code, width, height)
                .map_err(|e| JsError::new(&e.to_string()))
        })
    }

    /// Evaluate once and return both console output and an optional PNG.
    /// A PNG is present only when the evaluator issued drawing operations.
    pub fn eval_interactive(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
    ) -> Result<WasmInteractiveOutput, JsError> {
        self.with_session(
            |session| match session.eval_interactive(code, width, height) {
                Ok(result) => Ok(WasmInteractiveOutput {
                    output: result.output,
                    png: result.png,
                    error: None,
                }),
                Err(r_runtime::embed::RSessionError::EvalErrorWithOutput {
                    message,
                    output,
                    png,
                }) => Ok(WasmInteractiveOutput {
                    output,
                    png,
                    error: Some(message),
                }),
                Err(error) => Err(JsError::new(&error.to_string())),
            },
        )
    }

    /// Capture an owned graphics scene synchronously before any GPU work.
    /// The returned scene contains no interpreter references. JavaScript may
    /// continue evaluating or close this session while the GPU renders it.
    #[cfg(feature = "vello-gpu")]
    pub fn record_scene(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
    ) -> Result<WasmPlotScene, JsError> {
        self.with_session(|session| {
            session
                .record_scene(code, width, height)
                .map(|inner| WasmPlotScene { inner })
                .map_err(|error| JsError::new(&error.to_string()))
        })
    }

    /// Report whether `code` is syntactically complete R input.
    ///
    /// Incomplete input (`f <- function(x) {`) reports `false` so hosts show
    /// a continuation prompt. Complete-but-malformed input (a stray `)`)
    /// reports `true` and lets `eval` produce the upstream-shaped parse
    /// error. A closed or failed session reports `false`.
    pub fn is_input_complete(&mut self, code: &str) -> bool {
        self.with_session(|session| {
            session
                .is_input_complete(code)
                .map_err(|e| JsError::new(&e.to_string()))
        })
        .unwrap_or(false)
    }

    /// Snapshot the global environment's binding names.
    ///
    /// Owned strings, sorted, `ls(all.names = TRUE)` semantics minus the
    /// engine-internal handle environment.
    pub fn global_binding_names(&mut self) -> Vec<String> {
        self.with_session(|session| Ok(session.global_binding_names()))
            .unwrap_or_default()
    }

    /// Close the session and release its interpreter resources.
    pub fn close(&mut self) {
        if let Some(mut session) = self.inner.take() {
            session.close();
        }
    }
}

impl WasmRSession {
    fn with_session<T>(
        &mut self,
        f: impl FnOnce(&mut r_runtime::embed::PureSession) -> Result<T, JsError>,
    ) -> Result<T, JsError> {
        let session = self
            .inner
            .as_mut()
            .ok_or_else(|| JsError::new("Session closed"))?;
        f(session)
    }
}

/// An owned drawing captured from R, safe to retain after its session closes.
#[cfg(feature = "vello-gpu")]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WasmPlotScene {
    inner: r_graphics_engine::Scene,
}

#[cfg(feature = "vello-gpu")]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl WasmPlotScene {
    pub fn width(&self) -> u32 {
        self.inner.dimensions().0
    }
    pub fn height(&self) -> u32 {
        self.inner.dimensions().1
    }
}

/// Reusable asynchronous GPU renderer. This is opt-in through `vello-gpu`.
///
/// JavaScript: `const gpu = await WasmGpuRenderer.create();` then
/// `await gpu.render_png(session.record_scene(code, 640, 480));`.
/// Initialization rejects when WebGPU or the required adapter is unavailable;
/// callers can explicitly choose the existing synchronous CPU `render_png`.
#[cfg(feature = "vello-gpu")]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct WasmGpuRenderer {
    // GPU work takes ownership before awaiting. A panic drops that renderer,
    // leaving None; callers cannot reuse partially unwound GPU state.
    inner: std::panic::AssertUnwindSafe<
        std::rc::Rc<std::cell::RefCell<Option<r_device_vello_gpu::GpuRenderer>>>,
    >,
    #[cfg(target_arch = "wasm32")]
    canvas: std::panic::AssertUnwindSafe<
        std::rc::Rc<std::cell::RefCell<Option<r_device_vello_gpu::CanvasSurface>>>,
    >,
}

#[cfg(all(feature = "vello-gpu", target_arch = "wasm32"))]
#[wasm_bindgen]
impl WasmGpuRenderer {
    pub fn create() -> js_sys::Promise {
        wasm_bindgen_futures::future_to_promise(std::panic::AssertUnwindSafe(async {
            let renderer = r_device_vello_gpu::GpuRenderer::new()
                .await
                .map_err(|error| JsError::new(&error.to_string()))?;
            Ok(Self {
                inner: std::panic::AssertUnwindSafe(std::rc::Rc::new(std::cell::RefCell::new(
                    Some(renderer),
                ))),
                canvas: std::panic::AssertUnwindSafe(std::rc::Rc::new(std::cell::RefCell::new(
                    None,
                ))),
            }
            .into())
        }))
    }

    /// Create a renderer using an adapter compatible with the supplied canvas.
    /// Prefer this constructor for browser presentation when the host canvas
    /// is available before GPU initialization.
    pub fn create_for_canvas(
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> js_sys::Promise {
        wasm_bindgen_futures::future_to_promise(std::panic::AssertUnwindSafe(async move {
            let (renderer, surface) =
                r_device_vello_gpu::GpuRenderer::new_for_canvas(canvas, width, height)
                    .await
                    .map_err(|error| JsError::new(&error.to_string()))?;
            Ok(Self {
                inner: std::panic::AssertUnwindSafe(std::rc::Rc::new(std::cell::RefCell::new(
                    Some(renderer),
                ))),
                canvas: std::panic::AssertUnwindSafe(std::rc::Rc::new(std::cell::RefCell::new(
                    Some(surface),
                ))),
            }
            .into())
        }))
    }
    /// Start rendering an owned snapshot without retaining any JavaScript or
    /// interpreter borrow. Concurrent requests reject explicitly. If a panic
    /// unwinds this future, the removed renderer is dropped and stays closed.
    pub fn render_png(&self, scene: &WasmPlotScene) -> js_sys::Promise {
        let inner = self.inner.clone();
        let scene = scene.inner.clone();
        let renderer = inner.borrow_mut().take();
        wasm_bindgen_futures::future_to_promise(std::panic::AssertUnwindSafe(async move {
            let mut renderer =
                renderer.ok_or_else(|| JsError::new("GPU renderer busy or closed"))?;
            let result = renderer.render_png(&scene).await;
            *inner.borrow_mut() = Some(renderer);
            let bytes = result.map_err(|error| JsError::new(&error.to_string()))?;
            Ok(wasm_bindgen::Clamped(bytes).into())
        }))
    }
    pub fn adapter_name(&self) -> Result<String, JsError> {
        self.inner
            .borrow()
            .as_ref()
            .map(|renderer| renderer.adapter_info().name.clone())
            .ok_or_else(|| JsError::new("GPU renderer busy or closed"))
    }

    /// Attach a browser canvas for direct WebGPU presentation.
    ///
    /// The canvas is configured with the supplied backing-pixel dimensions;
    /// call `resize_canvas` after a DPR or layout change. Frames are presented
    /// directly to the canvas and never read back through JavaScript.
    pub fn attach_canvas(
        &self,
        canvas: HtmlCanvasElement,
        width: u32,
        height: u32,
    ) -> Result<(), JsError> {
        let renderer = self.inner.borrow();
        let renderer = renderer
            .as_ref()
            .ok_or_else(|| JsError::new("GPU renderer busy or closed"))?;
        let surface = renderer
            .attach_canvas(canvas, width, height)
            .map_err(|error| JsError::new(&error.to_string()))?;
        *self.canvas.0.borrow_mut() = Some(surface);
        Ok(())
    }

    pub fn resize_canvas(&self, width: u32, height: u32) -> Result<(), JsError> {
        let renderer = self.inner.borrow();
        let renderer = renderer
            .as_ref()
            .ok_or_else(|| JsError::new("GPU renderer busy or closed"))?;
        let mut canvas = self.canvas.0.borrow_mut();
        let canvas = canvas
            .as_mut()
            .ok_or_else(|| JsError::new("No canvas is attached"))?;
        renderer
            .resize_canvas(canvas, width, height)
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// Render an owned scene directly to the attached canvas.
    pub fn render_canvas(&self, scene: &WasmPlotScene) -> js_sys::Promise {
        let inner = self.inner.clone();
        let canvas_state = self.canvas.0.clone();
        let scene = scene.inner.clone();
        if inner.borrow().is_none() {
            return wasm_bindgen_futures::future_to_promise(async {
                Err(JsError::new("GPU renderer busy or closed").into())
            });
        }
        if canvas_state.borrow().is_none() {
            return wasm_bindgen_futures::future_to_promise(async {
                Err(JsError::new("No canvas is attached").into())
            });
        }
        let renderer = inner.borrow_mut().take();
        let canvas = canvas_state.borrow_mut().take();
        wasm_bindgen_futures::future_to_promise(std::panic::AssertUnwindSafe(async move {
            let mut renderer =
                renderer.ok_or_else(|| JsError::new("GPU renderer busy or closed"))?;
            let canvas = canvas.ok_or_else(|| JsError::new("No canvas is attached"))?;
            let result = renderer.render_canvas(&canvas, &scene).await;
            *inner.borrow_mut() = Some(renderer);
            *canvas_state.borrow_mut() = Some(canvas);
            result.map_err(|error| JsError::new(&error.to_string()))?;
            Ok(JsValue::UNDEFINED)
        }))
    }
}

#[cfg(all(feature = "vello-gpu", not(target_arch = "wasm32")))]
impl WasmGpuRenderer {
    pub async fn create() -> Result<Self, JsError> {
        let renderer = r_device_vello_gpu::GpuRenderer::new()
            .await
            .map_err(|error| JsError::new(&error.to_string()))?;
        Ok(Self {
            inner: std::panic::AssertUnwindSafe(std::rc::Rc::new(std::cell::RefCell::new(Some(
                renderer,
            )))),
        })
    }
    pub async fn render_png(&self, scene: &WasmPlotScene) -> Result<Vec<u8>, JsError> {
        let mut renderer = self
            .inner
            .borrow_mut()
            .take()
            .ok_or_else(|| JsError::new("GPU renderer busy or closed"))?;
        let result = renderer.render_png(&scene.inner).await;
        *self.inner.borrow_mut() = Some(renderer);
        result.map_err(|error| JsError::new(&error.to_string()))
    }
    pub fn adapter_name(&self) -> Result<String, JsError> {
        self.inner
            .borrow()
            .as_ref()
            .map(|renderer| renderer.adapter_info().name.clone())
            .ok_or_else(|| JsError::new("GPU renderer busy or closed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_temporary_files_run_public_io_workflows() {
        for _ in 0..2 {
            let mut session = WasmRSession::new().unwrap();
            assert_eq!(
                session
                    .eval_checked("local({p<-tempfile();on.exit(unlink(p));writeLines('temporary',p);identical(readLines(p),'temporary')})")
                    .unwrap(),
                "[1] TRUE\n"
            );
            session.close();
        }
    }

    /// Exercise repetition, fixed-width file input and compiled calls
    /// through the browser session against the pinned GNU output.
    #[test]
    fn rep_len_admission_contract_matches_gnu() {
        let mut session = WasmRSession::new().unwrap();
        assert_eq!(
            session
                .eval_checked(include_str!(
                    "../../r-runtime/tests/fixtures/rep-len-admission-contract.R"
                ))
                .unwrap(),
            include_str!("../../r-runtime/tests/fixtures/rep-len-admission-contract.out")
        );
        session.close();
    }

    /// Check connection diagnostics and raw, memory and file round trips.
    #[test]
    fn unserialize_connection_contract_matches_gnu() {
        let mut session = WasmRSession::new().unwrap();
        assert_eq!(
            session
                .eval_checked(include_str!(
                    "../../r-runtime/tests/fixtures/unserialize-connection-contract.R"
                ))
                .unwrap(),
            include_str!("../../r-runtime/tests/fixtures/unserialize-connection-contract.out")
        );
        session.close();
    }

    #[test]
    fn regex_replacement_case_contract_matches_gnu() {
        let mut session = WasmRSession::new().unwrap();
        assert_eq!(
            session
                .eval_checked(include_str!(
                    "../../r-runtime/tests/fixtures/regex-replacement-case-contract.R"
                ))
                .unwrap(),
            include_str!("../../r-runtime/tests/fixtures/regex-replacement-case-contract.out")
        );
        session.close();
    }

    #[test]
    fn encoding_tag_contract_matches_gnu() {
        let mut session = WasmRSession::new().unwrap();
        assert_eq!(
            session
                .eval_checked(include_str!(
                    "../../r-runtime/tests/fixtures/encoding-tag-contract.R"
                ))
                .unwrap(),
            include_str!("../../r-runtime/tests/fixtures/encoding-tag-contract.out")
        );
        session.close();
    }

    #[test]
    fn checked_output_keeps_messages_and_omits_warning_diagnostics() {
        let mut session = WasmRSession::new().expect("session initializes");
        assert_eq!(
            session
                .eval_checked("cat('a\\n'); message('m'); cat('b\\n')")
                .unwrap(),
            "a\nm\nb\n"
        );
        assert_eq!(
            session
                .eval_checked("warning('careful'); cat('done\\n')")
                .unwrap(),
            "done\n"
        );
        session.close();
    }

    #[test]
    fn both_eval_paths_preserve_user_emissions_before_failure() {
        let mut session = WasmRSession::new().unwrap();
        let code = "cat('before\\n'); message('between'); stop('boom')";
        let expected = "before\nbetween\nError: boom";
        assert_eq!(session.eval(code), expected);
        assert_eq!(
            session.eval_checked(code).unwrap_err().to_string(),
            expected
        );
        assert_eq!(session.eval_checked("1+1").unwrap(), "[1] 2\n");
    }

    #[test]
    fn wasm_resource_budgets_reject_and_recover() {
        let mut session = WasmRSession::new().unwrap();
        let error = session
            .eval_checked("numeric(100000000)")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("alloc") || error.contains("budget") || error.contains("memory"),
            "{error}"
        );
        assert_eq!(session.eval_checked("1 + 1").unwrap(), "[1] 2\n");
        session.eval_checked("x <- rep('abcdef', 100000)").unwrap();
        assert!(
            session
                .eval_checked("x")
                .unwrap_err()
                .to_string()
                .contains("export budget")
        );
        assert_eq!(session.eval_checked("length(x)").unwrap(), "[1] 100000\n");
    }

    /// The native oracle the wasm boundary must satisfy (docs/web-architecture.md).
    #[test]
    fn wasm_m3_oracle_shape() {
        let mut session = WasmRSession::new().expect("session initializes");
        let out = session.eval("1+1");
        assert_eq!(out, "[1] 2\n");
        assert!(session.is_input_complete("1 + 1"));
        assert!(!session.is_input_complete("f <- function(x) {"));
        assert!(!session.is_input_complete("x <- 'continued"));
        assert!(!session.is_input_complete("`name"));
        assert!(!session.is_input_complete("r\"--(partial"));
        assert!(session.is_input_complete("x <- 'continued\nline'"));
        assert!(session.is_input_complete("'\\q'"));
        assert!(session.is_input_complete("'end of input' )"));
        session.close();
    }

    #[test]
    fn global_binding_names_snapshot_is_owned_and_sorted() {
        let mut session = WasmRSession::new().expect("session initializes");
        session.eval("zzz <- 1; aaa <- 2");
        let names = session.global_binding_names();
        let pos_zzz = names.iter().position(|n| n == "zzz");
        let pos_aaa = names.iter().position(|n| n == "aaa");
        assert!(pos_zzz.is_some() && pos_aaa.is_some());
        assert!(pos_aaa.unwrap() < pos_zzz.unwrap(), "names are sorted");
        assert!(!names.iter().any(|n| n == "..rport_handles.."));
        session.close();
    }

    #[test]
    fn portable_browser_profile_starts_with_room_for_user_evaluation() {
        let mut session = WasmRSession::new().expect("real portable session initializes");
        session
            .with_session(|inner| {
                assert!(inner.runtime_info().library_paths.is_empty());
                let stats = inner.arena_stats();
                let limits = inner.resource_limits();
                assert_eq!(limits.max_alloc_bytes, Some(64 * 1024 * 1024));
                assert_eq!(limits.max_arena_nodes, Some(500_000));
                assert!(
                    Some(stats.retained_bytes) < limits.max_alloc_bytes,
                    "{stats:?}"
                );
                assert!(
                    Some(stats.active_nodes) < limits.max_arena_nodes,
                    "{stats:?}"
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(session.eval_checked("1+1").unwrap(), "[1] 2\n");
        assert_eq!(session.eval_checked("mean(c(1,2,3))").unwrap(), "[1] 2\n");
    }

    #[test]
    fn interactive_plot_error_preserves_browser_device_progression() {
        let mut session = WasmRSession::new().expect("session initializes");
        let failed = session
            .eval_interactive(
                r#"
emit <- function(tag) cat(tag, "|", paste(par("mfg"), collapse=","),
                         "|new=", par("new"), "|page=", par("page"), "\n", sep="")
par(mar=rep(0,4)); plot.new(); emit("first")
par(mfrow=c(1,2)); emit("grid")
par(mar=rep(100,4))
tryCatch(plot.new(), error=function(e)
  cat("error|", paste(class(e), collapse=","), "|", conditionMessage(e), "\n", sep=""))
emit("failed")
"#,
                640,
                480,
            )
            .expect("caught graphics error remains an evaluation result");
        assert_eq!(
            failed.output(),
            include_str!("../../r-runtime/tests/fixtures/graphics-plot-error-progression-gnu.out")
        );
        assert!(!failed.has_error());

        let recovered = session
            .eval_interactive(
                r#"
par(mar=rep(0,4)); plot.new()
cat("recovered|", paste(par("mfg"), collapse=","),
    "|new=", par("new"), "|page=", par("page"), "\n", sep="")
plot.new()
cat("next|", paste(par("mfg"), collapse=","),
    "|new=", par("new"), "|page=", par("page"), "\n", sep="")
plot.new()
cat("wrapped|", paste(par("mfg"), collapse=","),
    "|new=", par("new"), "|page=", par("page"), "\n", sep="")
"#,
                640,
                480,
            )
            .expect("same browser session and device recover after plot.new error");
        assert_eq!(
            recovered.output(),
            include_str!("../../r-runtime/tests/fixtures/graphics-plot-error-recovery-gnu.out")
        );
        assert!(!recovered.has_error());
    }

    #[test]
    fn bounded_console_output_keeps_session_usable() {
        let mut session = WasmRSession::new().expect("session initializes");
        // Keep the exact two-MiB output contract within the unchanged native
        // deadline without making debug interpreter dispatch a timing test.
        // Chromium independently exercises the finer 2048-call producer.
        let output = session
            .eval_checked(&format!(
                "for (i in 1:16) cat('{}')",
                "x".repeat(128 * 1024)
            ))
            .expect("large output remains a successful evaluation");
        assert_eq!(
            output,
            "x".repeat(WASM_OUTPUT_LIMIT_BYTES) + "\n[result output truncated by runtime limit]"
        );
        assert_eq!(session.eval_checked("1 + 1").unwrap(), "[1] 2\n");
    }

    #[test]
    fn smaller_capture_budget_preserves_capture_marker_and_recovery() {
        let mut session = WasmRSession::new().expect("session initializes");
        session
            .with_session(|inner| {
                // Scalar formatting admission costs 192 bytes; a 256-byte capture
                // budget admits recovery while still truncating the 512-byte cat.
                inner.set_output_limit(Some(256));
                inner.set_result_limit(Some(WASM_OUTPUT_LIMIT_BYTES));
                Ok(())
            })
            .unwrap();
        let output = session
            .eval_checked(&format!("cat('{}')", "x".repeat(512)))
            .expect("captured output remains a successful evaluation");
        assert_eq!(
            output,
            "x".repeat(256) + "\n[captured console output truncated by runtime limit]"
        );
        assert_eq!(session.eval_checked("1 + 1").unwrap(), "[1] 2\n");
    }
}
