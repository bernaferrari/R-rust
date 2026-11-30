//! PNG rasterization behind the optional host renderer feature.

// Rasterize one recorded scene through the Vello CPU renderer exactly
/// as the device file path does — the host-facing and file-facing
/// pipelines share every operation.
#[cfg(feature = "renderplot-device")]
pub(super) fn render_scene_to_png(scene: &r_graphics_engine::Scene) -> Option<Vec<u8>> {
    let (w, h) = scene.dimensions();
    let mut renderer = r_device_android_headless::VelloRenderer::try_new(w, h).ok()?;
    scene.replay(&mut renderer);
    renderer.try_finish().ok()
}

// Slim builds report the unavailable rasterizer honestly exactly as
/// the png device does.
#[cfg(not(feature = "renderplot-device"))]
pub(super) fn render_scene_to_png(_scene: &r_graphics_engine::Scene) -> Option<Vec<u8>> {
    None
}
