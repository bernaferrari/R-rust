//! Device-boundary evaluation, host-surface capture, file-device
//! reconciliation, and session teardown flushing.

use r_core::graphics::state::{HostDeviceSuspension, reconcile_file_device, suspend_file_device};

use super::rendering::render_scene_to_png;
use super::types::PureSession;

impl PureSession {
    fn begin_capture(&mut self) -> HostDeviceSuspension {
        let suspended = suspend_file_device(&mut self.session.heap);
        r_base::primitives::sync_device_bindings(
            &mut self.session.heap,
            &mut self.session.interner,
        );
        suspended
    }

    fn end_capture(&mut self, suspended: HostDeviceSuspension) {
        reconcile_host_file_device(&mut self.session.heap, suspended);
        r_base::primitives::sync_device_bindings(
            &mut self.session.heap,
            &mut self.session.interner,
        );
    }

    /// Install the device raster geometry exactly as an embedder's
    /// surface resize does — the layout cascade and the scene both
    /// recompute against the new page.
    pub fn set_device_size(&mut self, width: f64, height: f64) {
        self.session.heap.graphics.set_device_size(width, height);
    }

    /// The frame's display list as engine-encoded bytes — the
    /// backend-neutral scene embedders replay or diff. Serialization
    /// is the engine's own wire format exactly as the old world's
    /// renderplot snapshots.
    pub fn scene_snapshot(&self) -> Vec<u8> {
        self.session
            .heap
            .graphics
            .scene()
            .encode()
            .unwrap_or_default()
    }

    // Reserve raster and encoder storage before evaluating the user's script.
    // Holding it out of the payload budget also bounds allocations during the plot.
    fn reserve_canvas(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<Option<r_core::heap::WorkspaceCharge>, super::facade::RSessionError> {
        #[cfg(feature = "renderplot-device")]
        {
            let bytes = r_device_android_headless::VelloRenderer::workspace_bytes(width, height)
                .map_err(super::facade::RSessionError::RenderError)?;
            self.session
                .heap
                .reserve_workspace(bytes)
                .map(Some)
                .map_err(|_| {
                    super::facade::RSessionError::RenderError(
                        "plot exceeds session memory limit".to_string(),
                    )
                })
        }
        #[cfg(not(feature = "renderplot-device"))]
        {
            let _ = (width, height);
            Ok(None)
        }
    }

    /// Evaluate once, returning captured console output and a PNG only
    /// when the evaluation issued at least one drawing operation — the
    /// facade's interactive contract exactly. The canvas resize matches
    /// the embedder's surface exactly as a device replacement does;
    /// rasterization replays the recorded scene through the Vello CPU
    /// renderer, no GPU anywhere in the chain.
    pub fn eval_interactive(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
    ) -> Result<super::facade::InteractiveOutput, super::facade::RSessionError> {
        let (full, png) = self.capture_evaluation(width, height, |session| {
            session.begin_evaluation();
            session.session.eval_full(code)
        })?;
        // The facade's interactive contract exactly: evaluation that
        // errors after producing output or drawing returns the
        // error-with-output shape, never a silent fold — graphics may
        // have progressed before the error and the embedder is owed
        // both halves. Clean output rides stdout; the error line itself
        // belongs to the message, not the transcript.
        match full.error {
            Some(message) => Err(super::facade::RSessionError::EvalErrorWithOutput {
                message,
                output: full.stdout,
                png,
            }),
            None => Ok(super::facade::InteractiveOutput {
                output: full.output,
                png,
            }),
        }
    }

    /// Capture the same host surface as interactive evaluation while retaining
    /// the bounded typed result and cancellation of an embedded IDE session.
    pub fn eval_with_plot_cancellable(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
        cancellation: &super::facade::HostCancellationToken,
    ) -> Result<(super::facade::EvalOutput, Option<Vec<u8>>), super::facade::RSessionError> {
        let (result, png) = self.capture_evaluation(width, height, |session| {
            session.eval_result_cancellable(code, cancellation)
        })?;
        Ok((result?, png))
    }

    fn capture_evaluation<T>(
        &mut self,
        width: u32,
        height: u32,
        evaluate: impl FnOnce(&mut Self) -> T,
    ) -> Result<(T, Option<Vec<u8>>), super::facade::RSessionError> {
        if width < 32 || height < 32 {
            return Err(super::facade::RSessionError::RenderError(
                "plot width and height must be at least 32 pixels".to_string(),
            ));
        }
        if u64::from(width) * u64::from(height) > 16_777_216 {
            return Err(super::facade::RSessionError::RenderError(
                "plot exceeds 16M-pixel limit".to_string(),
            ));
        }
        let _canvas = self.reserve_canvas(width, height)?;
        let suspended = self.begin_capture();
        let heap = &mut self.session.heap;
        if suspended.file_device().is_some()
            || heap.graphics.scene().dimensions() != (width, height)
        {
            heap.graphics
                .set_device_size(f64::from(width), f64::from(height));
            heap.graphics.clear_scene();
        }
        let before = heap.graphics.host_surface_progress();
        let result = evaluate(self);
        let drew = self.session.heap.graphics.host_surface_progress() != before;
        let scene = self.session.heap.graphics.host_surface_scene();
        let png = if drew && !scene.operations().is_empty() {
            render_scene_to_png(scene)
        } else {
            None
        };
        // The suspended file device is reconciled before the result
        // returns exactly as the old world's event dispatch revalidated
        // the device after every callback — the embedder's surface
        // replacement must not strand the user's open device.
        self.end_capture(suspended);
        Ok((result, png))
    }

    // Render ordinary R evaluation into owned PNG bytes — the facade's
    // `render_with_dimensions` contract exactly: evaluation errors
    // propagate, and a plot-less evaluation still renders — the device
    // finish hands back the blank canvas exactly as the facade's
    // renderer does, since blank is what R drew.
    #[cfg(feature = "renderplot-device")]
    pub fn render_with_dimensions(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, super::facade::RSessionError> {
        if width < 32 || height < 32 {
            return Err(super::facade::RSessionError::RenderError(
                "plot width and height must be at least 32 pixels".to_string(),
            ));
        }
        if u64::from(width) * u64::from(height) > 16_777_216 {
            return Err(super::facade::RSessionError::RenderError(
                "plot exceeds 16M-pixel limit".to_string(),
            ));
        }
        let _canvas = self.reserve_canvas(width, height)?;
        let suspended = self.begin_capture();
        self.session
            .heap
            .graphics
            .set_device_size(f64::from(width), f64::from(height));
        self.session.heap.graphics.clear_scene();
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        // Rasterize before reconciliation exactly as the render contract
        // owns the live scene until the result is produced; the error
        // path carries the same obligation, so the outcome is computed
        // first and the device restored before either return.
        let outcome = match full.error {
            Some(message) => Err(super::facade::RSessionError::EvalError(message)),
            None => render_scene_to_png(self.session.heap.graphics.host_surface_scene())
                .ok_or_else(|| {
                    super::facade::RSessionError::RenderError(
                        "scene rasterization failed".to_string(),
                    )
                }),
        };
        self.end_capture(suspended);
        outcome
    }

    /// Capture an owned graphics scene after evaluation — the facade's
    /// `record_scene` contract. The scene is plain data (`Scene` is
    /// `Clone`), so the snapshot carries no interpreter borrow and the
    /// embedder may close the session before a GPU renders it.
    pub fn record_scene(
        &mut self,
        code: &str,
        width: u32,
        height: u32,
    ) -> Result<r_graphics_engine::Scene, String> {
        if width < 32 || height < 32 {
            return Err("plot width and height must be at least 32 pixels".to_string());
        }
        if u64::from(width) * u64::from(height) > 16_777_216 {
            return Err("plot exceeds 16M-pixel limit".to_string());
        }
        let suspended = self.begin_capture();
        self.session
            .heap
            .graphics
            .set_device_size(f64::from(width), f64::from(height));
        self.session.heap.graphics.clear_scene();
        let before = self.session.heap.graphics.scene().operations().len();
        let evaluated = self.eval_output(code);
        let heap = &mut self.session.heap;
        let scene = heap.graphics.host_surface_scene();
        // The returned snapshot and the original coexist through reconciliation.
        let mut snapshot = None;
        let outcome = match evaluated {
            Err(error) => Err(error),
            Ok(_) if scene.operations().len() > before => {
                match heap.reserve_workspace(scene.retained_bytes()) {
                    Ok(charge) => {
                        snapshot = Some(charge);
                        Ok(heap.graphics.host_surface_scene().clone())
                    }
                    Err(_) => Err("plot snapshot exceeds session memory limit".to_string()),
                }
            }
            Ok(_) => Err("evaluation drew no plot".to_string()),
        };
        self.end_capture(suspended);
        drop(snapshot);
        outcome
    }

    /// How many pages the device has begun — embedders detect page
    /// turns across evals since the resetting display list cannot.
    pub fn page_count(&self) -> u64 {
        u64::from(self.session.heap.graphics.page_count())
    }

    /// Deliver shutdown output to the same kind of observer as eval_streaming.
    /// A writer failure cannot prevent cleanup or suppress later callbacks.
    pub fn close_streaming(
        &mut self,
        listener: impl FnMut(bool, &[u8]) -> std::io::Result<()> + 'static,
    ) -> std::io::Result<()> {
        self.session.heap.io.start_console_stream(listener);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.close()));
        let written = self.session.heap.io.finish_console_stream();
        match result {
            Ok(()) => written,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    /// Run on-exit callbacks before closing all file devices. Hosts
    /// that need their output can install an observer via close_streaming.
    pub fn close(&mut self) {
        self.session.run_exit_finalizers_full();
        // A failed write during shutdown must not prevent the remaining
        // file devices from closing. Leave host-owned surfaces untouched.
        let heap = &mut self.session.heap;
        for number in heap.graphics.open_file_device_numbers() {
            if let Some((file, kind, pages, scene)) = heap.graphics.take_device_render_parts(number)
            {
                heap.graphics.finish_device_close(number);
                let _ = r_base::primitives::write_device_output(heap, &file, kind, &pages, &scene);
            }
        }
    }
}

/// Reconcile one finished host-surface evaluation. When the evaluation
/// opened a newer file device, the runtime's single active-device slot
/// belongs to that newer device; the displaced suspended device is closed
/// by flushing its untouched pending output at its original geometry.
fn reconcile_host_file_device(heap: &mut r_core::heap::Heap, suspended: HostDeviceSuspension) {
    if let Some(device) = reconcile_file_device(heap, suspended) {
        let _ = r_base::primitives::write_device_output(
            heap,
            device.file(),
            device.kind(),
            device.file_pages(),
            device.scene(),
        );
    }
}
