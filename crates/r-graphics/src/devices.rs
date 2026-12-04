//! Graphics devices and scene rendering handoff — SVG, PNG, PDF, device
//! closure, and current-device queries. The primitives correspond to GNU
//! grDevices device entry points; rendering itself is delegated to the
//! separate r-graphics-engine crate.

use r_core::eval::{EvalError, EvalResult};
use r_core::graphics::state::DeviceKind;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_matched_args, logical_or_na, reals_of_value, string_operand};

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
            "onefile",
            "family",
            "title",
            "fonts",
            "version",
            "paper",
            "encoding",
            "bg",
            "fg",
            "pointsize",
            "pagecentre",
            "colormodel",
            "useDingbats",
            "useKerning",
            "fillOddEven",
            "compress",
            "timestamp",
            "producer",
            "author",
        ],
    )?;
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplots.pdf".to_string());
    let discard = slots[0] == Some(ValueId::NIL);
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
    let compress = slots[18]
        .filter(|&value| matches!(heap.object(value), Some(RObject::Logical(v)) if v.len() == 1))
        .map(|value| {
            logical_or_na(heap, value)
                .ok_or(EvalError::TypeError("invalid value of 'useCompression'"))
        })
        .transpose()?
        .unwrap_or(true);
    heap.graphics.open_file_device(
        filename,
        width,
        height,
        DeviceKind::Pdf { compress, discard },
    );
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// postscript() — opens GNU's Type-1 PostScript file device.  The primitive
/// accepts the user-level arguments directly (the baked grDevices wrapper is
/// superseded by the portable primitive, exactly as pdf() already is), keeping
/// the geometry contract in inches at 72 device units per inch.
pub fn postscript_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_graphics_engine::afm::PostScriptFamily;
    use r_graphics_engine::ps::{PostScriptColorModel, PostScriptPaper};
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "onefile",
            "family",
            "title",
            "fonts",
            "encoding",
            "bg",
            "fg",
            "width",
            "height",
            "horizontal",
            "pointsize",
            "paper",
            "pagecentre",
            "print.it",
            "command",
            "colormodel",
            "useKerning",
            "fillOddEven",
        ],
    )?;
    let onefile = slots[1]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let family_name = slots[2]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| "Helvetica".to_string());
    let family = PostScriptFamily::parse(&family_name)
        .ok_or_else(|| EvalError::Condition(format!("unknown family '{family_name}'")))?;
    let mut admitted_fonts: Vec<PostScriptFamily> = Vec::new();
    if let Some(fonts_value) = slots[4].filter(|value| *value != ValueId::NIL) {
        match heap.object(fonts_value) {
            Some(RObject::String(names)) => {
                for name in names.clone() {
                    let name = interner.string_text(name).to_string();
                    if let Some(font_family) = PostScriptFamily::parse(&name) {
                        if font_family != family && !admitted_fonts.contains(&font_family) {
                            admitted_fonts.push(font_family);
                        }
                    } else {
                        return Err(EvalError::Condition(format!("unknown family '{name}'")).into());
                    }
                }
            }
            _ => {
                return Err(EvalError::TypeError("invalid 'fonts' parameter in postscript").into());
            }
        }
    }
    let color_arg = |slot: Option<ValueId>, default: r_graphics_engine::Color| match slot {
        None | Some(ValueId::NIL) => Ok(default),
        Some(value) => {
            let transparent = matches!(heap.object(value), Some(RObject::String(values))
                    if values.len() == 1 && interner.string_text(values[0]) == "transparent");
            if transparent {
                Ok(r_graphics_engine::Color {
                    r: 255,
                    g: 255,
                    b: 255,
                    a: 0,
                })
            } else {
                crate::drawing::resolve_rcolor(heap, interner, value, 0).ok_or_else(|| {
                    EvalError::Condition(
                        "invalid foreground/background color (postscript)".to_string(),
                    )
                })
            }
        }
    };
    let bg = color_arg(
        slots[6],
        r_graphics_engine::Color {
            r: 255,
            g: 255,
            b: 255,
            a: 0,
        },
    )?;
    let fg = color_arg(slots[7], r_graphics_engine::Color::BLACK)?;
    if fg.a == 0 {
        return Err(EvalError::Condition(
            "invalid foreground/background color (postscript)".to_string(),
        )
        .into());
    }
    let title = slots[3]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| "R Graphics Output".to_string());
    if title.bytes().any(|byte| byte < 32 || byte == 127) {
        return Err(EvalError::Condition(format!(
            "'title' argument \"{title}\" contains invalid characters"
        ))
        .into());
    }
    let print_it = slots[14]
        .map(|value| logical_or_na(heap, value).unwrap_or(false))
        .unwrap_or(false);
    let command = slots[15]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_default();
    if print_it && command.is_empty() {
        return Err(EvalError::Condition(
            "'postscript(print.it=TRUE)' used with an empty 'print' command".to_string(),
        )
        .into());
    }
    let paper_name = slots[12]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| "default".to_string());
    let paper = PostScriptPaper::parse(&paper_name).ok_or_else(|| {
        EvalError::Condition(format!("invalid page type '{paper_name}' (postscript)"))
    })?;
    let horizontal = slots[10]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let pagecentre = slots[13]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let colormodel_name = slots[16]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| "srgb".to_string());
    let colormodel = PostScriptColorModel::parse(&colormodel_name).ok_or_else(|| {
        EvalError::Condition(format!(
            "invalid colormodel '{colormodel_name}' (postscript)"
        ))
    })?;
    let use_kerning = slots[17]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let fill_odd_even = slots[18]
        .map(|value| logical_or_na(heap, value).unwrap_or(false))
        .unwrap_or(false);
    let filename = slots[0]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| if onefile { "Rplots.ps" } else { "Rplot%03d.ps" }.to_string());
    let mut width = slots[8]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0);
    let mut height = slots[9]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0);

    // devPS.c keeps the unrotated paper dimensions for DocumentMedia and the
    // landscape translation, then swaps the inch dimensions used to position
    // the drawing region.  `special` follows the requested region before that
    // swap; the other papers clamp omitted/oversized regions to paper - 0.5in.
    let (mut pagewidth, mut pageheight) = if paper == PostScriptPaper::Special {
        if horizontal {
            (height, width)
        } else {
            (width, height)
        }
    } else {
        paper.dimensions_inches()
    };
    let paper_width = ((72.0 * pagewidth) as i32) as f32;
    let paper_height = ((72.0 * pageheight) as i32) as f32;
    if horizontal {
        std::mem::swap(&mut pagewidth, &mut pageheight);
    }
    if paper != PostScriptPaper::Special {
        if width < 0.1 || width > pagewidth - 0.5 {
            width = pagewidth - 0.5;
        }
        if height < 0.1 || height > pageheight - 0.5 {
            height = pageheight - 0.5;
        }
    }
    let (xoff, yoff) = if pagecentre {
        ((pagewidth - width) / 2.0, (pageheight - height) / 2.0)
    } else {
        (0.0, 0.0)
    };
    let left = 72.0 * xoff;
    let bottom = 72.0 * yoff;
    let right = 72.0 * (xoff + width);
    let top = 72.0 * (yoff + height);
    let bounding_box = if horizontal {
        [bottom as f32, left as f32, top as f32, right as f32]
    } else {
        [left as f32, bottom as f32, right as f32, top as f32]
    };
    let device_width = width * 72.0;
    let device_height = height * 72.0;
    let max_point_size = (72.0 * pageheight.max(pagewidth)) as i32;
    heap.graphics.open_file_device(
        filename,
        device_width,
        device_height,
        DeviceKind::PostScript {
            family,
            fonts: admitted_fonts,
            horizontal,
            onefile,
            paper,
            pagecentre,
            colormodel,
            use_kerning,
            fill_odd_even,
            paper_width,
            paper_height,
            device_width: device_width as f32,
            device_height: device_height as f32,
            bounding_box,
            x_offset: left as f32,
            y_offset: bottom as f32,
            max_point_size,
            bg,
            fg,
            title,
        },
    );
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub fn encode_file_device(
    kind: DeviceKind,
    previous_pages: &[r_graphics_engine::Scene],
    scene: &r_graphics_engine::Scene,
) -> Result<Option<Vec<u8>>, String> {
    match kind {
        DeviceKind::Svg => Ok(Some(r_graphics_engine::scene_to_svg(scene).into_bytes())),
        DeviceKind::Png => render_scene_png(scene)
            .map(Some)
            .ok_or_else(|| "png rasterization failed".into()),
        DeviceKind::Pdf { discard: true, .. } => Ok(None),
        DeviceKind::Pdf { compress, .. } => {
            let mut bytes = Vec::new();
            let pages;
            let to_write = if previous_pages.is_empty() {
                std::slice::from_ref(scene)
            } else {
                pages = previous_pages
                    .iter()
                    .chain(std::iter::once(scene))
                    .cloned()
                    .collect::<Vec<_>>();
                &pages
            };
            r_graphics_engine::write_pdf_with_compression(to_write, &mut bytes, compress)
                .map_err(|error| error.to_string())?;
            Ok(Some(bytes))
        }
        DeviceKind::PostScript {
            family,
            fonts,
            horizontal,
            onefile,
            paper,
            colormodel,
            use_kerning,
            fill_odd_even,
            paper_width,
            paper_height,
            device_width,
            device_height,
            bounding_box,
            max_point_size,
            bg,
            title,
            ..
        } => {
            let pages;
            let to_write = if previous_pages.is_empty() {
                std::slice::from_ref(scene)
            } else {
                pages = previous_pages
                    .iter()
                    .chain(std::iter::once(scene))
                    .cloned()
                    .collect::<Vec<_>>();
                &pages
            };
            r_graphics_engine::ps::write_postscript(
                to_write,
                r_graphics_engine::ps::PostScriptOptions {
                    family,
                    fonts,
                    horizontal,
                    onefile,
                    paper: paper.name(),
                    colormodel,
                    use_kerning,
                    fill_odd_even,
                    paper_width,
                    paper_height,
                    device_width,
                    device_height,
                    bounding_box: Some(bounding_box),
                    max_point_size,
                    bg,
                    title,
                },
            )
            .map(Some)
            .map_err(|error| error.to_string())
        }
    }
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
        let bytes = encode_file_device(
            heap.graphics.device_kind.clone(),
            heap.graphics.file_pages(),
            heap.graphics.scene(),
        );
        // Device closure is a state transition even when serialization or
        // the output path fails — exactly as GNU's close-then-report
        // discipline. During host rendering this also hands the surface
        // back to the banked embedder device.
        heap.graphics.finish_file_device_close();
        if let Some(bytes) = bytes.map_err(EvalError::Condition)? {
            r_core::vfile::write_file(heap, &filename, &bytes)
                .map_err(|_| EvalError::TypeError("cannot open device file"))?;
        }
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Integer(vec![1])))
}

/// The active device number, including the temporary host capture device.
pub fn dev_cur_primitive(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let number = if heap.graphics.has_active_device() {
        2
    } else {
        1
    };
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Integer(vec![number])))
}

pub fn graphics_snapshot(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let mut bytes = Vec::new();
    r_graphics_engine::Scene::write_operations(
        heap.graphics.scene().dimensions(),
        heap.graphics.recorded_operations(),
        &mut bytes,
    )
    .map_err(|error| EvalError::Condition(error.to_string()))?;
    heap.check_allocation(bytes.len(), 1)?;
    let raw = heap.alloc(RObject::Raw(bytes));
    let mut result = heap.alloc(RObject::List(vec![raw]));
    if !heap.graphics.grid.commands.is_empty() {
        let mixed =
            heap.graphics.grid.drawing_operations != heap.graphics.recorded_operations().len();
        if mixed {
            let flag = heap.alloc(RObject::Logical(vec![1]));
            result = r_core::prim::copy_with_attrib(
                heap,
                interner,
                result,
                "rport.grid.incomplete",
                flag,
            )?;
        } else {
            let commands = heap.graphics.grid.commands.clone();
            let roots = heap.eval.eval_roots.frame();
            roots.protect(result);
            let mut tail = ValueId::NIL;
            for (kind, bytes) in commands.iter().rev() {
                let command = r_core::rbg1::decode_rds(heap, interner, bytes, ValueId::NIL)
                    .ok_or(EvalError::TypeError("invalid grid recording command"))?;
                roots.protect(command);
                let tag = heap.alloc(RObject::Symbol {
                    name: interner.intern_symbol(kind),
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                });
                tail = heap.alloc(RObject::Pairlist {
                    car: command,
                    cdr: tail,
                    tag,
                });
                roots.protect(tail);
            }
            result = r_core::prim::copy_with_attrib(
                heap,
                interner,
                result,
                "rport.grid.commands",
                tail,
            )?;
        }
    }
    Ok(result)
}

pub fn play_graphics_snapshot(
    heap: &mut Heap,
    interner: &SymbolInterner,
    recording: ValueId,
) -> EvalResult {
    use r_graphics_engine::{DrawOperation, Scene};

    let invalid = || EvalError::TypeError("invalid recorded plot");
    let Some(RObject::List(items)) = heap.object(recording) else {
        return Err(invalid().into());
    };
    let [raw] = items.as_slice() else {
        return Err(invalid().into());
    };
    let Some(RObject::Raw(bytes)) = heap.object(*raw) else {
        return Err(invalid().into());
    };
    heap.check_allocation(bytes.len(), 4)?;
    let scene = Scene::decode(bytes)
        .map_err(|error| EvalError::Condition(format!("invalid recorded plot: {error}")))?;
    if scene.dimensions() != heap.graphics.scene().dimensions()
        && matches!(heap.graphics.device_kind, DeviceKind::Pdf { .. })
        && r_core::attrib::get_attrib(heap, interner, recording, "rport.grid.incomplete").is_some()
    {
        return Err(EvalError::TypeError(
            "cannot resize a PDF grid recording without complete grid commands",
        )
        .into());
    }
    if matches!(scene.operations().first(), Some(DrawOperation::Clear(_))) {
        heap.graphics.clear_scene();
    }
    scene.replay_scaled(heap.graphics.scene_mut());
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use r_core::gnuser::{WireFormat, decode_rds, encode_rds};
    use r_core::graphics::state::{reconcile_file_device, suspend_file_device};
    use r_graphics_engine::{DrawOperation, RasterImage};

    #[test]
    fn host_surface_raster_recording_outlives_source_heap() {
        let image = RasterImage::new(1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let bytes = {
            let mut source = Heap::new();
            let mut symbols = SymbolInterner::new();
            let capture = suspend_file_device(&mut source);
            source.graphics.set_device_size(32.0, 32.0);
            source.graphics.clear_scene();
            source.graphics.scene_mut().push(DrawOperation::DrawImage {
                image: image.clone(),
                transform: [32.0, 0.0, 0.0, 16.0, 0.0, 0.0],
                interpolate: false,
            });

            let recording = graphics_snapshot(&mut source, &mut symbols).unwrap();
            let bytes = encode_rds(&source, &symbols, recording, WireFormat::Xdr, 3, &|_| None);
            assert!(reconcile_file_device(&mut source, capture).is_none());
            bytes
        };

        let mut target = Heap::new();
        let mut symbols = SymbolInterner::new();
        let capture = suspend_file_device(&mut target);
        target.graphics.set_device_size(64.0, 64.0);
        let (recording, consumed) =
            decode_rds(&mut target, &mut symbols, &bytes, ValueId::NIL, &|_| None).unwrap();
        assert_eq!(consumed, bytes.len());
        play_graphics_snapshot(&mut target, &symbols, recording).unwrap();

        let scene = target.graphics.host_surface_scene();
        assert_eq!(scene.dimensions(), (64, 64));
        assert!(scene.operations().contains(&DrawOperation::DrawImage {
            image,
            transform: [64.0, 0.0, 0.0, 32.0, 0.0, 0.0],
            interpolate: false,
        }));
        #[cfg(feature = "renderplot-device")]
        {
            let png = render_scene_png(scene).expect("replayed raster renders");
            let mut reader = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let image = reader.next_frame(&mut pixels).unwrap();
            assert_eq!((image.width, image.height), (64, 64));
            assert_eq!(image.color_type, png::ColorType::Rgba);
            for (y, color) in [(16, [255, 0, 0, 255]), (48, [0, 0, 255, 255])] {
                let start = (y * 64 + 32) * 4;
                assert_eq!(&pixels[start..start + 4], color);
            }
        }
        assert!(reconcile_file_device(&mut target, capture).is_none());
    }
}
