//! Graphics devices and scene rendering handoff — SVG, PNG, PDF, device
//! closure, and current-device queries. The primitives correspond to GNU
//! grDevices device entry points; rendering itself is delegated to the
//! separate r-graphics-engine crate.

use r_core::eval::{EvalError, EvalResult, RSignal};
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

/// GNU's .Devices synchronization exactly as devices.c arranges — the
/// base binding mirrors the numbered device table: "null device" at
/// device 1, the driver name while a device is open, and the empty
/// string tombstone once it closes. Every open and close path rewrites
/// the binding so R-level readers exactly as grid's .onUnload lattice
/// see the live table.
pub fn sync_devices_variable(heap: &mut Heap, interner: &mut SymbolInterner) {
    let size = heap.graphics.device_table_size().max(1);
    let mut entries = Vec::with_capacity(size);
    for number in 1..=size {
        let name = heap.graphics.device_table_entry_name(number);
        entries.push(heap.alloc(RObject::String(vec![interner.intern_string(name)])));
    }
    let list = heap.alloc(RObject::List(entries));
    if let Some(base) = heap.packages.base_env_id {
        let sym = interner.intern_symbol(".Devices");
        let _ = r_core::env::define(heap, base, sym, list);
    }
}

/// GNU's GEcurrentDevice lattice exactly as devices.c arranges — a
/// graphics operation with no open device evaluates the device option:
/// a string names the function the global search path resolves, a
/// closure answers the call itself, and when the evaluation still
/// leaves no device open the operation fails exactly as
/// "no active device and default getOption(\"device\") is invalid".
/// An unset option reads as the batch default exactly as grDevices'
/// .onLoad seeds it — pdf in a non-interactive session.
pub fn ensure_device(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Result<(), r_core::eval::RSignal> {
    use r_core::eval::{EvalError, eval};
    if heap.graphics.has_active_device() {
        return Ok(());
    }
    let option = heap
        .eval
        .options
        .iter()
        .find(|(name, _)| name == "device")
        .map(|(_, value)| *value);
    let global = heap
        .packages
        .global_env_id
        .unwrap_or(ValueId::BASE_ENV);
    let outcome = match option.map(|v| heap.object(v).cloned()) {
        Some(Some(RObject::String(names))) if !names.is_empty() => {
            let sym = interner.intern_symbol(&interner.string_text(names[0]).to_string());
            let head = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: head,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            eval(heap, interner, call, global).map(|_| ())
        }
        Some(Some(RObject::Closure { .. })) => {
            let fun = option.unwrap();
            let call = heap.alloc(RObject::Language {
                car: fun,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            eval(heap, interner, call, global).map(|_| ())
        }
        None => {
            // GNU's batch default exactly as grDevices:::.onLoad seeds
            // device=pdf — an unset option reads as the pdf device.
            let sym = interner.intern_symbol("pdf");
            let head = heap.alloc(RObject::Symbol {
                name: sym,
                value: ValueId::NIL,
                internal: ValueId::NIL,
            });
            let call = heap.alloc(RObject::Language {
                car: head,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            eval(heap, interner, call, global).map(|_| ())
        }
        _ => Err(r_core::eval::RSignal::from(EvalError::Condition(
            "no active or default device".to_string(),
        ))),
    };
    outcome?;
    if !heap.graphics.has_active_device() {
        return Err(r_core::eval::RSignal::from(EvalError::Condition(
            "no active device and default getOption(\"device\") is invalid".to_string(),
        )));
    }
    Ok(())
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
    sync_devices_variable(heap, interner);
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
    sync_devices_variable(heap, interner);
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
    sync_devices_variable(heap, interner);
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
    sync_devices_variable(heap, interner);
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

/// GNU's dev number as a named integer exactly as grDevices' R-level
/// device functions arrange it: the value is the device number and the
/// names attribute the driver name read through .Devices.
fn device_number_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    number: usize,
) -> EvalResult {
    let value = heap.alloc(RObject::Integer(vec![number as i32]));
    let name = heap.alloc(RObject::String(vec![
        interner.intern_string(heap.graphics.device_number_name(number)),
    ]));
    r_core::prim::copy_with_attrib(heap, interner, value, "names", name).map_err(RSignal::from)
}

/// dev.off(which = dev.cur()) exactly as grDevices' R-level wrapper
/// composes it: device 1 errors before any close, invalid or idle
/// numbers close nothing silently, and the value is the new dev.cur()
/// — visibly, so a top-level dev.off() auto-prints exactly as GNU's.
/// The close itself flushes the device's pending output to its file
/// exactly as GNU's dev->close discipline, whether the closed device
/// was current or idle.
pub fn dev_off_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let which = if matches!(heap.object(args), Some(RObject::Pairlist { .. })) {
        let operands = r_core::prim::eval_args(heap, interner, args, caller_env, 1)?;
        reals_of_value(heap, operands[0])
            .ok()
            .and_then(|values| values.first().copied())
            .map(|value| value as i32)
            .unwrap_or(r_core::object::NA_INTEGER)
    } else {
        heap.graphics.current_device_number() as i32
    };
    if which == 1 {
        return Err(EvalError::Condition(
            "cannot shut down device 1 (the null device)".to_string(),
        )
        .into());
    }
    if which >= 2
        && heap.graphics.device_number_open(which as usize)
        && let Some((file, kind, pages, scene)) = heap.graphics.device_render_parts(which as usize)
    {
        let bytes = encode_file_device(kind, &pages, &scene);
        // Device closure is a state transition even when serialization
        // or the output path fails — exactly as GNU's close-then-report
        // discipline. During host rendering this also hands the surface
        // back to the banked embedder device.
        let state_close = heap.graphics.finish_device_close(which as usize);
        if let Some(bytes) = bytes.map_err(EvalError::Condition)? {
            r_core::vfile::write_file(heap, &file, &bytes)
                .map_err(|_| EvalError::TypeError("cannot open device file"))?;
        }
        sync_devices_variable(heap, interner);
        heap.eval.visible = true;
        return device_number_value(heap, interner, state_close);
    }
    let current = heap.graphics.finish_device_close(which as usize);
    sync_devices_variable(heap, interner);
    heap.eval.visible = true;
    device_number_value(heap, interner, current)
}

/// dev.cur() exactly as grDevices' R-level wrapper composes it: the
/// current device number named by its driver — the null device answers
/// device 1 exactly as GNU's ever-open slot zero.
pub fn dev_cur_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let current = heap.graphics.current_device_number();
    // The embedder-owned surface is a temporary capture device while a
    // host render boundary is active. It does not persist in the numbered
    // file-device table, but device 1 is still GNU's null device; exposing
    // the surface as device 2 is what lets the public dev.control(),
    // recordPlot(), and replayPlot() lattice treat host capture as a real
    // active device during the evaluation.
    let number = if current == 1 && heap.graphics.has_active_device() {
        2
    } else {
        current
    };
    heap.eval.visible = true;
    device_number_value(heap, interner, number)
}

/// The integer device number one `which` operand coerces to exactly as
/// the R-level wrappers arrange through as.integer — NA errors on the
/// selection entries before any scan, matching the .External arity
/// validation GNU's devices.c performs.
fn eval_which_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<Option<i32>, RSignal> {
    if !matches!(heap.object(args), Some(RObject::Pairlist { .. })) {
        return Ok(None);
    }
    let operands = r_core::prim::eval_args(heap, interner, args, caller_env, 1)?;
    let number = reals_of_value(heap, operands[0])
        .ok()
        .and_then(|values| values.first().copied())
        .map(|value| value as i32)
        .unwrap_or(r_core::object::NA_INTEGER);
    Ok(Some(number))
}

/// dev.set(which = dev.next()) exactly as grDevices' R-level wrapper
/// composes it: invalid or idle numbers fall through GNU's forward wrap
/// scan rather than erroring, and the value is the selected device.
pub fn dev_set_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let which = match eval_which_operand(heap, interner, args, caller_env)? {
        Some(number) => number,
        None => {
            let current = heap.graphics.current_device_number();
            heap.graphics.scan_next_device(current) as i32
        }
    };
    if which == r_core::object::NA_INTEGER {
        return Err(EvalError::Condition("NA argument is invalid".to_string()).into());
    }
    let selected = heap.graphics.select_device(which as usize);
    heap.eval.visible = true;
    device_number_value(heap, interner, selected)
}

/// dev.list() exactly as grDevices' R-level wrapper composes it: the
/// open file-device numbers in slot order named by driver, NULL when
/// only the null device remains.
pub fn dev_list_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let numbers = heap.graphics.open_file_device_numbers();
    heap.eval.visible = true;
    if numbers.is_empty() {
        return Ok(ValueId::NIL);
    }
    let values = heap.alloc(RObject::Integer(
        numbers.iter().map(|&number| number as i32).collect(),
    ));
    let names = heap.alloc(RObject::String(
        numbers
            .iter()
            .map(|&number| interner.intern_string(heap.graphics.device_number_name(number)))
            .collect(),
    ));
    r_core::prim::copy_with_attrib(heap, interner, values, "names", names).map_err(RSignal::from)
}

/// dev.next/dev.prev exactly as grDevices' R-level wrappers compose
/// them: GNU's wrap scans over the open device numbers, the null device
/// answering only when no file device is open at all.
pub fn dev_next_prev_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    forward: bool,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let which = match eval_which_operand(heap, interner, args, caller_env)? {
        Some(number) => number,
        None => heap.graphics.current_device_number() as i32,
    };
    if which == r_core::object::NA_INTEGER {
        return Err(EvalError::Condition("NA argument is invalid".to_string()).into());
    }
    let scanned = if forward {
        heap.graphics.scan_next_device(which as usize)
    } else {
        heap.graphics.scan_prev_device(which as usize)
    };
    heap.eval.visible = true;
    device_number_value(heap, interner, scanned)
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
