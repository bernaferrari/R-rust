# Vello GPU device

This crate renders owned `r_graphics_engine::Scene` values with Vello's compute
pipelines through wgpu. It contains no unsafe Rust. Vello/wgpu and platform
drivers remain dependencies with their own unsafe implementations.

## Native Rust embedding

`r_runtime::embed::PureSession` records interpreter graphics into an owned
scene. The scene has no interpreter borrow, so the session can be closed before
asynchronous GPU work begins:

```rust
use r_device_vello_gpu::GpuRenderer;
use r_runtime::embed::PureSession;

async fn render_plot() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = PureSession::try_new()?;
    let scene = session
        .record_scene(
            "plot(1:10, main=expression(frac(alpha[1],sqrt(beta))))",
            640,
            480,
        )
        .map_err(std::io::Error::other)?;
    drop(session); // the scene owns every command, string and raster

    let mut gpu = GpuRenderer::new().await?;
    let png = gpu.render_png(&scene).await?;
    std::hint::black_box(png);
    Ok(())
}
```

The example needs an async executor chosen by the host. `PureSession::record_scene`
returns `Result<Scene, String>`; GPU initialization and rendering return
`GpuError`, so embedding applications should use their own error type rather
than flattening both into strings.

Keep `GpuRenderer` for repeated plots rather than recompiling pipelines each
time. `render_texture` returns a premultiplied RGBA8 texture on `gpu.device()`
for host compositing without pixel readback. `render_rgba` and `render_png`
return straight-alpha pixels. Native readback blocks for up to 30 seconds;
browser readback yields to the event loop. Adapter initialization and rendering
errors are explicit. The caller can choose the separate CPU backend when GPU
availability is optional.

The UniFFI/mobile `RSession` does not expose scenes or `GpuRenderer`. Its
`render(code, width, height)` method returns a `PlotResult` containing PNG
bytes from the portable CPU backend:

```kotlin
val session = RSession()
val plot = session.render(
    "plot(c(1, 2, 3), c(1, 4, 9), type = \"l\", col = \"blue\")",
    800u,
    600u,
)
val pngBytes = plot.pngBytes
session.close()
```

Requires a compute-capable Metal, Vulkan, DX12 or WebGPU adapter. Canvas limits
are 16,777,216 pixels and the device texture limit. Scene inputs are validated
before encoding. Per-path antialias disable is currently ignored by Vello GPU
(MSAA16); the legacy flag-incomplete ArcTo command uses the documented line
fallback. Native window lifecycle remains host-owned; the wasm binding provides
an explicit browser canvas attach/resize/present path described below.

Run actual GPU tests (they fail if an adapter is unavailable):

```sh
cargo test -p r-device-vello-gpu -- --include-ignored --nocapture
```

The optional `r-wasm/vello-gpu` API uses `WasmRSession.record_scene`,
`await WasmGpuRenderer.create()` and `await gpu.render_png(scene)`:

```js
const session = new mod.WasmRSession();
const scene = session.record_scene("plot(1:10)", 640, 480);
session.close();
session.free();

const gpu = await mod.WasmGpuRenderer.create();
const png = await gpu.render_png(scene);
```

For direct browser presentation, prefer `create_for_canvas` when the target
canvas is available before adapter selection. It configures a real canvas
surface and `render_canvas` presents the acquired frame; neither operation
performs PNG or RGBA readback:

```js
const gpu = await mod.WasmGpuRenderer.create_for_canvas(
  canvas,
  canvas.width,
  canvas.height,
);
await gpu.render_canvas(scene);
gpu.resize_canvas(nextWidth, nextHeight);
await gpu.render_canvas(resizedScene);
```

A renderer created with `WasmGpuRenderer.create()` can attach a canvas later
with `attach_canvas(canvas, width, height)`. Vello renders into its required
`Rgba8Unorm` storage texture and blits that texture into the surface, which
also handles browsers that expose BGRA swapchains. The host owns the canvas and
must resize its backing pixels before `resize_canvas`; zero dimensions and
scene/canvas size mismatches are rejected. Lost or outdated surfaces are
reported as errors so the host can recreate the surface.

Native hosts may use `render_texture` for their own compositor or the safe
surface API below for direct presentation. This crate intentionally does not
accept raw Android `ANativeWindow` or Metal pointers across UniFFI: surface
creation and lifecycle remain in the native host.

Rust native hosts that already own a wgpu-compatible window can use the safe
surface API directly:

```rust
let (mut gpu, mut surface) = r_device_vello_gpu::GpuRenderer::new_for_surface(
    window, 640, 480,
).await?;
gpu.render_surface(&surface, &scene).await?;
gpu.resize_surface(&mut surface, 800, 600)?;
```

`window` is converted through wgpu's `SurfaceTarget` and stays alive for the
returned surface lifetime. No raw platform pointer or UniFFI texture handle is
accepted. Android and Swift UI host integration still needs a host-specific
window ownership adapter.

Build the opt-in browser bundle and run its real-WebGPU test:

```sh
RPORT_WASM_FEATURES=vello-gpu scripts/build_wasm_runtime.sh --target web --out-dir /tmp/rport-gpu-pkg
RPORT_GPU_WASM_PKG=/tmp/rport-gpu-pkg node tests/browser/vello-gpu.cjs
```

The browser test requires Playwright and real WebGPU availability. Set
`RPORT_GPU_BROWSER_CHANNEL=chrome` (the default in this test) to use an
installed Chrome channel. Playwright's bundled Chromium may expose WebGPU but
currently returns invalid canvas surface textures in this environment; that is
an infrastructure/backend limitation, and the test keeps the channel override
explicit. The standard production browser/mobile bundle keeps its CPU backend
by default.
