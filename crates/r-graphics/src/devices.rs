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

/// Serialize the scene to SVG — paths become path elements, text
/// anchored at position, clears as the background rect. Device
/// coordinates are y-down in SVG exactly as the scene records them.
pub fn scene_to_svg(scene: &r_graphics_engine::Scene) -> String {
    use r_graphics_engine::{DrawOperation, PathCommand};
    let (w, h) = scene.dimensions();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
        w, h, w, h
    );
    let color_hex = |c: &r_graphics_engine::Color| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
    for op in scene.operations() {
        match op {
            DrawOperation::Clear(c) => {
                out.push_str(&format!(
                    "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"{}\"/>\n",
                    w, h, color_hex(c)
                ));
            }
            DrawOperation::Path(path) => {
                let mut d = String::new();
                for cmd in &path.commands {
                    match cmd {
                        PathCommand::MoveTo(x, y) => d.push_str(&format!("M {:.2} {:.2} ", x, y)),
                        PathCommand::LineTo(x, y) => d.push_str(&format!("L {:.2} {:.2} ", x, y)),
                        PathCommand::QuadTo(cx, cy, x, y) => d.push_str(&format!("Q {:.2} {:.2} {:.2} {:.2} ", cx, cy, x, y)),
                        PathCommand::CubicTo(c1x, c1y, c2x, c2y, x, y) => d.push_str(&format!(
                            "C {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} ", c1x, c1y, c2x, c2y, x, y
                        )),
                        PathCommand::ArcTo { x, y, .. } => d.push_str(&format!("L {:.2} {:.2} ", x, y)),
                        PathCommand::Close => d.push('Z'),
                    }
                }
                let fill = if path.fill.a == 0 { "none".to_string() } else { color_hex(&path.fill) };
                let dash = path.stroke.dash_pattern.as_ref().map(|dash| {
                    let intervals = dash
                        .intervals
                        .iter()
                        .map(|interval| format!("{:.2}", interval))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!(" stroke-dasharray=\"{}\" stroke-dashoffset=\"{:.2}\"", intervals, dash.offset)
                }).unwrap_or_default();
                out.push_str(&format!(
                    "<path d=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.2}\"{}/>\n",
                    d.trim(),
                    fill,
                    color_hex(&path.stroke.color),
                    path.stroke.width,
                    dash
                ));
            }
            DrawOperation::Text { text, position, .. } => {
                let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                out.push_str(&format!(
                    "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"black\">{}</text>\n",
                    position.x, position.y, escaped
                ));
            }
            _ => {}
        }
    }
    out.push_str("</svg>\n");
    out
}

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
    let slots = eval_matched_args(heap, interner, args, caller_env, &["filename", "width", "height"])?;
    let filename = match slots[0].and_then(|v| heap.object(v).cloned()) {
        Some(RObject::String(vals)) => interner.string_text(vals[0]).to_string(),
        _ => "Rplot.svg".to_string(),
    };
    let width_in = slots[1].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(7.0);
    let height_in = slots[2].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(7.0);
    heap.graphics.set_device_size(width_in * 72.0, height_in * 72.0);
    heap.graphics.device_file = Some(filename);
    heap.graphics.device_kind = r_core::graphics::state::DeviceKind::Svg;
    heap.visible = false;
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
    let slots = eval_matched_args(heap, interner, args, caller_env,
        &["filename", "width", "height", "units", "pointsize", "bg", "res"])?;
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplot%03d.png".to_string());
    let width = slots[1].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(480.0);
    let height = slots[2].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(480.0);
    heap.graphics.set_device_size(width, height);
    heap.graphics.device_file = Some(filename);
    heap.graphics.device_kind = r_core::graphics::state::DeviceKind::Png;
    heap.visible = false;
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
    let slots = eval_matched_args(heap, interner, args, caller_env,
        &["file", "width", "height", "family", "title", "fonts", "pointsize", "bg", "fg"])?;
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplots.pdf".to_string());
    // GNU's page geometry in inches at 72 points exactly as the device
    // contract pins — the defaults are the 7x7 inch device square.
    let width = slots[1].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(7.0) * 72.0;
    let height = slots[2].and_then(|v| reals_of_value(heap, v).ok()).and_then(|r| r.first().copied()).unwrap_or(7.0) * 72.0;
    heap.graphics.set_device_size(width, height);
    heap.graphics.device_file = Some(filename);
    heap.graphics.device_kind = r_core::graphics::state::DeviceKind::Pdf;
    heap.visible = false;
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
        match heap.graphics.device_kind {
            r_core::graphics::state::DeviceKind::Svg => {
                let svg = scene_to_svg(heap.graphics.scene());
                if r_core::vfile::write_file(heap, &filename, svg.as_bytes()).is_err() {
                    return Err(EvalError::TypeError("cannot open device file").into());
                }
            }
            r_core::graphics::state::DeviceKind::Png => {
                let png_bytes = render_scene_png(heap.graphics.scene())
                    .ok_or(EvalError::TypeError("png rasterization failed"))?;
                if r_core::vfile::write_file(heap, &filename, &png_bytes).is_err() {
                    return Err(EvalError::TypeError("cannot open device file").into());
                }
            }
            r_core::graphics::state::DeviceKind::Pdf => {
                let scene = heap.graphics.scene().clone();
                let mut bytes: Vec<u8> = Vec::new();
                if r_graphics_engine::write_pdf(&[scene], &mut bytes).is_err() {
                    return Err(EvalError::TypeError("pdf serialization failed").into());
                }
                if r_core::vfile::write_file(heap, &filename, &bytes).is_err() {
                    return Err(EvalError::TypeError("cannot open device file").into());
                }
            }
        }
        heap.graphics.set_device_size(504.0, 504.0);
    }
    heap.visible = false;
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
    let number = if heap.graphics.device_file.is_some() { 2 } else { 1 };
    heap.visible = true;
    Ok(heap.alloc(RObject::Integer(vec![number])))
}
