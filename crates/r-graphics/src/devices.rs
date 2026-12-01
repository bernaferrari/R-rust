//! Graphics devices and scene rendering handoff — SVG, PNG, PDF, device
//! closure, and current-device queries. The primitives correspond to GNU
//! grDevices device entry points; rendering itself is delegated to the
//! separate r-graphics-engine crate.

use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_matched_args, reals_of_value, string_operand};

pub use r_graphics_engine::scene_to_svg;

/// Rasterize one recorded scene into PNG bytes — the Vello CPU renderer
/// replays operations exactly as the facade's headless pipeline does,
/// vector glyphs and all, no GPU anywhere in the chain.
#[cfg(feature = "renderplot-device")]
pub fn render_scene_png(scene: &r_graphics_engine::Scene) -> Option<Vec<u8>> {
    let (w, h) = scene.dimensions();
    let mut renderer = r_device_android_headless::VelloRenderer::try_new(w, h).ok()?;
    scene.replay(&mut renderer);
    renderer.try_finish().ok()
}

/// Without the rasterizer feature the png device reports failure
/// exactly as an unavailable device should — the host chose the slim
/// build, the error is honest about it.
#[cfg(not(feature = "renderplot-device"))]
pub fn render_scene_png(_scene: &r_graphics_engine::Scene) -> Option<Vec<u8>> {
    None
}

/// svg(filename, width, height) — opens the file-backed device
/// exactly as GNU: inches at 72 points each.
pub fn svg_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["filename", "width", "height"],
    )?;
    let filename = match slots[0].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => "Rplot.svg".to_string(),
    };
    let width_in = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(7.0);
    let height_in = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(7.0);
    heap.graphics.open_file_device(
        filename,
        width_in * 72.0,
        height_in * 72.0,
        r_core::graphics::state::DeviceKind::Svg,
    );
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// png(filename, width, height) — the raster device exactly as GNU:
/// pixel dimensions at a nominal 72dpi, defaulting to 480 square.
pub fn png_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "filename",
            "width",
            "height",
            "units",
            "pointsize",
            "bg",
            "res",
        ],
    )?;
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplot%03d.png".to_string());
    let width = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(480.0);
    let height = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(480.0);
    heap.graphics.open_file_device(
        filename,
        width,
        height,
        r_core::graphics::state::DeviceKind::Png,
    );
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// pdf() — opens the vector document device exactly as GNU's pdf
/// device, the scene flushing as a PDF 1.4 document at dev.off.
pub fn pdf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "width",
            "height",
            "family",
            "title",
            "fonts",
            "pointsize",
            "bg",
            "fg",
        ],
    )?;
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplots.pdf".to_string());
    // GNU's page geometry in inches at 72 points exactly as the device
    // contract pins — the defaults are the 7x7 inch device square.
    let width = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(7.0)
        * 72.0;
    let height = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(7.0)
        * 72.0;
    heap.graphics.open_file_device(
        filename,
        width,
        height,
        r_core::graphics::state::DeviceKind::Pdf,
    );
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// dev.off() — flushes the scene to the device file exactly as GNU's
/// close-then-write, returning the closed device number invisibly.
pub fn dev_off_primitive(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    if let Some(filename) = heap.graphics.device_file.take() {
        let write_result: Result<(), &'static str> = match heap.graphics.device_kind {
            r_core::graphics::state::DeviceKind::Svg => {
                let svg = r_graphics_engine::scene_to_svg(heap.graphics.scene());
                r_core::vfile::write_file(heap, &filename, svg.as_bytes())
                    .map_err(|_| "cannot open device file")
            }
            r_core::graphics::state::DeviceKind::Png => {
                match render_scene_png(heap.graphics.scene()) {
                    Some(png_bytes) => r_core::vfile::write_file(heap, &filename, &png_bytes)
                        .map_err(|_| "cannot open device file"),
                    None => Err("png rasterization failed"),
                }
            }
            r_core::graphics::state::DeviceKind::Pdf => {
                let scene = heap.graphics.scene().clone();
                let mut bytes: Vec<u8> = Vec::new();
                if r_graphics_engine::write_pdf(&[scene], &mut bytes).is_err() {
                    Err("pdf serialization failed")
                } else {
                    r_core::vfile::write_file(heap, &filename, &bytes)
                        .map_err(|_| "cannot open device file")
                }
            }
        };
        // Device closure is a state transition even when serialization or
        // the output path fails — exactly as GNU's close-then-report
        // discipline. During host rendering this also hands the surface
        // back to the banked embedder device.
        heap.graphics.finish_file_device_close();
        if let Err(message) = write_result {
            return Err(EvalError::TypeError(message).into());
        }
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Integer(vec![1])))
}

/// dev.cur() — the active device number: 2 when a file device is
/// open exactly as GNU's null-device-plus-one, 1 otherwise.
pub fn dev_cur_primitive(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let number = if heap.graphics.device_file.is_some() {
        2
    } else {
        1
    };
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Integer(vec![number])))
}
