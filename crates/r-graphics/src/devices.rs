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

mod ink;
pub use r_graphics_engine::scene_to_svg;

/// Keep both base frames in sync with the session's numbered device
/// table. GNU updates .Devices in place, including saved aliases.
pub fn sync_device_bindings(heap: &mut Heap, interner: &mut SymbolInterner) {
    let current = interner.intern_string(heap.graphics.current_device_name());
    let device = heap.alloc(RObject::String(vec![current]));
    let names: Vec<_> = heap.graphics.device_names().collect();
    let initializing = heap.packages.device_list.is_none();
    let mut devices = heap.packages.device_list.unwrap_or(ValueId::NIL);
    let mut cursor = devices;
    let mut previous = ValueId::NIL;
    for name in names {
        let item = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        if let Some(RObject::Pairlist { car, cdr, .. }) = heap.object_mut(cursor) {
            *car = item;
            previous = cursor;
            cursor = *cdr;
        } else {
            let node = heap.alloc(RObject::Pairlist {
                car: item,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(previous) {
                *cdr = node;
            } else {
                devices = node;
            }
            previous = node;
            cursor = ValueId::NIL;
        }
    }
    heap.packages.device_list = Some(devices);
    for (name, value) in [(".Device", device), (".Devices", devices)] {
        let sym = interner.intern_symbol(name);
        for base in [heap.packages.base_env_id, heap.packages.base_namespace_id]
            .into_iter()
            .flatten()
        {
            if initializing {
                // Both bindings are initially writable even in sealed base.
                let _ = r_core::env::define_unlocked_internal(heap, base, sym, value);
            } else if name == ".Device" {
                let _ = r_core::env::mutate_binding_public(heap, base, sym, |binding| {
                    binding.value = value
                });
            }
        }
    }
}

fn check_device_binding(heap: &Heap, interner: &mut SymbolInterner) -> Result<(), RSignal> {
    let sym = interner.intern_symbol(".Device");
    if [heap.packages.base_env_id, heap.packages.base_namespace_id]
        .into_iter()
        .flatten()
        .any(|base| r_core::env::binding_is_locked(heap, base, sym))
    {
        return Err(
            EvalError::TypeError("cannot change value of locked binding for '.Device'").into(),
        );
    }
    Ok(())
}

/// The integer table consumed by grDevices::dev.capabilities. Report
/// what the portable writers can replay, including the absence of input
/// callbacks, even when GNU's corresponding driver supports more.
pub fn device_capabilities(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> EvalResult {
    ensure_page_device(heap, interner, caller_env)?;
    // Transparency and raster codes follow grDevices/src/devices.c.
    let (alpha, background, raster) = match heap.graphics.device_kind {
        DeviceKind::Pdf { .. } => (2, 3, 1),
        DeviceKind::PostScript { .. } => (1, 2, 3),
        DeviceKind::Svg => (1, 1, 1),
        DeviceKind::Png | DeviceKind::PngRaster { .. } if cfg!(feature = "renderplot-device") => {
            (2, 3, 2)
        }
        DeviceKind::Png | DeviceKind::PngRaster { .. } => (0, 0, 1),
    };
    let mut fields = Vec::with_capacity(14);
    for value in [alpha, background, raster, 1, 1] {
        fields.push(heap.alloc(RObject::Integer(vec![value])));
    }
    // Mouse down/move/up, keyboard and idle.
    fields.push(heap.alloc(RObject::Integer(vec![0; 5])));
    // No pattern, clip path, mask, compositing group, transformation,
    // path, glyph or variable font callbacks.
    for _ in 0..8 {
        fields.push(heap.alloc(RObject::Integer(vec![0])));
    }
    Ok(heap.alloc(RObject::List(fields)))
}

// The device's ask flag is shared with par("ask"). A newly opened
// device snapshots the option once. Switching back to a banked device
// restores its own flag instead of re-reading the session option.
fn set_ask(heap: &mut Heap, ask: bool) -> Result<(), RSignal> {
    use r_core::graphics::layout::ParValue;
    heap.graphics
        .apply("ask", &ParValue::Logical(vec![i32::from(ask)]))
        .map_err(|message| RSignal::error(EvalError::Condition(message)))?;
    Ok(())
}

fn initialize_device(heap: &mut Heap, interner: &mut SymbolInterner) -> Result<(), RSignal> {
    sync_device_bindings(heap, interner);
    if let Some((_, value)) = heap
        .eval
        .options
        .iter()
        .find(|(key, _)| key == "device.ask.default")
    {
        let ask = r_core::prim::scalar_as_logical(heap, interner, *value);
        if ask == r_core::object::NA_INTEGER {
            crate::par_specify::warn(
                heap,
                r#"invalid value for "device.ask.default", using FALSE"#.to_owned(),
            );
        } else if ask != 0 {
            set_ask(heap, true)?;
        }
    }
    Ok(())
}

/// grDevices/src/devices.c devsize. Opening the default device may
/// reenter R, so read its live drawable region only after startup.
pub fn device_size_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> EvalResult {
    ensure_page_device(heap, interner, caller_env)?;
    let (width, height) = heap.graphics.layout.device_size();
    Ok(heap.alloc(RObject::Real(vec![width.abs(), height.abs()])))
}

/// grDevices/src/stubs.c devAskNewPage. Resolve the current device after
/// forcing the argument, which can itself switch or close devices.
pub fn dev_ask_new_page(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    ask: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    ensure_page_device(heap, interner, caller_env)?;
    let old = heap.graphics.logical_override("ask");
    if ask != ValueId::NIL {
        let value = r_core::prim::scalar_as_logical(heap, interner, ask);
        if value == r_core::object::NA_INTEGER {
            return Err(EvalError::TypeError("invalid 'ask' argument").into());
        }
        set_ask(heap, value != 0)?;
    }
    heap.eval.visible = ask == ValueId::NIL;
    Ok(heap.alloc(RObject::Logical(vec![i32::from(old)])))
}

/// Activate the session surface for the portable default. Explicit
/// device options retain their own startup and failure semantics.
pub(crate) fn ensure_page_device(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    if heap.graphics.current_device_number() != 1 {
        return Ok(());
    }
    let value = heap
        .eval
        .options
        .iter()
        .find(|(name, _)| name == "device")
        .map(|(_, value)| *value);
    let portable = heap
        .packages
        .package_registry
        .get("grDevices")
        .and_then(|&ns| {
            r_core::env::lookup_in_frame(heap, ns, interner.intern_symbol(".rportDefaultDevice"))
        })
        .map(|binding| binding.value);
    let Some(value) = value.filter(|value| Some(*value) != portable) else {
        check_device_binding(heap, interner)?;
        heap.graphics.activate_default_surface();
        initialize_device(heap, interner)?;
        return Ok(());
    };
    let invalid =
        EvalError::TypeError("no active device and default getOption(\"device\") is invalid");
    if heap.eval.opening_default_device {
        return Err(invalid.into());
    }
    heap.eval.opening_default_device = true;
    let result = invoke_device_option(heap, interner, caller_env, value);
    heap.eval.opening_default_device = false;
    result?;
    if heap.graphics.current_device_number() == 1 {
        return Err(invalid.into());
    }
    Ok(())
}

fn invoke_device_option(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    value: ValueId,
) -> EvalResult {
    let missing = EvalError::TypeError("no active or default device");
    let env = heap.packages.global_env_id.unwrap_or(caller_env);
    let function = match heap.object(value) {
        Some(RObject::String(names)) if names.len() == 1 => {
            let name = interner.string_text(names[0]).to_owned();
            let symbol = interner.intern_symbol(&name);
            let (_, binding) =
                r_core::env::lookup(heap, env, symbol).ok_or_else(|| missing.clone())?;
            r_core::eval::force_if_promise(heap, interner, binding.value)?
        }
        _ => value,
    };
    if !matches!(
        heap.object(function),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Err(missing.into());
    }
    let roots = heap.eval.eval_roots.frame();
    let call = roots.protect(heap.alloc(RObject::Language {
        car: function,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    }));
    r_core::eval::eval(heap, interner, call, env)
}

/// Rasterize one recorded scene into PNG bytes — the Vello CPU renderer
/// replays operations exactly as the facade's headless pipeline does,
/// vector glyphs and all, no GPU anywhere in the chain.
pub fn render_scene_png(scene: &r_graphics_engine::Scene) -> Option<Vec<u8>> {
    render_png_at(scene, scene.dimensions())
}

#[cfg(feature = "renderplot-device")]
fn render_png_at(scene: &r_graphics_engine::Scene, (w, h): (u32, u32)) -> Option<Vec<u8>> {
    let mut renderer = r_device_android_headless::VelloRenderer::try_new(w, h).ok()?;
    scene.replay_scaled(&mut renderer);
    renderer.try_finish().ok()
}

#[cfg(not(feature = "renderplot-device"))]
fn render_png_at(_scene: &r_graphics_engine::Scene, _size: (u32, u32)) -> Option<Vec<u8>> {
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
        &["filename", "width", "height", "pointsize"],
    )?;
    let pointsize = slot_pointsize(heap, slots[3]);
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
    check_device_binding(heap, interner)?;
    heap.graphics.open_file_device(
        filename,
        width_in * 72.0,
        height_in * 72.0,
        r_core::graphics::state::DeviceKind::Svg,
    );
    initialize_device(heap, interner)?;
    heap.graphics.set_device_pointsize(pointsize);
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// grDevices:::.geometry. Retain the plot in device points, as on
/// Quartz, and replay once at the requested raster size on file close.
pub fn png_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use crate::par_specify::{as_real, rgbpar_name};
    use r_core::graphics::layout::ParValue;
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
    let filename = match slots[0] {
        None => "Rplot%03d.png".to_owned(),
        Some(v) => string_operand(heap, interner, v)
            .filter(|s| !s.is_empty() && r_core::prim::vector_length(heap, v) == Some(1))
            .ok_or(EvalError::TypeError(
                "'filename' must be a non-empty character string",
            ))?,
    };
    let dimension = |index: usize, name: &str| -> Result<f64, EvalError> {
        let n = slots[index].map_or(480., |v| as_real(heap, interner, v));
        if !n.is_finite() {
            return Err(EvalError::Condition(format!("invalid {name}")));
        }
        Ok(n)
    };
    let width = dimension(1, "width")?;
    let height = dimension(2, "height")?;
    let units = match slots[3] {
        None => "px".to_owned(),
        Some(v) if v == ValueId::NIL => "in".to_owned(),
        Some(v) => string_operand(heap, interner, v).ok_or(EvalError::TypeError(
            "'arg' must be NULL or a character vector",
        ))?,
    };
    let unit = ["in", "px", "cm", "mm"]
        .into_iter()
        .find(|name| !units.is_empty() && name.starts_with(&units))
        .ok_or(EvalError::TypeError(
            "'arg' should be one of “in”, “px”, “cm”, “mm”",
        ))?;
    let resolution = slots[6].map_or(f64::NAN, |v| as_real(heap, interner, v));
    if unit != "px" && resolution.is_nan() {
        return Err(EvalError::TypeError("'res' must be specified unless 'units = \"px\"'").into());
    }
    let dpi = if resolution.is_nan() { 72. } else { resolution };
    if !dpi.is_finite() || dpi <= 0. {
        return Err(EvalError::TypeError("invalid 'res' argument").into());
    }
    let pixels = match unit {
        "cm" => dpi / 2.54,
        "mm" => dpi / 25.4,
        "in" => dpi,
        _ => 1.,
    };
    let geometry = |n: f64, name: &str| -> Result<(u32, f64), EvalError> {
        let px = n * pixels;
        let points = px * 72. / dpi;
        if !(1.0..=f64::from(u32::MAX)).contains(&px)
            || !(0.0..=f64::from(u32::MAX)).contains(&points)
            || points == 0.
        {
            return Err(EvalError::Condition(format!("invalid '{name}' argument")));
        }
        Ok((px as u32, points))
    };
    let (w, wp) = geometry(width, "width")?;
    let (h, hp) = geometry(height, "height")?;
    let pointsize = slots[4].map_or(12., |v| as_real(heap, interner, v));
    if !pointsize.is_finite() || pointsize <= 0. {
        return Err(EvalError::TypeError("invalid 'pointsize' argument").into());
    }
    let bg = slots[5]
        .map(|v| rgbpar_name(heap, interner, v, "bg"))
        .transpose()?
        .unwrap_or_else(|| "white".to_owned());
    let kind = if dpi == 72. {
        DeviceKind::Png
    } else {
        DeviceKind::PngRaster {
            width: w,
            height: h,
        }
    };
    check_device_binding(heap, interner)?;
    heap.graphics.open_file_device(filename, wp, hp, kind);
    initialize_device(heap, interner)?;
    heap.graphics.set_device_pointsize(pointsize);
    heap.graphics
        .apply("bg", &ParValue::String(bg))
        .map_err(EvalError::Condition)?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// Capture par("bg") when a new page starts. A later par(bg=...)
/// applies to the next page, not to any of the retained ones.
pub(crate) fn clear_page(heap: &mut Heap) {
    let color = crate::axis::color_of_name(&crate::axis::par_text(heap, "bg", "white"));
    // Host surfaces share the SVG kind. Retain their white canvas for the
    // default transparent background, but honor an explicit page color.
    if matches!(heap.graphics.device_kind, DeviceKind::Svg)
        && (heap.graphics.device_file.is_some() || color.a == 0)
    {
        heap.graphics.clear_scene();
        return;
    }
    if matches!(heap.graphics.device_kind, DeviceKind::PostScript { .. })
        && !matches!(color.a, 0 | 255)
    {
        crate::par_specify::warn(
            heap,
            "semi-transparency is not supported on this device: reported only once per page".into(),
        );
    }
    heap.graphics.clear_scene_with_background(color);
}

/// Registered grDevices routines take positional arguments in devPS.c
/// order. Reorder already-forced values once, then share the complete
/// public constructors, including validation, device state and output.
pub fn vector_device_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    pdf: bool,
) -> EvalResult {
    // PDF passes the major/minor version separately. The public constructor
    // uses a single version slot, which the portable PDF 1.4 writer ignores.
    let order: &[usize] = if pdf {
        &[
            0, 6, 7, 9, 2, 11, 12, 13, 1, 3, 4, 5, 8, 10, 15, 16, 17, 18, 19, 20, 21, 22,
        ]
    } else {
        &[
            0, 10, 2, 14, 15, 3, 4, 5, 6, 7, 8, 9, 1, 11, 12, 13, 16, 17, 18,
        ]
    };
    let slots = order
        .iter()
        .map(|&index| values.get(index).copied())
        .collect::<Option<Vec<_>>>()
        .ok_or(EvalError::TypeError("invalid vector device arguments"))?;
    let slots: Vec<_> = slots.into_iter().map(Some).collect();
    if pdf {
        open_pdf(heap, interner, &slots)
    } else {
        open_postscript(heap, interner, &slots)
    }
}

/// pdf() — opens the vector document device exactly as GNU's pdf
/// device, the scene flushing as a PDF 1.4 document at dev.off.
pub fn pdf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut slots = r_core::prim::eval_matched_args_rooted(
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
        &roots,
    )?;
    ink::check_options(heap, interner, &mut slots[10..12]);
    open_pdf(heap, interner, &slots)
}

// GNU devPS.c opens the first PDF file before publishing the device,
// even with onefile=FALSE. Keep its template tied to the opening directory
// across setwd(), without treating percent signs in that directory as format
// directives. Every write still goes through the session's file policy.
fn open_pdf_file(heap: &mut Heap, template: String) -> Result<String, RSignal> {
    let first = expand_page_filename(&template, 1);
    let fail = || EvalError::Condition(format!("cannot open file '{first}'"));
    let directory = if std::path::Path::new(&first).is_absolute() {
        None
    } else if heap.io.browser_files_enabled {
        Some(r_core::vfile::browser_getwd(heap))
    } else if r_core::vfile::browser_bytes(heap, &first).is_some() {
        // A host session can also contain an exact-name virtual overlay.
        None
    } else if let Some(policy) = &heap.io.path_policy {
        // A relative-only grant must never be widened to an absolute grant.
        let path = policy.resolve(&first).map_err(|_| fail())?;
        policy
            .resolve(&path)
            .is_ok_and(|p| p == path)
            .then(|| policy.working_directory().to_owned())
    } else {
        // Unconfined native session fallback (matches GETWD when neither
        // `browser_files_enabled` nor `path_policy` is configured).
        Some(
            std::env::current_dir()
                .map_err(|_| fail())?
                .into_os_string()
                .into_string()
                .map_err(|_| fail())?,
        )
    };
    r_core::vfile::write_file(heap, &first, &[]).map_err(|_| fail())?;
    Ok(if let Some(directory) = directory {
        format!(
            "{}/{}",
            directory.trim_end_matches('/').replace('%', "%%"),
            template
        )
    } else {
        template
    })
}

fn open_pdf(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    slots: &[Option<ValueId>],
) -> EvalResult {
    let filename = slots[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "Rplots.pdf".to_string());
    let family = vector_family(heap, interner, slots[4])?;
    let use_kerning = slots[16]
        .and_then(|value| logical_or_na(heap, value))
        .unwrap_or(true);
    if let Some(fonts) = slots[6].filter(|value| *value != ValueId::NIL)
        && !matches!(heap.object(fonts), Some(RObject::String(_)))
    {
        return Err(EvalError::TypeError("invalid 'fonts' parameter in PDF").into());
    }
    let ink = ink::Ink::read(heap, interner, slots[10], slots[11], "pdf")?;
    let discard = slots[0] == Some(ValueId::NIL);
    // devPS.c: the PDF MediaBox is the whole sheet, while par("din")
    // measures only the drawable rectangle within that sheet.
    use r_graphics_engine::ps::PostScriptPaper;
    let mut width = device_number(heap, slots[1], 7.0);
    let mut height = device_number(heap, slots[2], 7.0);
    let mut paper = slots[8]
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_else(|| "special".to_owned());
    if matches!(paper.as_str(), "default" | "Default") {
        paper = heap
            .eval
            .options
            .iter()
            .find(|(name, _)| name == "papersize")
            .and_then(|(_, value)| string_operand(heap, interner, *value))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "a4".to_owned());
    }
    let (page_width, page_height) = match paper.as_str() {
        "special" => (width, height),
        "A4r" | "a4r" => {
            let (w, h) = PostScriptPaper::A4.dimensions_inches();
            (h, w)
        }
        "USr" | "usr" => (11.0, 8.5),
        name => PostScriptPaper::parse(name)
            .ok_or_else(|| EvalError::Condition(format!("invalid paper type '{name}' (pdf)")))?
            .dimensions_inches(),
    };
    if paper != "special" {
        fit_to_paper(&mut width, page_width);
        fit_to_paper(&mut height, page_height);
    }
    let centre = slots[13]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let (left, bottom) = if centre {
        ((page_width - width) * 36.0, (page_height - height) * 36.0)
    } else {
        (0.0, 0.0)
    };
    let media_width = (72.0 * page_width).trunc();
    let media_height = (72.0 * page_height).trunc();
    let compress = slots[18]
        .filter(|&value| matches!(heap.object(value), Some(RObject::Logical(v)) if v.len() == 1))
        .map(|value| {
            logical_or_na(heap, value)
                .ok_or(EvalError::TypeError("invalid value of 'useCompression'"))
        })
        .transpose()?
        .unwrap_or(true);
    let onefile = slots[3]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    use r_graphics_engine::PdfColorModel;
    let colormodel = match slots[14]
        .and_then(|v| string_operand(heap, interner, v))
        .as_deref()
    {
        Some("gray" | "grey") => PdfColorModel::Gray,
        Some("cmyk") => PdfColorModel::Cmyk,
        _ => PdfColorModel::Rgb,
    };
    let pointsize = vector_pointsize(heap, slots[12], media_width.max(media_height));
    check_device_binding(heap, interner)?;
    let filename = if discard {
        filename
    } else {
        open_pdf_file(heap, filename)?
    };
    heap.graphics.open_file_device(
        filename,
        media_width,
        media_height,
        DeviceKind::Pdf {
            colormodel,
            family,
            use_kerning,
            compress,
            discard,
            onefile,
        },
    );
    heap.graphics
        .layout
        .set_pdf_region(left, bottom, width * 72.0, height * 72.0);
    ink.install(heap)?;
    initialize_device(heap, interner)?;
    heap.graphics.set_device_pointsize(pointsize);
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
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut slots = r_core::prim::eval_matched_args_rooted(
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
        &roots,
    )?;
    ink::check_options(heap, interner, &mut slots[6..8]);
    open_postscript(heap, interner, &slots)
}

fn open_postscript(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    slots: &[Option<ValueId>],
) -> EvalResult {
    use r_graphics_engine::afm::PostScriptFamily;
    use r_graphics_engine::ps::{PostScriptColorModel, PostScriptPaper};
    let onefile = slots[1]
        .map(|value| logical_or_na(heap, value).unwrap_or(true))
        .unwrap_or(true);
    let family_name = vector_family(heap, interner, slots[2])?;
    let mut family_names = vec![family_name.clone()];
    let family = PostScriptFamily::parse(&family_name)
        .ok_or_else(|| EvalError::Condition(format!("unknown family '{family_name}'")))?;
    let mut admitted_fonts: Vec<PostScriptFamily> = Vec::new();
    if let Some(fonts_value) = slots[4].filter(|value| *value != ValueId::NIL) {
        match heap.object(fonts_value) {
            Some(RObject::String(names)) => {
                for name in names.clone() {
                    let name = interner.string_text(name).to_string();
                    if let Some(font_family) = PostScriptFamily::parse(&name) {
                        family_names.push(name);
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
    let ink = ink::Ink::read(heap, interner, slots[6], slots[7], "postscript")?;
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
    // devPS.c PostScriptSetCol falls through to ordinary device RGB
    // with the gray optimization for an unrecognized model.
    let colormodel =
        PostScriptColorModel::parse(&colormodel_name).unwrap_or(PostScriptColorModel::Rgb);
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
        fit_to_paper(&mut width, pagewidth);
        fit_to_paper(&mut height, pageheight);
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
    let ps_pointsize = vector_pointsize(heap, slots[11], f64::from(max_point_size));
    check_device_binding(heap, interner)?;
    heap.graphics.open_file_device(
        filename,
        device_width,
        device_height,
        DeviceKind::PostScript {
            family,
            family_names,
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
            bg: ink.bg,
            fg: ink.fg,
            title,
        },
    );
    ink.install(heap)?;
    initialize_device(heap, interner)?;
    heap.graphics.set_device_pointsize(ps_pointsize);
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn vector_family(
    heap: &Heap,
    interner: &SymbolInterner,
    slot: Option<ValueId>,
) -> Result<String, EvalError> {
    let Some(value) = slot else {
        return Ok("Helvetica".to_owned());
    };
    let Some(RObject::String(names)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid 'family' argument"));
    };
    let [name] = names.as_slice() else {
        return Err(EvalError::TypeError("invalid 'family' argument"));
    };
    let name = interner.string_text(*name);
    if name != "Japan1" && r_graphics_engine::afm::PostScriptFamily::parse(name).is_none() {
        return Err(EvalError::Condition(format!("unknown family '{name}'")));
    }
    Ok(name.to_owned())
}

fn device_number(heap: &Heap, slot: Option<ValueId>, default: f64) -> f64 {
    slot.and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(default)
}

/// Fixed paper reserves a quarter inch on each edge for both vector drivers.
fn fit_to_paper(length: &mut f64, page: f64) {
    if *length < 0.1 || *length > page - 0.5 {
        *length = page - 0.5;
    }
}

/// Both vector drivers floor ps before applying the minimum and then the
/// paper-dependent upper limit. Ordered comparisons preserve missing ps.
fn vector_pointsize(heap: &Heap, slot: Option<ValueId>, maximum: f64) -> f64 {
    let mut ps = device_number(heap, slot, 12.0).floor();
    if ps < 6.0 {
        ps = 6.0;
    }
    if ps > maximum {
        ps = maximum;
    }
    ps
}

/// A device constructor's `pointsize` argument (default 12).
fn slot_pointsize(heap: &Heap, slot: Option<ValueId>) -> f64 {
    slot.and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(12.0)
}

/// C's `snprintf(buf, filename, page)` for a device file template: the
/// first `%d`/`%i`/`%0Nd`/`%Nd` conversion takes the page number and
/// `%%` collapses to `%`.
pub fn expand_page_filename(template: &str, page: usize) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    let mut used = false;
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        if chars.peek() == Some(&'%') {
            chars.next();
            out.push('%');
            continue;
        }
        let mut spec = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() || c == '-' {
                spec.push(c);
                chars.next();
            } else {
                break;
            }
        }
        match chars.peek() {
            Some('d' | 'i') if !used => {
                chars.next();
                used = true;
                let zero = spec.starts_with('0');
                let left = spec.starts_with('-');
                // A filename conversion must not allocate padding outside
                // the bounded path buffer supported by device drivers.
                let width = spec
                    .trim_start_matches(['0', '-'])
                    .parse::<usize>()
                    .unwrap_or(0)
                    .min(4096);
                let digits = page.to_string();
                if left {
                    out.push_str(&format!("{digits:<width$}"));
                } else if zero {
                    out.push_str(&format!("{digits:0>width$}"));
                } else {
                    out.push_str(&format!("{digits:>width$}"));
                }
            }
            _ => {
                out.push('%');
                out.push_str(&spec);
            }
        }
    }
    out
}

/// Whether a template carries a page-number conversion.
fn has_page_conversion(template: &str) -> bool {
    expand_page_filename(template, 1) != expand_page_filename(template, 2)
}

/// Serialize and write one closing file device exactly as GNU's
/// per-device page discipline: raster/SVG devices write one file per
/// page (%d-expanded; a plain name is overwritten by each page and only
/// written once a page exists), PDF/PostScript collect pages into the
/// page-1 expansion unless `onefile = FALSE`.
pub fn write_device_output(
    heap: &mut Heap,
    file: &str,
    kind: DeviceKind,
    pages: &[r_graphics_engine::Scene],
    scene: &r_graphics_engine::Scene,
) -> Result<(), RSignal> {
    // The device has already been detached. Keep its recording charged
    // until all pages have been serialized, including on an implicit close.
    let recording = pages.iter().fold(scene.retained_bytes(), |total, page| {
        total
            .saturating_add(size_of::<r_graphics_engine::Scene>())
            .saturating_add(page.retained_bytes())
    });
    let _recording = heap.reserve_workspace(recording)?;
    let write = |heap: &mut Heap, name: &str, bytes: Vec<u8>| -> Result<(), RSignal> {
        // The encoder has finished. Its output is still live when a
        // browser write copies the bytes into the virtual file store.
        let _output = heap.reserve_workspace(bytes.capacity())?;
        let _copy = if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(name) {
            Some(heap.reserve_workspace(bytes.len())?)
        } else {
            None
        };
        r_core::vfile::write_file(heap, name, &bytes)
            .map_err(|_| RSignal::from(EvalError::TypeError("cannot open device file")))
    };
    // The in-progress scene becomes the final page only after its first
    // drawing operation. Borrow banked pages, including on implicit close.
    let current = (!scene.operations().is_empty()).then_some(scene);
    let all = pages.iter().chain(current);
    match &kind {
        DeviceKind::Png | DeviceKind::PngRaster { .. } | DeviceKind::Svg => {
            let numbered = has_page_conversion(file);
            let count = pages.len() + usize::from(current.is_some());
            for (index, page) in all.enumerate() {
                if !numbered && index + 1 < count {
                    continue;
                }
                #[cfg(feature = "renderplot-device")]
                let canvas = if let Some((width, height)) = png_dimensions(&kind, page) {
                    let workspace =
                        r_device_android_headless::VelloRenderer::workspace_bytes(width, height)
                            .map_err(EvalError::Condition)?;
                    Some(heap.reserve_workspace(workspace)?)
                } else {
                    None
                };
                let encoded =
                    encode_file_device(kind.clone(), &[], page).map_err(EvalError::Condition)?;
                #[cfg(feature = "renderplot-device")]
                drop(canvas);
                if let Some(bytes) = encoded {
                    write(heap, &expand_page_filename(file, index + 1), bytes)?;
                }
            }
        }
        DeviceKind::Pdf {
            onefile: false,
            discard: false,
            ..
        }
        | DeviceKind::PostScript { onefile: false, .. }
            if current.is_some()
                || !pages.is_empty()
                || matches!(kind, DeviceKind::PostScript { .. }) =>
        {
            for (index, page) in all.enumerate() {
                if let Some(bytes) =
                    encode_file_device(kind.clone(), &[], page).map_err(EvalError::Condition)?
                {
                    write(heap, &expand_page_filename(file, index + 1), bytes)?;
                }
            }
        }
        _ => {
            let (last, previous) = if let Some(last) = current {
                (last, pages)
            } else {
                pages.split_last().unwrap_or((scene, &[]))
            };
            // Multi-page PDF/PostScript encoders build a contiguous slice of
            // pages before writing; admit that temporary copy when present.
            let pages_copy = if !previous.is_empty()
                && matches!(
                    kind,
                    DeviceKind::Pdf { discard: false, .. } | DeviceKind::PostScript { .. }
                ) {
                let copy_bytes =
                    previous
                        .iter()
                        .chain(std::iter::once(last))
                        .fold(0usize, |total, page| {
                            total
                                .saturating_add(size_of::<r_graphics_engine::Scene>())
                                .saturating_add(page.retained_bytes())
                        });
                Some(heap.reserve_workspace(copy_bytes)?)
            } else {
                None
            };
            let encoded = encode_file_device(kind, previous, last).map_err(EvalError::Condition)?;
            drop(pages_copy);
            if let Some(bytes) = encoded {
                write(heap, &expand_page_filename(file, 1), bytes)?;
            }
        }
    }
    Ok(())
}

#[cfg(feature = "renderplot-device")]
fn png_dimensions(kind: &DeviceKind, scene: &r_graphics_engine::Scene) -> Option<(u32, u32)> {
    match *kind {
        DeviceKind::Png => Some(scene.dimensions()),
        DeviceKind::PngRaster { width, height } => Some((width, height)),
        _ => None,
    }
}

pub fn encode_file_device(
    kind: DeviceKind,
    previous_pages: &[r_graphics_engine::Scene],
    scene: &r_graphics_engine::Scene,
) -> Result<Option<Vec<u8>>, String> {
    match kind {
        DeviceKind::Svg => Ok(Some(r_graphics_engine::scene_to_svg(scene).into_bytes())),
        DeviceKind::PngRaster { width, height } => render_png_at(scene, (width, height))
            .map(Some)
            .ok_or_else(|| "png rasterization failed".into()),
        DeviceKind::Png => render_scene_png(scene)
            .map(Some)
            .ok_or_else(|| "png rasterization failed".into()),
        DeviceKind::Pdf { discard: true, .. } => Ok(None),
        DeviceKind::Pdf {
            colormodel,
            compress,
            family,
            use_kerning,
            ..
        } => {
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
            let selected = if family == "Japan1" {
                r_graphics_engine::PdfFamily::Japan1(r_core::unicode_width::display_width)
            } else {
                let family = r_graphics_engine::afm::PostScriptFamily::parse(&family)
                    .ok_or_else(|| format!("unknown family '{family}'"))?;
                r_graphics_engine::PdfFamily::Type1(family)
            };
            r_graphics_engine::write_device_pdf_with_model(
                to_write,
                &mut bytes,
                compress,
                selected,
                use_kerning,
                colormodel,
            )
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
    check_device_binding(heap, interner)?;
    if which >= 2
        && heap.graphics.device_number_open(which as usize)
        && let Some((file, kind, pages, scene)) =
            heap.graphics.take_device_render_parts(which as usize)
    {
        // Device closure is a state transition even when serialization
        // or the output path fails — exactly as GNU's close-then-report
        // discipline. During host rendering this also hands the surface
        // back to the banked embedder device.
        let state_close = heap.graphics.finish_device_close(which as usize);
        sync_device_bindings(heap, interner);
        write_device_output(heap, &file, kind, &pages, &scene)?;
        heap.eval.visible = true;
        return device_number_value(heap, interner, state_close);
    }
    let current = heap.graphics.finish_device_close(which as usize);
    sync_device_bindings(heap, interner);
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
    let number = heap.graphics.current_device_number();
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
    check_device_binding(heap, interner)?;
    let selected = heap.graphics.select_device(which as usize);
    sync_device_bindings(heap, interner);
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
    let command_count = heap.graphics.grid.recorded_commands().len();
    if command_count != 0 {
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
            let roots = heap.eval.eval_roots.frame();
            roots.protect(result);
            let mut tail = ValueId::NIL;
            for index in (0..command_count).rev() {
                let entry = heap.graphics.grid.recorded_commands()[index].clone();
                let command = r_core::rbg1::decode_rds(heap, interner, &entry.bytes, ValueId::NIL)
                    .ok_or(EvalError::TypeError("invalid grid recording command"))?;
                roots.protect(command);
                let tag = heap.alloc(RObject::Symbol {
                    name: interner.intern_symbol(&entry.kind),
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

    fn collect_with_roots(heap: &mut Heap, extra: &[ValueId]) {
        r_core::gc::collect(
            heap,
            &r_core::gc::RootSet {
                stack: &r_core::roots::RootStack::new(),
                table: &r_core::roots::RootTable::new(),
                extra,
            },
        );
    }

    #[cfg(feature = "renderplot-device")]
    #[test]
    fn png_raster_size_does_not_change_logical_coordinates_or_background() {
        use r_graphics_engine::{Color, Path, Scene};
        let mut scene = Scene::new(72, 36);
        scene.push(DrawOperation::Clear(Color::BLUE));
        scene.push(DrawOperation::Path(
            Path::rect(40., 0., 32., 36.).with_fill(Color::WHITE),
        ));
        let bytes = encode_file_device(
            DeviceKind::PngRaster {
                width: 144,
                height: 72,
            },
            &[],
            &scene,
        )
        .unwrap()
        .unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (144, 72));
        for (x, color) in [(50, [0, 0, 255, 255]), (130, [255, 255, 255, 255])] {
            let start = (50 * 144 + x) * 4;
            assert_eq!(&pixels[start..start + 4], color);
        }
    }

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
            collect_with_roots(&mut source, &[recording]);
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
        collect_with_roots(&mut target, &[recording]);
        play_graphics_snapshot(&mut target, &symbols, recording).unwrap();
        collect_with_roots(&mut target, &[]);
        assert!(!target.is_live(recording));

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
