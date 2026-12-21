use super::*;

/// GNU's save-image wire arrangement exactly: a format magic line then
/// one serialization item — the pairlist of bindings, names riding the
/// tags and values the cars exactly as GNU's SaveToConn arranges.
fn gnu_encode_save(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bindings: &[(String, ValueId)],
    ascii: bool,
    version: u32,
) -> Result<Vec<u8>, RSignal> {
    // Build the binding chain in reverse so the first name heads it.
    let mut chain = ValueId::NIL;
    for (name, value) in bindings.iter().rev() {
        let sym = interner.intern_symbol(name);
        let sym_obj = heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::UNBOUND,
            internal: ValueId::NIL,
        });
        chain = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: chain,
            tag: sym_obj,
        });
    }
    encode_workspace(heap, interner, chain, ascii, version)
}

fn encode_workspace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    ascii: bool,
    version: u32,
) -> Result<Vec<u8>, RSignal> {
    let (magic, format) = if ascii {
        ("RDA", r_core::gnuser::WireFormat::Ascii)
    } else {
        ("RDX", r_core::gnuser::WireFormat::Xdr)
    };
    let mut bytes = format!("{magic}{version}\n").into_bytes();
    bytes.extend(r_core::gnuser::encode_public(
        heap,
        interner,
        value,
        format,
        version,
        &gnu_prim_name,
        ValueId::NIL,
    )?);
    Ok(bytes)
}

// The compiler's save/load entry points transport an arbitrary R object
// under a workspace header. They neither enumerate nor install bindings.
pub(super) fn compiler_save(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = eval_args_rooted(heap, interner, args, caller_env, 4, &roots)?;
    let path = string_operand(heap, interner, values[1])
        .filter(|s| !s.is_empty() && s != "\0NA")
        .ok_or(EvalError::TypeError("'file' must be non-empty string"))?;
    let Some(RObject::Logical(flags)) = heap.object(values[2]) else {
        return Err(EvalError::TypeError("'ascii' must be logical").into());
    };
    let ascii = flags.first().is_some_and(|&flag| flag != 0);
    let version = if values[3] == ValueId::NIL {
        default_version(heap, true)
    } else {
        match first_as_integer(heap, values[3]) {
            n @ (2 | 3) => n as u32,
            n if n > 0 => {
                return Err(EvalError::Condition(format!("version {n} not supported")).into());
            }
            _ => return Err(EvalError::TypeError("invalid 'version' argument").into()),
        }
    };
    let bytes = encode_workspace(heap, interner, values[0], ascii, version)?;
    r_core::vfile::write_file(heap, &path, &bytes)
        .map_err(|_| EvalError::TypeError("unable to open 'file'"))?;
    Ok(ValueId::NIL)
}

pub(super) fn compiler_load(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let file = eval_args(heap, interner, args, caller_env, 1)?[0];
    let path = string_operand(heap, interner, file)
        .filter(|s| !s.is_empty() && s != "\0NA")
        .ok_or(EvalError::TypeError("bad file name"))?;
    let refused = |_| EvalError::TypeError("unable to open 'file'");
    let len = r_core::vfile::file_len(heap, &path).map_err(refused)?;
    heap.check_allocation(len, 1)?;
    let _input = heap.reserve_workspace(len)?;
    let bytes = r_core::vfile::read_file_at(heap, &path, 0, len).map_err(refused)?;
    let frame = decode_workspace(heap, interner, &bytes, true)?;
    finish_frame(heap, interner, frame, caller_env)
}

/// GNU reads the defaults once on first use. Keep that cache per R session,
/// including changes made with Sys.setenv before the first save.
fn default_version(heap: &mut Heap, workspace: bool) -> u32 {
    let (key, cached) = if workspace {
        ("R_DEFAULT_SAVE_VERSION", heap.io.save_version)
    } else {
        ("R_DEFAULT_SERIALIZE_VERSION", heap.io.serialize_version)
    };
    if let Some(v) = cached {
        return v;
    }
    let version = match heap.io.environment_value(key).as_deref().map(str::trim) {
        Some("2") => 2,
        _ => 3,
    };
    if workspace {
        heap.io.save_version = Some(version)
    } else {
        heap.io.serialize_version = Some(version)
    }
    version
}

/// Both .Internal(save()) and .Internal(saveToConn()) take six evaluated
/// arguments. The stock R wrapper owns the NSE, defaults, precheck and codec.
pub fn save_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = eval_args_rooted(heap, interner, args, caller_env, 6, &roots)?;
    let [list, file, ascii, version, envir, force] = values[..] else {
        unreachable!()
    };
    if !matches!(heap.object(list), Some(RObject::String(_))) {
        return Err(EvalError::TypeError("first argument must be a character vector").into());
    }
    let ascii = coerce_logical_scalar(heap, ascii)?
        .ok_or(EvalError::TypeError("NA in coercion to boolean"))?;
    let version = if version == ValueId::NIL {
        default_version(heap, true)
    } else {
        let parsed = match heap.object(version) {
            Some(RObject::Integer(v)) => v.first().copied(),
            Some(RObject::Real(v)) => v.first().map(|n| *n as i32),
            _ => None,
        };
        match parsed {
            Some(n @ (2 | 3)) => n as u32,
            Some(n) if n > 0 => {
                return Err(EvalError::Condition(format!("version {n} not supported")).into());
            }
            _ => return Err(EvalError::TypeError("invalid 'version' argument").into()),
        }
    };
    let force = coerce_logical_scalar(heap, force)?
        .ok_or(EvalError::TypeError("invalid 'eval.promises' argument"))?;
    let names = string_vec(heap, interner, list);
    let mut bindings = Vec::with_capacity(names.len());
    for name in names {
        let sym = interner.intern_symbol(&name);
        let (_, binding) = r_core::env::lookup(heap, envir, sym)
            .ok_or_else(|| EvalError::UnboundVariable(name.clone()))?;
        let value = if force {
            force_if_promise(heap, interner, binding.value)?
        } else {
            binding.value
        };
        roots.protect(value);
        bindings.push((name, value));
    }
    let bytes = gnu_encode_save(heap, interner, &bindings, ascii, version)?;
    connection_write(heap, interner, file, &bytes)?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn decode_workspace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    file: bool,
) -> Result<r_core::gnuser::DecodedFrame, EvalError> {
    if !matches!(
        bytes,
        [b'R', b'D', b'A' | b'X' | b'B', b'2' | b'3', b'\n', ..]
    ) {
        let msg = if file {
            "bad restore file magic number (file may be corrupted) -- no data loaded"
        } else if bytes.is_empty() {
            "no input is available"
        } else {
            "the input does not start with a magic number compatible with loading from a connection"
        };
        return Err(EvalError::TypeError(msg));
    }
    let stream = &bytes[5..];
    let mut frame = r_core::gnuser::decode_public(
        heap,
        interner,
        stream,
        heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV),
        &gnu_prim_lookup,
        None,
        super::iconv::translate_stream_string,
    )
    .map_err(|why| {
        why.map_or_else(
            || decode_error(heap, "error reading from connection"),
            EvalError::Condition,
        )
    })?;
    let consumed = frame.consumed;
    let ending = usize::from(stream.starts_with(b"A\n") && stream.get(consumed) == Some(&b'\n'));
    frame.consumed = 5 + consumed + ending;
    Ok(frame)
}

fn read_workspace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    file: ValueId,
) -> Result<r_core::gnuser::DecodedFrame, EvalError> {
    if let Some(path) = string_operand(heap, interner, file) {
        let bytes = r_core::vfile::read_file(heap, &path)
            .map_err(|_| EvalError::TypeError("load read failed"))?;
        let plain = decode_container(heap, bytes)?;
        return decode_workspace(heap, interner, &plain, true);
    }
    let cell = super::connections::connection_cell(heap, file)
        .ok_or(EvalError::TypeError("invalid connection"))?;
    let already_open = cell
        .0
        .try_borrow()
        .map_err(|_| EvalError::TypeError("invalid connection"))?
        .open;
    super::connections::ensure_file_read_open(heap, file)?;
    let mut state = cell
        .0
        .try_borrow_mut()
        .map_err(|_| EvalError::TypeError("invalid connection"))?;
    if !state.readable {
        return Err(EvalError::TypeError("connection not open for reading"));
    }
    state.begin_read();
    let start = state.cursor;
    let window = state.window(heap, super::connections::Request::All)?;
    let result = decode_workspace(heap, interner, state.remaining(&window), false);
    if !already_open {
        state.close_input();
        state.read_buf = Vec::new();
        state.cursor = 0;
    }
    let frame = result?;
    if already_open {
        state.cursor = start + frame.consumed;
    }
    Ok(frame)
}

fn define_restored_binding(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    envir: ValueId,
    sym: r_core::intern::SymId,
    name: &str,
    value: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    if let Some(binding) = r_core::env::lookup_in_frame(heap, envir, sym) {
        if binding.locked {
            return Err(
                EvalError::Condition(r_core::env::EnvError::LockedBinding.message(name)).into(),
            );
        }
        if binding.active {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(envir);
            roots.protect(binding.value);
            roots.protect(value);
            r_core::apply::invoke_active_write(heap, interner, binding.value, value, caller_env)?;
            return Ok(());
        }
    }
    r_core::env::define(heap, envir, sym, value).map_err(|error| match error {
        r_core::env::EnvError::LockedBinding => {
            RSignal::error(EvalError::Condition(error.message(name)))
        }
        _ => RSignal::error(EvalError::TypeError("cannot add binding")),
    })
}

/// RestoreToEnv accepts either a tagged pairlist or a list with names.
pub fn load_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let count = raw_args(heap, args).len();
    if !matches!(count, 2 | 3) {
        return Err(EvalError::TypeError("invalid load arguments").into());
    }
    let values = eval_args_rooted(heap, interner, args, caller_env, count, &roots)?;
    let envir = values[1];
    let verbose = count == 3 && coerce_logical_scalar(heap, values[2])? == Some(true);
    if envir == ValueId::NIL {
        return Err(EvalError::TypeError("use of NULL environment is defunct").into());
    }
    if !matches!(heap.object(envir), Some(RObject::Environment { .. })) {
        return Err(EvalError::TypeError("invalid 'envir' argument").into());
    }
    let frame = read_workspace(heap, interner, values[0])?;
    let object = finish_frame(heap, interner, frame, caller_env)?;
    roots.protect(object);
    if let Some(RObject::List(items)) = heap.object(object) {
        let len = items.len();
        let names = get_attrib(heap, interner, object, "names")
            .filter(|names| matches!(heap.object(*names),Some(RObject::String(s)) if s.len()==len))
            .ok_or(EvalError::TypeError("not a valid named list"))?;
        for (index, name) in string_vec(heap, interner, names).into_iter().enumerate() {
            if verbose {
                heap.emit(&format!("  [{}]\n", index + 1));
            }
            let sym = interner.intern_symbol(&name);
            let Some(RObject::List(items)) = heap.object(object) else {
                unreachable!()
            };
            let item = items[index];
            define_restored_binding(heap, interner, envir, sym, &name, item, caller_env)?;
        }
        heap.eval.visible = false;
        return Ok(names);
    }
    let mut names = Vec::new();
    let mut cursor = object;
    while cursor != ValueId::NIL {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            return Err(EvalError::TypeError("loaded data is not in pair list form").into());
        };
        let Some(RObject::Symbol { name, .. }) = heap.object(tag) else {
            return Err(EvalError::TypeError("not a valid named list").into());
        };
        let sym = *name;
        let name = interner.symbol_name(sym).to_string();
        if verbose {
            heap.emit(&format!("  {name}\n"));
        }
        names.push(interner.intern_string(&name));
        define_restored_binding(heap, interner, envir, sym, &name, car, caller_env)?;
        cursor = cdr;
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::String(names)))
}

/// `data(...)` — the datasets-package entry point: bare symbols or
/// character strings name datasets exactly as GNU's list capture, each
/// loading into envir (the calling frame by default, exactly as GNU's
/// parent.frame default) through the lazy-load database decoder.
pub fn data_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut names: Vec<String> = Vec::new();
    let mut envir = caller_env;
    let mut package_filter: Option<String> = None;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("envir") {
            let evaluated = eval(heap, interner, car, caller_env)?;
            envir = force_if_promise(heap, interner, evaluated)?;
        } else if tag_name.as_deref() == Some("package") {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let value = force_if_promise(heap, interner, evaluated)?;
            package_filter = string_operand(heap, interner, value);
        } else {
            // Bare symbols carry their name exactly as save() captures —
            // character vectors contribute every element, GNU's list
            // semantics for data("a", "b") and data(c("a", "b")) alike.
            match heap.object(car) {
                Some(RObject::Symbol { name, .. }) => {
                    names.push(interner.symbol_name(*name).to_string());
                }
                _ => {
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, evaluated)?;
                    if let Some(RObject::String(items)) = heap.object(v) {
                        for item in items.clone() {
                            names.push(interner.string_text(item).to_string());
                        }
                    }
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // Match requests only against enumerated filenames. A dataset argument
    // never becomes a path, even if it contains host path separators.
    let mut sources = std::collections::BTreeMap::new();
    if let Some(package) = package_filter.as_deref()
        && let Some(dir) =
            packages::source_package_directory(heap, package, &heap.packages.lib_paths)
        && !dir.starts_with(crate::assets::BAKED_LIBRARY_ROOT)
    {
        let data_dir = format!("{dir}/data");
        for file in packages::source_files(heap, &data_dir)? {
            if let Some((stem, _)) = file.rsplit_once('.') {
                sources
                    .entry(stem.to_owned())
                    .or_insert((data_dir.clone(), file));
            }
        }
    }
    if names.is_empty() {
        let mut rows: Vec<(String, String)> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let want_datasets = package_filter
            .as_deref()
            .is_none_or(|pkg| pkg == "datasets");
        if want_datasets {
            for item in crate::datasets::dataset_names() {
                if seen.insert(("datasets".to_string(), item.to_string())) {
                    rows.push(("datasets".to_string(), item.to_string()));
                }
            }
        }
        if let Some(package) = &package_filter {
            for item in sources.keys() {
                let row = (package.clone(), item.clone());
                if seen.insert(row.clone()) {
                    rows.push(row);
                }
            }
        }
        let n = rows.len();
        let mut cells = Vec::with_capacity(n * 4);
        for (pkg, _) in &rows {
            cells.push(interner.intern_string(pkg));
        }
        for _ in 0..n {
            cells.push(interner.intern_string(""));
        }
        for (_, item) in &rows {
            cells.push(interner.intern_string(item));
        }
        for _ in 0..n {
            cells.push(interner.intern_string(""));
        }
        let mat = heap.alloc(RObject::String(cells));
        let dim = heap.alloc(RObject::Integer(vec![n as i32, 4]));
        let mat = copy_with_attrib(heap, interner, mat, "dim", dim).map_err(RSignal::from)?;
        let cn = heap.alloc(RObject::String(vec![
            interner.intern_string("Package"),
            interner.intern_string("LibPath"),
            interner.intern_string("Item"),
            interner.intern_string("Title"),
        ]));
        let dn = heap.alloc(RObject::List(vec![ValueId::NIL, cn]));
        let mat = copy_with_attrib(heap, interner, mat, "dimnames", dn).map_err(RSignal::from)?;
        let title = heap.alloc(RObject::String(vec![interner.intern_string("Data sets")]));
        let footer = heap.alloc(RObject::String(vec![interner.intern_string("")]));
        let out = heap.alloc(RObject::List(vec![title, ValueId::NIL, mat, footer]));
        let list_names = heap.alloc(RObject::String(vec![
            interner.intern_string("title"),
            interner.intern_string("header"),
            interner.intern_string("results"),
            interner.intern_string("footer"),
        ]));
        let out =
            copy_with_attrib(heap, interner, out, "names", list_names).map_err(RSignal::from)?;
        let cls = heap.alloc(RObject::String(vec![interner.intern_string("packageIQR")]));
        let out = copy_with_attrib(heap, interner, out, "class", cls).map_err(RSignal::from)?;
        heap.eval.visible = true;
        return Ok(out);
    }
    let mut loaded: Vec<r_core::intern::InternedStr> = Vec::new();
    for name in &names {
        // Installed packages expose lazydata through the namespace metadata
        // environment exactly as attachNamespace's dimpenv mechanism arranges.
        // Promise bindings force through the same hidden database fetch used
        // by ordinary package objects; the baked datasets catalog remains the
        // fallback for the base distribution's converted assets.
        let mut value = None;
        let packages: Vec<String> = if let Some(package) = &package_filter {
            vec![package.clone()]
        } else {
            heap.packages.package_registry.keys().cloned().collect()
        };
        for package in packages {
            let Some(data_env) = heap
                .packages
                .namespace_runtime
                .get(&package)
                .and_then(|runtime| runtime.lazydata_env)
            else {
                continue;
            };
            let sym = interner.intern_symbol(name);
            if let Some(binding) = r_core::env::lookup_in_frame(heap, data_env, sym) {
                value = Some(force_if_promise(heap, interner, binding.value)?);
                break;
            }
        }
        loaded.push(interner.intern_string(name));
        if value.is_none()
            && let Some((dir, file)) = sources.get(name)
        {
            packages::eval_source_file(heap, interner, dir, file, envir)?;
            continue;
        }
        if value.is_none()
            && package_filter
                .as_deref()
                .is_none_or(|pkg| pkg == "datasets")
        {
            value = crate::datasets::load_dataset(heap, interner, name, caller_env);
        }
        if let Some(value) = value {
            let sym = interner.intern_symbol(name);
            define_restored_binding(heap, interner, envir, sym, name, value, caller_env)?;
        } else {
            let (left, right) = attributes::squote_marks(heap, interner);
            conditions::signal_warning(
                heap,
                interner,
                &format!("data set {left}{name}{right} not found"),
                caller_env,
            )?;
        }
    }
    // GNU returns the loaded names invisibly — the visibility flag drops
    // exactly as the central invisible-returning discipline encodes.
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::String(loaded)))
}

/// Only immutable in-memory inputs may be replayed. Usually a single pass
/// suffices. When a resize would exceed the cap, discard the partial buffer,
/// finish measuring, then decode into one exact allocation.
pub(super) fn read_payload<R: std::io::Read>(
    heap: Option<&Heap>,
    open: impl Fn() -> R,
) -> std::io::Result<Vec<u8>> {
    use std::io::ErrorKind::{InvalidData, OutOfMemory};

    let available = heap
        .and_then(|h| {
            h.limits
                .memory_cap_bytes
                .map(|cap| cap.saturating_sub(h.payload_bytes()))
        })
        .unwrap_or(isize::MAX as usize);
    let mut reader = open();
    let mut plain = Vec::new();
    let mut chunk = [0; 8192];
    let mut total = 0usize;
    let mut replay = false;
    loop {
        let count = reader.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count)
            .filter(|&n| n <= available)
            .ok_or(OutOfMemory)?;
        if replay {
            continue;
        }
        if total > plain.capacity() {
            let target = total.checked_next_power_of_two().ok_or(OutOfMemory)?;
            let headroom = available - plain.capacity();
            if target > headroom {
                plain = Vec::new();
                replay = true;
                continue;
            }
            plain
                .try_reserve_exact(target - plain.len())
                .map_err(|_| OutOfMemory)?;
            if plain.capacity() > headroom {
                return Err(OutOfMemory.into());
            }
        }
        plain.extend_from_slice(&chunk[..count]);
    }
    if replay {
        drop(reader);
        plain.try_reserve_exact(total).map_err(|_| OutOfMemory)?;
        if plain.capacity() > available {
            return Err(OutOfMemory.into());
        }
        plain.resize(total, 0);
        let mut reader = open();
        reader.read_exact(&mut plain)?;
        if reader.read(&mut chunk)? != 0 {
            return Err(InvalidData.into());
        }
    }
    Ok(plain)
}

fn crc32(bytes: &[u8]) -> [u8; 4] {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum().to_le_bytes()
}

/// Keep the preset's public dictionary declaration while allocating only
/// a useful history window. No match can span more than the entire input.
/// Bounded sessions can also use a smaller window for larger files.
pub(super) fn encode_xz(
    heap: &Heap,
    bytes: &[u8],
    mut options: lzma_rust2::XzOptions,
) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    let config = &mut options.lzma_options;
    // lzma-rust2 0.21 adds the byte-sized input buffer to KiB counts
    // in get_memory_usage(). Budget directly for the binary tree (8 bytes
    // per position), hash table (up to 4), sliding buffer (1.5) and fixed
    // tables, encoder state and lookahead. The output is checked separately.
    let workspace = |window: u32| 2 * 1024 * 1024 + 16 * window as usize;
    let original = config.dict_size;
    while config.dict_size > 4096
        && (config.dict_size as usize / 2 >= bytes.len()
            || heap
                .check_allocation(workspace(config.dict_size), 1)
                .is_err())
    {
        config.dict_size /= 2;
    }
    heap.check_allocation(workspace(config.dict_size), 1)?;
    let changed = config.dict_size != original;
    let failure =
        |error: std::io::Error| EvalError::Condition(format!("xz compression failed: {error}"));
    let mut encoder = lzma_rust2::XzWriter::new(Vec::new(), options).map_err(failure)?;
    encoder.write_all(bytes).map_err(failure)?;
    let mut out = encoder.finish().map_err(failure)?;
    if changed && out.len() >= 24 && out[12..16] == [2, 0, 0x21, 1] && original.is_power_of_two() {
        out[16] = ((original.ilog2() - 12) * 2) as u8;
        let checksum = crc32(&out[12..20]);
        out[20..24].copy_from_slice(&checksum);
    }
    heap.check_allocation(out.len(), 1)?;
    Ok(out)
}

/// GNU save(compress="xz") advertises a 64 MiB LZMA2 window even for a
/// single tiny binding. A match cannot reach further back than the bytes
/// already decoded. For GNU's single-filter block, narrow the window in a
/// private header after validating the original CRC. The decoder still
/// verifies match distances, content checksum, index and footer. Other
/// blocks and streams always go through the same decoder memory check.
pub(super) fn read_xz(heap: Option<&Heap>, bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let limit = heap.and_then(|h| {
        h.limits
            .memory_cap_bytes
            .map(|cap| cap.saturating_sub(h.payload_bytes()))
    });
    let Some(available) = limit else {
        return read_payload(heap, || lzma_rust2::XzReader::new(bytes, true));
    };
    let kib = (available / 1024).min(16 * 1024) as u32;
    let mut header = [0u8; 24];
    let mut prefix: &[u8] = &[];
    let mut rest = bytes;
    if bytes.len() >= 24
        && bytes[12..16] == [2, 0, 0x21, 1]
        && bytes[17..20] == [0; 3]
        && bytes[16] <= 40
    {
        if crc32(&bytes[12..20]) != bytes[20..24] {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let property = (0..=22u8)
            .rev()
            .find(|&p| {
                let dict = (2 | u32::from(p & 1)) << (p / 2 + 11);
                lzma_rust2::lzma2_get_memory_usage(dict) <= kib
            })
            .ok_or(std::io::ErrorKind::OutOfMemory)?;
        if bytes[16] > property {
            header.copy_from_slice(&bytes[..24]);
            header[16] = property;
            let check = crc32(&header[12..20]);
            header[20..24].copy_from_slice(&check);
            prefix = &header;
            rest = &bytes[24..];
        }
    }
    read_payload(heap, || {
        lzma_rust2::XzReader::new_mem_limit(prefix.chain(rest), true, kib)
    })
}

fn bzip_header(bytes: &[u8]) -> bool {
    bytes.len() >= 10
        && bytes.starts_with(b"BZh")
        && (b'1'..=b'9').contains(&bytes[3])
        && (bytes[4..10] == [0x31, 0x41, 0x59, 0x26, 0x53, 0x59]
            || bytes[4..10] == [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
}
pub(super) fn compressed_header(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b]) || bzip_header(bytes) || bytes.starts_with(b"\xfd7zXZ\0")
}
fn unpack(heap: Option<&Heap>, bytes: &[u8]) -> Option<std::io::Result<Vec<u8>>> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Some(read_payload(heap, || {
            flate2::read::MultiGzDecoder::new(bytes)
        }));
    }
    if bzip_header(bytes) {
        return Some(read_payload(heap, || {
            bzip2::read::MultiBzDecoder::new(bytes)
        }));
    }
    if bytes.starts_with(b"\xfd7zXZ\0") {
        return Some(read_xz(heap, bytes));
    }
    None
}

pub(super) fn decode_container(heap: &Heap, bytes: Vec<u8>) -> Result<Vec<u8>, EvalError> {
    match unpack(Some(heap), &bytes) {
        None => Ok(bytes),
        Some(result) => result.map_err(|e| {
            if e.kind() == std::io::ErrorKind::OutOfMemory {
                EvalError::TypeError("memory limit exceeded")
            } else {
                EvalError::TypeError("invalid compressed data")
            }
        }),
    }
}

pub fn sniff_decompress(bytes: &[u8]) -> Option<Vec<u8>> {
    unpack(None, bytes)?.ok()
}

/// GNU's transparent compression arrangement exactly — content opening
/// with a recognized compression magic decompresses through the text
/// path regardless of whether the connection flavor requested it,
/// plain bytes passing through untouched exactly as the connection layer
/// arranges.
pub fn decompress_transparent(bytes: Vec<u8>) -> Vec<u8> {
    sniff_decompress(&bytes).unwrap_or(bytes)
}

/// The compression wrapper saveRDS's compress argument selects — the
/// container codec around the RBG1 frame exactly as GNU's
/// gzfile/bzfile/xzfile connections wrap the serialization stream.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RdsCompression {
    None,
    Gzip,
    Bzip2,
    Xz,
}

/// Parse saveRDS's compress argument exactly as GNU's serialize.R
/// arranges: logical TRUE gzip-wraps and FALSE writes raw with NA a
/// missing-value error; character values switch exactly — gzip, bzip2
/// and xz naming their codec, zstd naming a codec this build does not
/// carry, anything else invalid; numerics switch positionally exactly as
/// GNU's switch dispatch arranges, so compress = 3 gzip-wraps exactly as
/// the third alternative does.
fn parse_compress_argument(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<RdsCompression, RSignal> {
    let positional = |position: i64, display: String| -> Result<RdsCompression, RSignal> {
        match position {
            1 => Ok(RdsCompression::Bzip2),
            2 => Ok(RdsCompression::Xz),
            3 => Ok(RdsCompression::Gzip),
            4 => Err(EvalError::Condition(
                "zstd compression is not supported in this build".to_string(),
            )
            .into()),
            _ => {
                Err(EvalError::Condition(format!("invalid 'compress' argument: {display}")).into())
            }
        }
    };
    match heap.object(value) {
        Some(RObject::Logical(vals)) => {
            if vals.is_empty() {
                return Err(EvalError::Condition("argument is of length zero".to_string()).into());
            }
            let first = vals[0];
            if first == r_core::object::NA_INTEGER {
                return Err(EvalError::Condition(
                    "missing value where TRUE/FALSE needed".to_string(),
                )
                .into());
            }
            Ok(if first != 0 {
                RdsCompression::Gzip
            } else {
                RdsCompression::None
            })
        }
        Some(RObject::String(vals)) => {
            if vals.len() != 1 {
                return Err(
                    EvalError::Condition("EXPR must be a length 1 vector".to_string()).into(),
                );
            }
            let text = interner.string_text(vals[0]);
            match text {
                "gzip" => Ok(RdsCompression::Gzip),
                "bzip2" => Ok(RdsCompression::Bzip2),
                "xz" => Ok(RdsCompression::Xz),
                "zstd" => Err(EvalError::Condition(
                    "zstd compression is not supported in this build".to_string(),
                )
                .into()),
                "\0NA" => {
                    Err(EvalError::Condition("invalid 'compress' argument: NA".to_string()).into())
                }
                other => Err(
                    EvalError::Condition(format!("invalid 'compress' argument: {other}")).into(),
                ),
            }
        }
        Some(RObject::Integer(vals)) => {
            if vals.len() != 1 {
                return Err(
                    EvalError::Condition("EXPR must be a length 1 vector".to_string()).into(),
                );
            }
            let first = vals[0];
            if first == r_core::object::NA_INTEGER {
                return Err(
                    EvalError::Condition("invalid 'compress' argument: NA".to_string()).into(),
                );
            }
            positional(first as i64, format!("{first}"))
        }
        Some(RObject::Real(vals)) => {
            if vals.len() != 1 {
                return Err(
                    EvalError::Condition("EXPR must be a length 1 vector".to_string()).into(),
                );
            }
            let first = vals[0];
            if first.is_nan() {
                return Err(
                    EvalError::Condition("invalid 'compress' argument: NA".to_string()).into(),
                );
            }
            let display = if first.fract() == 0.0 && first.is_finite() {
                format!("{}", first as i64)
            } else {
                format!("{first}")
            };
            positional(first as i64, display)
        }
        _ => Err(EvalError::Condition("EXPR must be a length 1 vector".to_string()).into()),
    }
}

/// Wrap the serialized frame bytes in the selected container codec —
/// the gzip magic heading the file exactly as GNU's gzfile write
/// arrangement emits it, bzip2 at level 9 and xz at preset 6 exactly as
/// GNU's connection defaults arrange.
pub(crate) fn compress_rds_bytes(
    heap: &Heap,
    bytes: &[u8],
    method: RdsCompression,
) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    match method {
        RdsCompression::None => Ok(bytes.to_vec()),
        RdsCompression::Gzip => {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("gzip compression failed: {e}")))
        }
        RdsCompression::Bzip2 => {
            let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("bzip2 compression failed: {e}")))
        }
        RdsCompression::Xz => {
            let options = lzma_rust2::XzOptions::with_preset(6);
            encode_xz(heap, bytes, options)
        }
    }
}

/// saveRDS(object, file, ascii, version, compress, refhook) — GNU's
/// serialize.R arrangement exactly: a character path opens through the
/// compression wrapper compress selects, gzip by default, so the written
/// file carries the codec's magic exactly as GNU's gzfile/bzfile/xzfile
/// connections emit it; a connection target writes the raw frame and
/// compress is ignored with a warning exactly as GNU arranges. ASCII
/// serialization and reference hooks are diagnosed as unsupported rather
/// than silently ignored; versions 2 and 3 are accepted binary
/// compatibility hints only.
pub fn save_rds_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["object", "file", "ascii", "version", "compress", "refhook"],
    )?;
    let object = bound[0]
        .ok_or(EvalError::TypeError("saveRDS requires an object"))
        .map_err(RSignal::from)?;
    let file = bound[1]
        .ok_or(EvalError::TypeError("saveRDS requires a file"))
        .map_err(RSignal::from)?;
    // GNU's closure arrangement exactly — the connection branch warns
    // about the ignored compress before the serialization validations
    // run, and the character-path branch parses compress in the closure
    // before .Internal(serializeToConn) validates anything, so error
    // precedence follows GNU's ordering in both shapes.
    let mut method = RdsCompression::Gzip;
    let mut path: Option<String> = None;
    if is_connection(heap, file) {
        if bound[4].is_some() {
            signal_warning(
                heap,
                interner,
                "'compress' is ignored unless 'file' is a file name",
                caller_env,
            )?;
        }
    } else if let Some(text) = string_operand(heap, interner, file) {
        if text.is_empty() {
            return Err(EvalError::Condition(
                "'file' must be a non-empty character string".to_string(),
            )
            .into());
        }
        method = match bound[4] {
            Some(value) => parse_compress_argument(heap, interner, value)?,
            None => RdsCompression::Gzip,
        };
        path = Some(text);
    } else {
        return Err(EvalError::TypeError("bad 'file' argument").into());
    }
    let mut rds_ascii = false;
    if let Some(ascii) = bound[2] {
        let v = force_if_promise(heap, interner, ascii)?;
        match coerce_logical_scalar(heap, v)? {
            Some(value) => rds_ascii = value,
            None => {
                return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into());
            }
        }
    }
    let rds_version;
    if let Some(version) = bound[3].filter(|v| *v != ValueId::NIL) {
        let v = force_if_promise(heap, interner, version)?;
        let parsed: Option<i64> = match heap.object(v) {
            Some(RObject::Integer(n)) if n.len() == 1 && n[0] != i32::MIN => Some(n[0] as i64),
            Some(RObject::Real(n)) if n.len() == 1 && n[0].fract() == 0.0 && n[0].is_finite() => {
                Some(n[0] as i64)
            }
            _ => None,
        };
        match parsed {
            Some(2) => rds_version = 2,
            Some(3) => rds_version = 3,
            Some(n) => {
                return Err(EvalError::Condition(format!("version {n} not supported")).into());
            }
            None => return Err(EvalError::Condition("bad version value".to_string()).into()),
        }
    } else {
        rds_version = default_version(heap, false);
    }
    let hook = bound[5].unwrap_or(ValueId::NIL);
    let format = if rds_ascii {
        r_core::gnuser::WireFormat::Ascii
    } else {
        r_core::gnuser::WireFormat::Xdr
    };
    let frame = r_core::gnuser::encode_public(
        heap,
        interner,
        object,
        format,
        rds_version,
        &gnu_prim_name,
        hook,
    )?;
    // GNU's connection path exactly — a connection target writes the
    // raw frame, compression already arranged (or not) by the connection
    // itself, so the compress argument never applies.
    let Some(path) = path else {
        connection_write(heap, interner, file, &frame).map_err(RSignal::from)?;
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    };
    let bytes = compress_rds_bytes(heap, &frame, method).map_err(RSignal::from)?;
    // The browser store's write contract exactly as the wasm
    // host's import discipline arranges: paths never escape the
    // virtual root, payloads never exceed the byte budget, and a
    // refused write leaves the existing bytes untouched.
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(&path) {
        let normalized = {
            let mut parts: Vec<&str> = Vec::new();
            let mut escaped = false;
            for segment in path.split('/') {
                match segment {
                    "" | "." => {}
                    ".." => {
                        if parts.pop().is_none() {
                            escaped = true;
                        }
                    }
                    piece => parts.push(piece),
                }
            }
            escaped
        };
        if normalized {
            return Err(RSignal::error(EvalError::Condition(format!(
                "path '{path}' escapes the session's virtual root"
            ))));
        }
        let limit = r_core::support::MAX_BROWSER_FILE_BYTES;
        if bytes.len() > limit {
            return Err(RSignal::error(EvalError::Condition(format!(
                "browser file exceeds {limit} byte limit"
            ))));
        }
    }
    r_core::vfile::write_file(heap, &path, &bytes)
        .map_err(|e| RSignal::from(EvalError::Condition(format!("cannot write file: {e}"))))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

// Decoding stops at the arena ceiling, before the next slot would trip
// the evaluator's high-water check. Preserve the resource diagnostic even
// when the caller does not enter another R evaluation frame.
fn decode_error(heap: &Heap, malformed: &'static str) -> EvalError {
    if heap
        .limits
        .node_cap
        .is_some_and(|cap| heap.live_count() >= cap)
    {
        EvalError::Condition("arena node limit exceeded".into())
    } else {
        EvalError::TypeError(malformed)
    }
}

fn public_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bytes: &[u8],
    caller_env: ValueId,
    malformed: &'static str,
    hook: ValueId,
) -> Result<r_core::gnuser::DecodedFrame, RSignal> {
    let failure = std::cell::Cell::<Option<RSignal>>::new(None);
    // During hook evaluation the decoder's reference table, vectors under
    // construction, and bytecode operands are Rust-local temporary roots.
    let _decoding = heap.enter_opaque_primitive();
    let restore = |heap: &mut Heap, interner: &mut SymbolInterner, key: ValueId| {
        match r_core::gnuser::call_reference_hook(heap, interner, hook, key) {
            Ok(value) => Some(value),
            Err(error) => {
                failure.set(Some(error));
                None
            }
        }
    };
    let resolver =
        (hook != ValueId::NIL).then_some(r_core::gnuser::PersistentRestore::Hook(&restore));
    let decoded = r_core::gnuser::decode_public(
        heap,
        interner,
        bytes,
        caller_env,
        &gnu_prim_lookup,
        resolver,
        super::iconv::translate_stream_string,
    );
    if let Some(signal) = failure.take() {
        return Err(signal);
    }
    decoded.map_err(|why| {
        why.map_or_else(|| decode_error(heap, malformed), EvalError::Condition)
            .into()
    })
}

// Warning handlers can re-enter R. No input buffer or connection may still
// be borrowed, and the fresh object must remain rooted throughout.
fn finish_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    frame: r_core::gnuser::DecodedFrame,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(frame.value);
    for warning in frame.warnings {
        signal_warning(heap, interner, &warning, caller_env)?;
    }
    Ok(frame.value)
}

pub(super) fn info_from_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let file = eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?[0];
    let cell = super::connections::connection_cell(heap, file)
        .ok_or(EvalError::TypeError("invalid connection"))?;
    let mut state = cell
        .0
        .try_borrow_mut()
        .map_err(|_| EvalError::TypeError("invalid connection"))?;
    if !state.open || !state.readable {
        return Err(EvalError::TypeError("connection not open for reading").into());
    }
    state.begin_read();
    let start = state.cursor; // The v3 native encoding is limited to 128 bytes. Allow room
    // for escaped ASCII encodings and the wire format/version fields.
    let window = state.window(heap, super::connections::Request::Bytes(4096))?;
    let (header, consumed) = r_core::gnuser::stream_header(heap, state.remaining(&window))
        .ok_or(EvalError::TypeError("error reading from connection"))?;
    state.cursor = start + consumed;
    drop(state);
    let version = heap.alloc(RObject::Integer(vec![header.version]));
    let mut text = |s: &str| heap.alloc(RObject::String(vec![interner.intern_string(s)]));
    let mut fields = vec![
        ("version", version),
        ("writer_version", text(&header.writer)),
        (
            "min_reader_version",
            text(header.minimum.as_deref().unwrap_or("\0NA")),
        ),
        ("format", text(header.format)),
    ];
    if let Some(encoding) = header.encoding {
        fields.push(("native_encoding", text(&encoding)));
    }
    named_list(heap, interner, fields)
}

/// Callback-free raw data stays charged to its original heap slot. A user
/// hook can inspect its argument recursively, so retain the original and
/// reserve a separate bounded snapshot only in that case.
fn read_raw_frame(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    caller_env: ValueId,
    hook: ValueId,
) -> EvalResult {
    if hook != ValueId::NIL {
        let Some(RObject::Raw(raw)) = heap.object(source) else {
            return Err(EvalError::TypeError("invalid raw input").into());
        };
        let _charge = heap.reserve_diagnostic(raw.len())?;
        let Some(RObject::Raw(raw)) = heap.object(source) else {
            unreachable!()
        };
        let bytes = raw.clone();
        let frame = public_frame(
            heap,
            interner,
            &bytes,
            caller_env,
            "malformed serialization stream",
            hook,
        )?;
        return finish_frame(heap, interner, frame, caller_env);
    }
    struct BorrowedRaw<'a> {
        heap: &'a mut Heap,
        source: ValueId,
        bytes: Vec<u8>,
    }

    impl Drop for BorrowedRaw<'_> {
        fn drop(&mut self) {
            if let Some(RObject::Raw(raw)) = self.heap.object_mut(self.source) {
                *raw = std::mem::take(&mut self.bytes);
            }
        }
    }

    let Some(RObject::Raw(raw)) = heap.object_mut(source) else {
        return Err(EvalError::TypeError("invalid raw input").into());
    };
    let input = BorrowedRaw {
        bytes: std::mem::take(raw),
        heap,
        source,
    };
    let frame = public_frame(
        input.heap,
        interner,
        &input.bytes,
        caller_env,
        "malformed serialization stream",
        ValueId::NIL,
    )?;
    drop(input);
    finish_frame(heap, interner, frame, caller_env)
}

/// Borrow the connection buffer directly. The cell has its own owner, so
/// the decoder can allocate heap objects without copying unrelated frames.
fn read_frame_from_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    connection: ValueId,
    caller_env: ValueId,
    hook: ValueId,
) -> EvalResult {
    let cell = super::connections::connection_cell(heap, connection)
        .ok_or(EvalError::TypeError("invalid connection"))?;
    let mut state = cell
        .0
        .try_borrow_mut()
        .map_err(|_| EvalError::TypeError("invalid connection"))?;
    if !state.open {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    if !state.readable {
        return Err(EvalError::TypeError("cannot read from a write-mode connection").into());
    }
    state.begin_read();
    let start = state.cursor;
    let window = state.window(heap, super::connections::Request::All)?;
    let bytes = state.remaining(&window);
    if bytes.is_empty() {
        return Err(EvalError::Condition("error reading from connection".to_string()).into());
    }
    // The connection layer owns decompression. In particular a raw or
    // binary file connection must consume source bytes, never an inflated
    // length from a second, implicit decompression step.
    let frame = if hook == ValueId::NIL {
        public_frame(
            heap,
            interner,
            bytes,
            caller_env,
            "malformed serialization stream",
            hook,
        )?
    } else {
        // No connection borrow may span an R callback. The callback is
        // allowed to inspect the connection but must not move its cursor.
        let _charge = heap.reserve_diagnostic(bytes.len())?;
        let snapshot = bytes.to_vec();
        drop(state);
        let result = public_frame(
            heap,
            interner,
            &snapshot,
            caller_env,
            "malformed serialization stream",
            hook,
        )?;
        state = cell
            .0
            .try_borrow_mut()
            .map_err(|_| EvalError::TypeError("invalid connection"))?;
        if !state.open
            || state.cursor != start
            || state.remaining(&state.window(heap, super::connections::Request::All)?)
                != snapshot.as_slice()
        {
            return Err(EvalError::TypeError("connection changed during restore hook").into());
        }
        result
    };
    let consumed = frame.consumed;
    let bytes = state.remaining(&window);
    let advance =
        consumed + usize::from(bytes.starts_with(b"A\n") && bytes.get(consumed) == Some(&b'\n'));
    state.cursor = start + advance;
    drop(state);
    finish_frame(heap, interner, frame, caller_env)
}

/// readRDS(file, refhook) — GNU's serialize.R arrangement exactly: a
/// character path reads through the transparent compression detection
/// gzfile arranges, the gzip/bzip2/xz magic sniffed and inflated before
/// the GNU frame decode. A connection consumes one frame from its cursor.
pub fn read_rds_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["file", "refhook"])?;
    let hook = bound[1].unwrap_or(ValueId::NIL);
    let file = bound[0]
        .ok_or(EvalError::TypeError("bad 'file' argument"))
        .map_err(RSignal::from)?;
    if is_connection(heap, file) {
        return read_frame_from_connection(heap, interner, file, caller_env, hook);
    }
    match string_operand(heap, interner, file) {
        Some(path) => {
            let bytes = r_core::vfile::read_file(heap, &path).map_err(|e| {
                RSignal::from(EvalError::Condition(format!("cannot read file: {e}")))
            })?;
            let plain = decode_container(heap, bytes)?;
            let frame = public_frame(
                heap,
                interner,
                &plain,
                caller_env,
                "malformed RDS stream",
                hook,
            )?;
            finish_frame(heap, interner, frame, caller_env)
        }
        None => Err(EvalError::TypeError("bad 'file' argument").into()),
    }
}

/// The primitive print-name lookup the GNU serializer consults —
/// primitives cross as name references exactly as GNU's BUILTINSXP
/// arrangement, resolving through the canonical registry both ways.
fn gnu_prim_name(id: PrimitiveId) -> Option<String> {
    primitive_names()
        .iter()
        .find(|n| primitive_id_for_name(n) == Some(id))
        .map(|s| s.to_string())
}

/// The inverse lookup exactly as GNU's StrToInternal arrangement — a
/// serialized primitive name resolves to its registry identity.
fn gnu_prim_lookup(name: &str) -> Option<PrimitiveId> {
    primitive_id_for_name(name)
}

/// Map serialize's ascii/xdr flags to the wire format exactly as
/// GNU's type dispatch arranges: ascii TRUE decimal, NA hexadecimal,
/// FALSE selecting xdr or native binary by the xdr flag.
fn gnu_wire_format(ascii: Option<bool>, xdr: bool) -> WireFormatChoice {
    match ascii {
        Some(true) => WireFormatChoice::Ascii,
        None => WireFormatChoice::AsciiHex,
        Some(false) if xdr => WireFormatChoice::Xdr,
        Some(false) => WireFormatChoice::Binary,
    }
}

use r_core::gnuser::WireFormat as WireFormatChoice;

/// Encode a GNU stream. Validate the destination and options before
/// forcing the object, so a rejected call cannot write a partial frame.
pub fn serialize_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let validation = heap.enter_opaque_primitive();
    let raw = raw_args(heap, args);
    let &[
        obj_expr,
        con_expr,
        ascii_expr,
        xdr_expr,
        version_expr,
        hook_expr,
    ] = raw.as_slice()
    else {
        return Err(EvalError::TypeError(".rbg_serialize expects six positional arguments").into());
    };
    // Connection first — invalid, closed and read-only targets all refuse
    // before anything else is forced or written.
    let connection = force_arg(heap, interner, con_expr, caller_env)?;
    let null_connection = connection == ValueId::NIL;
    if !null_connection {
        if !class_contains(heap, interner, connection, "connection") {
            return Err(EvalError::TypeError("'connection' must be a connection").into());
        }
        let writable = with_conn(heap, connection, |state| {
            if !state.open {
                return Err(EvalError::TypeError("invalid connection"));
            }
            if !state.writable() {
                return Err(EvalError::TypeError(
                    "cannot write to a read-mode connection",
                ));
            }
            Ok(())
        });
        match writable {
            Some(Ok(())) => {}
            Some(Err(e)) => return Err(e.into()),
            None => return Err(EvalError::TypeError("invalid connection").into()),
        }
    }
    // ascii — FALSE the binary default, TRUE the decimal ASCII stream,
    // NA the hexadecimal ASCII stream exactly as GNU's format arranges.
    let ascii = force_arg(heap, interner, ascii_expr, caller_env)?;
    let ascii = coerce_logical_scalar(heap, ascii)?;
    // xdr — the binary encoding selector exactly as GNU arranges:
    // big-endian XDR by default, native binary when FALSE.
    let xdr = force_arg(heap, interner, xdr_expr, caller_env)?;
    let xdr = match coerce_logical_scalar(heap, xdr)? {
        Some(value) => value,
        None => return Err(EvalError::TypeError("missing value where TRUE/FALSE needed").into()),
    };
    // version — NULL is the documented default selecting 3; 2 and 3
    // name their stream generation exactly as GNU arranges, anything
    // else a version the stream refuses.
    let version = force_arg(heap, interner, version_expr, caller_env)?;
    let version_num;
    if version != ValueId::NIL {
        let parsed: Option<i64> = match heap.object(version) {
            Some(RObject::Integer(v)) if v.len() == 1 && v[0] != i32::MIN => Some(v[0] as i64),
            Some(RObject::Real(v)) if v.len() == 1 && v[0].fract() == 0.0 && v[0].is_finite() => {
                Some(v[0] as i64)
            }
            _ => None,
        };
        match parsed {
            Some(2) => version_num = 2,
            Some(3) => version_num = 3,
            Some(n) => {
                return Err(EvalError::Condition(format!("version {n} not supported")).into());
            }
            None => return Err(EvalError::Condition("bad version value".to_string()).into()),
        }
    } else {
        version_num = default_version(heap, false);
    }
    let refhook = force_arg(heap, interner, hook_expr, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(connection);
    roots.protect(refhook);
    drop(validation);
    // The object exactly once — after every option validated.
    let object = force_arg(heap, interner, obj_expr, caller_env)?;
    let format = gnu_wire_format(ascii, xdr);
    let bytes = r_core::gnuser::encode_public(
        heap,
        interner,
        object,
        format,
        version_num,
        &gnu_prim_name,
        refhook,
    )?;
    if null_connection {
        heap.eval.visible = true;
        return Ok(heap.alloc(RObject::Raw(bytes)));
    }
    connection_write(heap, interner, connection, &bytes).map_err(RSignal::from)?;
    // GNU returns R_NilValue through the ordinary internal-primitive
    // visibility rules — serialize(x, connection) auto-prints NULL.
    heap.eval.visible = true;
    Ok(ValueId::NIL)
}

/// Decode one GNU serialization frame from raw bytes or a connection.
/// A raw vector decodes its first frame; a live connection consumes
/// exactly one frame from its cursor, advancing only after a successful
/// decode — malformed input never partially drains the stream.
pub fn unserialize_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    let &[con_expr, hook_expr] = raw.as_slice() else {
        return Err(
            EvalError::TypeError(".rbg_unserialize expects two positional arguments").into(),
        );
    };
    let connection = force_arg(heap, interner, con_expr, caller_env)?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(connection);
    let refhook = force_arg(heap, interner, hook_expr, caller_env)?;
    roots.protect(refhook);
    if matches!(heap.object(connection), Some(RObject::Raw(_))) {
        return read_raw_frame(heap, interner, connection, caller_env, refhook);
    }
    if !class_contains(heap, interner, connection, "connection") {
        return Err(EvalError::TypeError("'connection' must be a connection").into());
    }
    read_frame_from_connection(heap, interner, connection, caller_env, refhook)
}

pub(super) fn dput_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_dput exactly as deparse.c arranges — the .Internal arity
    // is exactly three, the count measuring the raw pairlist before any
    // evaluation exactly as Rf_checkArityCall arranges.
    let raw = raw_args(heap, args);
    if raw.len() != 3 {
        let count = raw.len();
        let message = if count == 1 {
            format!("{count} argument passed to .Internal(dput) which requires 3")
        } else {
            format!("{count} arguments passed to .Internal(dput) which requires 3")
        };
        return Err(EvalError::Condition(message).into());
    }
    let x = eval(heap, interner, raw[0], caller_env)?;
    let x = force_if_promise(heap, interner, x)?;
    let file = eval(heap, interner, raw[1], caller_env)?;
    let file = force_if_promise(heap, interner, file)?;
    let opts_value = eval(heap, interner, raw[2], caller_env)?;
    let opts_value = force_if_promise(heap, interner, opts_value)?;
    if heap.is_dots(x) {
        return Err(EvalError::TypeError("unimplemented type '...' in 'deparse2buff'\n").into());
    }
    // NULL control answers the plain SHOWATTRIBUTES bit exactly as
    // do_dput's isNull arm arranges.
    let opts = if matches!(heap.object(opts_value), Some(RObject::Nil) | None) {
        r_core::print::SHOWATTRIBUTES
    } else {
        match heap.object(opts_value) {
            Some(RObject::Integer(vals)) if vals.len() == 1 => vals[0] as u32,
            Some(RObject::Real(vals)) if vals.len() == 1 && vals[0].is_finite() => vals[0] as u32,
            _ => r_core::print::SHOWATTRIBUTES,
        }
    };
    // GNU deparses before validating the file exactly as do_dput orders
    // it. A closure deparses through a duplicate whose environment pins
    // to the global environment — the original keeps its birth
    // environment untouched exactly as SET_CLOENV on the copy arranges,
    // while attributes and S4/object flags survive as duplicate() does.
    let (deparsed, sourceable) = {
        let target = if let Some(RObject::Closure { formals, body, .. }) = heap.object(x) {
            let formals = *formals;
            let body = *body;
            let (orig_attrib, orig_flags) = heap
                .get(x)
                .map(|slot| (slot.attrib, slot.flags))
                .unwrap_or((ValueId::NIL, r_core::object::ObjectFlags::default()));
            let global = heap.packages.global_env_id.unwrap_or(x);
            let dup = heap.alloc(RObject::Closure {
                formals,
                body,
                env: global,
            });
            if let Some(slot) = heap.get_mut(dup) {
                slot.attrib = orig_attrib;
                slot.flags = orig_flags;
            }
            dup
        } else {
            x
        };
        let text = r_core::print::try_deparse_with_control(heap, interner, target, opts)?;
        let sourceable = opts & r_core::print::WARNINCOMPLETE == 0
            || r_core::print::deparse_is_sourceable(heap, interner, target, opts);
        (text, sourceable)
    };
    if !sourceable {
        signal_warning(heap, interner, "deparse may be incomplete", caller_env)?;
    }
    if !crate::primitives::factor::class_contains(heap, interner, file, "connection") {
        return Err(EvalError::Condition(
            "'file' must be a character string or connection".to_string(),
        )
        .into());
    }
    let lines: Vec<String> = deparsed.split('\n').map(|line| line.to_string()).collect();
    let payload = lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let index = match heap.object(file) {
        Some(RObject::Integer(vals)) if vals.len() == 1 => vals[0],
        _ => -1,
    };
    if index == 1 {
        // Stdout writes through the session capture stream exactly as
        // every terminal write arranges.
        heap.emit(&payload);
    } else {
        // GNU's wasopen logic exactly as do_dput arranges: a closed
        // connection opens in write mode for the write and closes again
        // afterward, while an already-open connection keeps its state.
        let was_open = crate::primitives::connections::with_conn(heap, file, |state| state.open)
            .unwrap_or(false);
        crate::primitives::connections::connection_write(heap, interner, file, payload.as_bytes())
            .map_err(RSignal::from)?;
        if !was_open {
            crate::primitives::connections::with_conn(heap, file, |state| {
                state.open = false;
            });
        }
    }
    heap.eval.visible = false;
    Ok(x)
}

/// Emit GNU's `"deparse may be incomplete"` warning for `deparse()` when
/// `WARNINCOMPLETE` is active and the already-evaluated target is not
/// sourceable, without re-evaluating arbitrary argument expressions.
pub(super) fn maybe_warn_deparse_incomplete(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let resolve_no_eval = |heap: &Heap, val: ValueId| -> Option<ValueId> {
        match heap.object(val) {
            Some(RObject::Symbol { name, .. }) => {
                let (_, binding) = r_core::env::lookup(heap, caller_env, *name)?;
                let mut cur = binding.value;
                for _ in 0..32 {
                    match heap.object(cur) {
                        Some(RObject::Promise { value, .. }) if *value != ValueId::UNBOUND => {
                            cur = *value;
                        }
                        Some(RObject::Promise { .. }) => return None,
                        _ => return Some(cur),
                    }
                }
                None
            }
            Some(RObject::Language { .. }) => None,
            _ => Some(val),
        }
    };
    let mut raw_args: Vec<ValueId> = Vec::new();
    let mut tags: Vec<Option<String>> = Vec::new();
    let mut cursor = args;
    while raw_args.len() < 5 {
        let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
            break;
        };
        raw_args.push(car);
        tags.push(match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        });
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let Some(&expr_arg) = raw_args.first() else {
        return Ok(());
    };
    let control_idx = tags
        .iter()
        .position(|t| t.as_deref() == Some("control"))
        .or_else(|| {
            (raw_args.len() > 3 && tags.get(3).and_then(|t| t.as_deref()).is_none()).then_some(3)
        });
    let Some(control_val) = control_idx.and_then(|i| resolve_no_eval(heap, raw_args[i])) else {
        return Ok(());
    };
    let opts: u32 = match heap.object(control_val) {
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0).max(0) as u32,
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0).max(0.0) as u32,
        _ => return Ok(()),
    };
    if opts & r_core::print::WARNINCOMPLETE == 0 {
        return Ok(());
    }
    let Some(target) = resolve_no_eval(heap, expr_arg) else {
        return Ok(());
    };
    if !r_core::print::deparse_is_sourceable(heap, interner, target, opts) {
        signal_warning(heap, interner, "deparse may be incomplete", caller_env)?;
    }
    Ok(())
}

pub(super) fn dget_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // dget parses the file and evaluates the first expression —
    // the write/read roundtrip exactly as GNU.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let path = match heap.object(operands[0]) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            interner.string_text(vals[0]).to_string()
        }
        _ => return Err(EvalError::TypeError("dget requires a file path").into()),
    };
    // The central contract owns the read exactly as every file
    // primitive arranges — virtual bytes, enabled-mode misses,
    // the gated host otherwise.
    let bytes = r_core::vfile::read_file(heap, &path)
        .map_err(|e| RSignal::from(EvalError::Condition(format!("cannot open file: {e}"))))?;
    let source = String::from_utf8_lossy(&bytes).to_string();
    let parsed = parse_source(heap, interner, &source)?;
    let items = match heap.object(parsed) {
        Some(RObject::Expression(items)) => items.clone(),
        _ => Vec::new(),
    };
    match items.first() {
        Some(first) => r_core::eval::eval(heap, interner, *first, caller_env),
        None => Ok(ValueId::NIL),
    }
}
#[cfg(test)]
mod bounded_container_tests {
    use super::*;

    // GNU R 4.7, save(answer, file="pinned.rda", compress="xz") with
    // answer <- c(1L, 2L, NA_integer_). The declared dictionary is 64 MiB.
    const WORKSPACE: &[u8] = include_bytes!("../../tests/fixtures/gnu-large-window.rda");

    #[test]
    fn raw_frames_reuse_the_input_and_restore_it_on_error() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let answer = heap.alloc(RObject::Integer(vec![42]));
        let mut bytes = r_core::gnuser::encode_rds(
            &heap,
            &interner,
            answer,
            r_core::gnuser::WireFormat::Xdr,
            3,
            &gnu_prim_name,
        );
        bytes.resize(16385, 0);
        let ptr = bytes.as_ptr();
        let source = heap.alloc(RObject::Raw(bytes));
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 4);
        heap.limits.node_cap = Some(heap.live_count());
        assert!(matches!(
            read_raw_frame(&mut heap, &mut interner, source, ValueId::NIL,ValueId::NIL),
            Err(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "arena node limit exceeded")
        ));
        heap.limits.node_cap = None;
        heap.arena.gctorture_wait = 1;
        let result =
            read_raw_frame(&mut heap, &mut interner, source, ValueId::NIL, ValueId::NIL).unwrap();
        assert!(heap.arena.gc_requested);
        assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v == &[42]));
        assert!(
            matches!(heap.object(source), Some(RObject::Raw(v)) if v.as_ptr() == ptr && v.len() == 16385)
        );
        assert_eq!(heap.payload_bytes(), base + 4);
        let Some(RObject::Raw(raw)) = heap.object_mut(source) else {
            unreachable!()
        };
        raw[0] = b'?';
        assert!(
            read_raw_frame(&mut heap, &mut interner, source, ValueId::NIL, ValueId::NIL).is_err()
        );
        assert!(
            matches!(heap.object(source), Some(RObject::Raw(v)) if v.as_ptr() == ptr && v[0] == b'?')
        );
    }

    #[test]
    fn connections_advance_in_source_bytes_and_require_explicit_decompression() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        session
            .eval_script(
                r#"
            for (ascii in list(TRUE, FALSE, NA)) {
                x <- serialize(42L, NULL, ascii=ascii)
                y <- serialize(17L, NULL, ascii=ascii)
                con <- rawConnection(c(x, y), "rb")
                stopifnot(identical(unserialize(con), 42L), seek(con) == length(x),
                          identical(readRDS(con), 17L), seek(con) == length(x) + length(y))
                close(con)
            }
            packed <- memCompress(serialize(42L, NULL), type="bzip2")
            stopifnot(inherits(tryCatch(unserialize(packed), error=identity), "error"))
            con <- rawConnection(packed, "rb")
            stopifnot(inherits(tryCatch(unserialize(con), error=identity), "error"))
            close(con)
        "#,
            )
            .unwrap();
    }

    #[test]
    fn large_xz_dictionary_is_bounded_without_changing_the_workspace() {
        let mut heap = Heap::new();
        let full = sniff_decompress(WORKSPACE).unwrap();
        assert!(full.starts_with(b"RDX3\n"));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 1024 * 1024);
        assert_eq!(read_xz(Some(&heap), WORKSPACE).unwrap(), full);
        let mut damaged = WORKSPACE.to_vec();
        damaged[20] ^= 1;
        assert!(read_xz(Some(&heap), &damaged).is_err());
        assert!(read_xz(Some(&heap), &WORKSPACE[..WORKSPACE.len() - 2]).is_err());
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 1024);
        assert!(read_xz(Some(&heap), WORKSPACE).is_err());
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 1024 * 1024);
        assert_eq!(read_xz(Some(&heap), WORKSPACE).unwrap(), full);
    }

    #[test]
    fn short_xz_writes_fit_a_bounded_session_and_keep_the_preset() {
        let mut heap = Heap::new();
        let encode = |heap: &Heap| encode_xz(heap, b"test", lzma_rust2::XzOptions::with_preset(9));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 1024);
        assert!(encode(&heap).is_err());
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 16 * 1024 * 1024);
        let packed = encode(&heap).unwrap();
        assert_eq!(packed[16], 28);
        assert_eq!(read_xz(Some(&heap), &packed).unwrap(), b"test");
    }

    #[test]
    fn capped_growth_replays_only_when_old_and_new_buffers_cannot_coexist() {
        use std::cell::Cell;
        let bytes = vec![b'x'; 16 * 1024 + 1];
        let opens = Cell::new(0);
        let open = || {
            opens.set(opens.get() + 1);
            bytes.as_slice()
        };
        let mut heap = Heap::new();
        let baseline = heap.payload_bytes();
        for (available, expected_passes) in [(49152, 1), (49151, 2), (16385, 2)] {
            opens.set(0);
            heap.limits.memory_cap_bytes = Some(baseline + available);
            let out = read_payload(Some(&heap), open).unwrap();
            assert_eq!(out, bytes);
            assert!(out.capacity() <= available);
            assert_eq!(opens.get(), expected_passes);
        }
        heap.limits.memory_cap_bytes = Some(baseline + 16384);
        assert_eq!(
            read_payload(Some(&heap), open).unwrap_err().kind(),
            std::io::ErrorKind::OutOfMemory
        );
        heap.limits.memory_cap_bytes = Some(baseline + bytes.len());
        assert_eq!(read_payload(Some(&heap), open).unwrap(), bytes);
    }

    #[test]
    fn output_budget_covers_all_members_and_can_be_retried() {
        use std::io::Write;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&[b'x'; 8192]).unwrap();
        let members = encoder.finish().unwrap().repeat(2);
        let mut heap = Heap::new();
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 16383);
        assert!(decode_container(&heap, members.clone()).is_err());
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + 16384);
        assert_eq!(decode_container(&heap, members).unwrap(), vec![b'x'; 16384]);
    }
}
