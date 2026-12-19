use super::state::{FilePositions, TextEncoding, make_connection_object};
use super::*;

/// file(path, mode) — create the connection exactly as GNU: write modes
/// truncate the target immediately. Ordinary input reads live file windows.
pub fn file_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "description",
            "open",
            "blocking",
            "encoding",
            "method",
            "raw",
        ],
    )?;
    let path = match bound[0] {
        Some(id) => string_operand(heap, interner, id).ok_or(EvalError::TypeError(
            "'description' must be a character string",
        ))?,
        None => String::new(),
    };
    let mode = bound[1]
        .and_then(|id| string_operand(heap, interner, id))
        .unwrap_or_default();
    if path.is_empty() && !matches!(mode.as_str(), "" | "w+" | "w+b") {
        signal_warning(
            heap,
            interner,
            r#"file("") only supports open = "w+" and open = "w+b": using the former"#,
            caller_env,
        )?;
    }
    // GNU validates the marked encoding before registering the connection:
    // an unknown encoding raises "invalid connection" and leaves no table entry behind.
    let encoding = bound[3]
        .and_then(|id| string_operand(heap, interner, id))
        .unwrap_or_default();
    let text_encoding = TextEncoding::parse(&encoding)
        .ok_or_else(|| EvalError::Condition("invalid connection".to_string()))?;
    if !bound[5].is_some_and(|v| logical_scalar(heap, v)) && system::directory_exists(heap, &path) {
        signal_warning(
            heap,
            interner,
            &format!("'raw = FALSE' but '{path}' is not a regular file"),
            caller_env,
        )?;
    }
    heap.eval.visible = true;
    let connection = open_file_connection(
        heap,
        interner,
        path.clone(),
        mode.clone(),
        "file",
        caller_env,
    )?;
    let decoded_utf16 = if text_encoding.is_utf16()
        && !mode.contains('b')
        && !mode.is_empty()
        && (mode.starts_with('r') || mode.contains('+'))
    {
        r_core::vfile::read_file(heap, &path)
            .ok()
            .map(|raw| text_encoding.decode_utf16(&raw))
    } else {
        None
    };
    with_conn(heap, connection, |state| {
        state.text_encoding = text_encoding;
        if let Some(decoded) = decoded_utf16 {
            state.input = FileInput::default();
            state.read_buf = decoded;
            state.cursor = 0;
        }
    });
    Ok(connection)
}

// Character devices are streams. A positioned write can fail before it
// reaches the device and loses the distinction between a failed write
// and a failed close. Keep their output buffered like a C FILE stream.
#[cfg(unix)]
fn device_stream(
    heap: &Heap,
    path: &str,
) -> Result<Option<std::io::BufWriter<std::fs::File>>, EvalError> {
    use std::os::unix::fs::FileTypeExt;
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) {
        return Ok(None);
    }
    let host = r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), path)
        .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
    if !std::fs::metadata(&host).is_ok_and(|m| m.file_type().is_char_device()) {
        return Ok(None);
    }
    heap.check_allocation(4096, 1)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(host)
        .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
    if !file
        .metadata()
        .is_ok_and(|m| m.file_type().is_char_device())
    {
        return Err(EvalError::TypeError("cannot open the connection"));
    }
    Ok(Some(std::io::BufWriter::with_capacity(4096, file)))
}

pub(super) fn device_error(err: &std::io::Error) -> String {
    let message = err.to_string();
    if let Some((text, _)) = message.split_once(" (os error ") {
        text.to_owned()
    } else {
        message
    }
}

pub fn flush_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use std::io::Write;
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    sink::flush_pending(heap, interner, con)?;
    if let Some(Err(err)) =
        with_conn(heap, con, |state| state.device.as_mut().map(Write::flush)).flatten()
    {
        return Err(EvalError::Condition(format!(
            "Error writing to connection:  {}",
            device_error(&err)
        ))
        .into());
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn isatty_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args(heap, interner, args, caller_env, 1)?;
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

pub(in crate::primitives) fn is_incomplete_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    if with_conn(heap, con, |_| ()).is_none() {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    }
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

pub(in crate::primitives) fn truncate_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    let Some(writable) = with_conn(heap, con, |state| state.writable()) else {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    };
    if !writable {
        return Err(
            EvalError::Condition("can only truncate a writable connection".to_string()).into(),
        );
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn check_file_target(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    path: &str,
    description: &str,
    mode: &str,
    flavor: &str,
) -> Result<(), RSignal> {
    if !system::directory_exists(heap, path) {
        return Ok(());
    }
    if flavor != "gzfile" && mode.starts_with(['w', 'a']) {
        return Err(open_error(
            heap,
            interner,
            caller,
            description,
            flavor,
            std::io::ErrorKind::IsADirectory.into(),
        ));
    }
    signal_warning(
        heap,
        interner,
        &format!("cannot open file '{description}': it is a directory"),
        caller,
    )?;
    Err(EvalError::Condition("cannot open the connection".to_owned()).into())
}

pub(super) fn open_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    path: &str,
    flavor: &str,
    error: std::io::Error,
) -> RSignal {
    let reason = system::file_reason(&error);
    let message = match flavor {
        "bzfile" => format!("cannot open bzip2-ed file '{path}', probable reason '{reason}'"),
        "gzfile" | "xzfile" => {
            format!("cannot open compressed file '{path}', probable reason '{reason}'")
        }
        _ => format!("cannot open file '{path}': {reason}"),
    };
    match signal_warning(heap, interner, &message, caller) {
        Err(signal) => signal,
        Ok(()) => EvalError::Condition("cannot open the connection".to_string()).into(),
    }
}

/// Validate before any create/truncate, for both constructors and open().
/// GNU gzip defaults unknown modes to reading. Do not emulate the unsafe
/// interpretation of an embedded 'w' as permission to truncate.
pub(super) fn file_readable(mode: &str, flavor: &str) -> Option<bool> {
    let mut chars = mode.chars();
    let first = chars.next()?;
    if !matches!(first, 'r' | 'w' | 'a')
        || !matches!(
            chars.as_str(),
            "" | "b" | "t" | "+" | "+b" | "b+" | "+t" | "t+"
        )
    {
        return (flavor == "gzfile" && !mode.contains(['w', '+']) && !mode.starts_with('a'))
            .then_some(true);
    }
    Some(first == 'r' || mode.contains('+'))
}

pub(super) fn compressed_flavor(compression: Option<(CompressionCodec, i32)>) -> &'static str {
    match compression {
        Some((CompressionCodec::Gzip, _)) => "gzfile",
        Some((CompressionCodec::Bzip2, _)) => "bzfile",
        Some((CompressionCodec::Xz, _)) => "xzfile",
        None => "file",
    }
}

pub fn open_file_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    path: String,
    mode: String,
    flavor: &str,
    caller_env: ValueId,
) -> EvalResult {
    if path == "\0NA" {
        return Err(EvalError::Condition("invalid 'description' argument".to_string()).into());
    }
    let anonymous = flavor == "file" && path.is_empty();
    let is_stdin = flavor == "file" && path == "stdin";
    let mode = if flavor == "url" && mode.is_empty() {
        "r".to_string()
    } else if anonymous && mode != "w+b" {
        "w+".to_owned()
    } else {
        mode
    };
    let description = path.clone();
    let path = if !anonymous && !is_stdin && heap.io.browser_files_enabled {
        r_core::vfile::browser_absolute(heap, &path)
            .map_err(|_| EvalError::Condition("cannot open the connection".into()))?
    } else {
        path
    };
    let lazy = matches!(flavor, "file" | "gzfile" | "bzfile" | "xzfile") && mode.is_empty();
    let readable = if lazy {
        false
    } else if is_stdin {
        if !matches!(mode.as_str(), "r" | "rt" | "rb") {
            return Err(open_error(
                heap,
                interner,
                caller_env,
                &description,
                flavor,
                std::io::ErrorKind::InvalidInput.into(),
            ));
        }
        true
    } else {
        file_readable(&mode, flavor).ok_or_else(|| {
            open_error(
                heap,
                interner,
                caller_env,
                &description,
                flavor,
                std::io::ErrorKind::InvalidInput.into(),
            )
        })?
    };
    let mut input = FileInput::default();
    let mut read_buf = Vec::new();
    if is_stdin && readable {
        read_buf = read_stdin_bytes(heap);
    } else if !anonymous && !lazy {
        check_file_target(
            heap,
            interner,
            caller_env,
            &path,
            &description,
            &mode,
            flavor,
        )?;
        let existing_append = mode.starts_with('a') && r_core::vfile::file_exists(heap, &path);
        if (mode.starts_with('w') || mode.starts_with('a')) && !existing_append {
            r_core::vfile::write_file(heap, &path, &[]).map_err(|error| {
                open_error(heap, interner, caller_env, &description, flavor, error)
            })?;
        }
        if readable {
            (input, read_buf) = FileInput::open_reporting(
                heap,
                interner,
                caller_env,
                &path,
                &description,
                &mode,
                flavor,
            )?;
        }
    }
    let write = if mode.starts_with('a') {
        r_core::vfile::file_len(heap, &path)
            .map_err(|_| EvalError::Condition("cannot open the connection".into()))?
    } else {
        0
    };
    #[cfg(unix)]
    let device = if flavor == "file" && !anonymous && mode == "w" {
        device_stream(heap, &path)?
    } else {
        None
    };
    #[cfg(not(unix))]
    let device = None;
    let cursor = input.initial_read_position(write);
    let state = ConnState {
        input,
        description,
        path: (!anonymous).then_some(path),
        open: !lazy,
        readable,
        read_buf,
        cursor,
        positions: FilePositions {
            write,
            ..Default::default()
        },
        kind: ConnKind::File,
        mode,
        device,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
        text_encoding: TextEncoding::Native,
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    make_connection_object(heap, interner, cell, flavor).map_err(RSignal::from)
}

pub(super) fn read_stdin_bytes(heap: &mut Heap) -> Vec<u8> {
    if let Some(stdin) = heap.io.script_stdin.as_mut() {
        let rest = stdin.bytes[stdin.cursor.min(stdin.bytes.len())..].to_vec();
        stdin.cursor = stdin.bytes.len();
        return rest;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if !heap.io.browser_files_enabled {
        use std::io::Read;
        let mut buf = Vec::new();
        let _ = std::io::stdin().lock().read_to_end(&mut buf);
        return buf;
    }
    Vec::new()
}
