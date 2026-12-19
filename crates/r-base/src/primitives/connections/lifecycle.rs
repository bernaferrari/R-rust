use super::file_open::file_readable;
use super::file_open::{check_file_target, compressed_flavor, device_error};
use super::state::{FilePositions, TextEncoding, make_connection_object};
use super::*;

/// stdin()/stdout()/stderr() — GNU's terminal connections are the fixed
/// integer indexes 0, 1 and 2 classed as terminal/connection.
pub fn standard_connection_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    _caller_env: ValueId,
    index: i32,
) -> EvalResult {
    let argc = raw_args(heap, args).len();
    if argc != 0 {
        let name = match index {
            0 => "stdin",
            1 => "stdout",
            _ => "stderr",
        };
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to .Internal({name}) which requires 0",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    heap.eval.visible = true;
    standard_connection_object(heap, interner, index).map_err(RSignal::from)
}

/// pipe(description, open, encoding) — command-backed connections. Read
/// pipes materialize the command output at construction; write pipes
/// buffer their payload and feed the command's stdin when close runs.
pub fn pipe_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    system::require_host_process(heap)?;
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    let command = string_operand(heap, interner, operands[0]).ok_or(EvalError::TypeError(
        "'description' must be a character string",
    ))?;
    let mode = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_else(|| "r".to_string());
    let readable = mode.starts_with('r');
    let (read_buf, pipe_status) = if readable {
        let output = system::child_command(heap, "/bin/sh")?
            .arg("-c")
            .arg(&command)
            .output()
            .map_err(|e| EvalError::Condition(format!("cannot open the connection: {e}")))?;
        (output.stdout, Some(output.status.code().unwrap_or(0)))
    } else {
        (Vec::new(), Some(0))
    };
    let state = ConnState {
        input: FileInput::default(),
        description: command.clone(),
        path: Some(command),
        open: true,
        readable,
        read_buf,
        cursor: 0,
        positions: FilePositions::default(),
        kind: ConnKind::Pipe,
        mode,
        device: None,
        pipe_buf: Vec::new(),
        pipe_status,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
        text_encoding: TextEncoding::Native,
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    heap.eval.visible = true;
    make_connection_object(heap, interner, cell, "pipe").map_err(RSignal::from)
}

/// isOpen(con) — GNU errors "invalid connection" on closed connections
/// because close drops the registration; open connections report TRUE.
pub fn isopen_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's mode argument filters the answer: "r"/"read" ask about the
    // read direction, "w"/"write" the write direction — a connection open
    // in the other direction reports FALSE rather than erroring.
    let raw = raw_args(heap, args);
    let mut positional: Vec<ValueId> = Vec::new();
    for expr in &raw {
        let v = eval(heap, interner, *expr, caller_env)?;
        positional.push(force_if_promise(heap, interner, v)?);
    }
    if positional.is_empty() {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    // GNU's internal rw argument is pmatch's integer code: 0 either
    // direction, 1 read, 2 write. Legacy character mode spellings remain
    // accepted for direct pre-conversion callers.
    let rw_code = positional.get(1).and_then(|v| match heap.object(*v) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.first().copied(),
        Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as i32),
        _ => None,
    });
    let mode_query = positional
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v));
    let direction = |readable: bool, writable: bool| -> bool {
        if let Some(code) = rw_code {
            return match code {
                1 => readable,
                2 => writable,
                _ => true,
            };
        }
        match mode_query.as_deref() {
            Some("r") | Some("read") => readable,
            Some("w") | Some("write") | Some("a") | Some("append") => writable,
            _ => true,
        }
    };
    if let Some(index) = connection_index(heap, positional[0])
        && index < 3
    {
        let answer = direction(index == 0, index != 0);
        return Ok(heap.alloc(RObject::Logical(vec![answer as i32])));
    }
    match with_conn(heap, positional[0], |state| {
        (state.open, state.readable, state.writable())
    }) {
        Some((open, readable, writable)) => {
            let answer = open && direction(readable, writable);
            Ok(heap.alloc(RObject::Logical(vec![answer as i32])))
        }
        _ => Err(EvalError::TypeError("invalid connection").into()),
    }
}

/// close(con) — mark closed through the shared cell; the write-through
/// file is already byte-exact on disk.
pub fn close_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    sink::flush_pending(heap, interner, operands[0])?;
    close_connection(heap, interner, operands[0], caller_env)
}

pub(super) fn close_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if let Some(index) = connection_index(heap, con)
        && index < 3
    {
        return Err(EvalError::Condition("cannot close standard connections".to_string()).into());
    }
    if let Some(index) = connection_index(heap, con)
        && let Some((env, sym)) = heap.io.text_connection_targets.get(&index).copied()
    {
        let value = text_connection_value(heap, interner, con, true)?;
        r_core::env::mutate_binding_public(heap, env, sym, |b| {
            b.value = value;
            b.locked = false;
        })
        .map_err(|_| EvalError::TypeError("invalid text connection binding"))?;
        heap.io.text_connection_targets.remove(&index);
    }
    finish_compressed_write(heap, con)?;
    let outcome = with_conn(heap, con, |state| {
        state.close_input();
        let pipe_write = if state.kind == ConnKind::Pipe && !state.readable {
            Some((
                state.path.clone().unwrap_or_default(),
                std::mem::take(&mut state.pipe_buf),
            ))
        } else {
            None
        };
        (pipe_write, state.pipe_status, state.device.take())
    });
    match outcome {
        Some((pipe_write, mut pipe_status, device)) => {
            if let Some((command, payload)) = pipe_write {
                system::require_host_process(heap)?;
                let child = system::child_command(heap, "/bin/sh")?
                    .arg("-c")
                    .arg(&command)
                    .stdin(std::process::Stdio::piped())
                    .spawn();
                match child {
                    Ok(mut child) => {
                        if let Some(mut input) = child.stdin.take() {
                            use std::io::Write;
                            let _ = input.write_all(&payload);
                        }
                        if let Ok(status) = child.wait() {
                            pipe_status = Some(status.code().unwrap_or(0));
                        }
                    }
                    Err(e) => {
                        return Err(EvalError::Condition(format!(
                            "cannot close the pipe connection: {e}"
                        ))
                        .into());
                    }
                }
            }
            if let Some(index) = connection_index(heap, con)
                && index >= 3
                && index < heap.io.connection_table.len()
            {
                heap.io.connection_table[index] = None;
            }
            if let Some(mut writer) = device {
                use std::io::Write;
                if let Err(err) = writer.flush() {
                    // Do not retry a partial write while dropping the writer.
                    drop(writer.into_parts());
                    signal_warning(
                        heap,
                        interner,
                        &format!("Problem closing connection:  {}", device_error(&err)),
                        caller_env,
                    )?;
                }
            }
            heap.eval.visible = false;
            if let Some(status) = pipe_status {
                Ok(heap.alloc(RObject::Integer(vec![status])))
            } else {
                Ok(ValueId::NIL)
            }
        }
        None => Err(EvalError::TypeError("invalid connection").into()),
    }
}

/// Materialize a closed lazy file connection for writing. GNU's cat and
/// writeLines reopen closed write targets in write-text mode; explicit
/// append modes preserve their append direction.
pub(super) fn ensure_file_write_open(heap: &mut Heap, con: ValueId) -> Result<(), EvalError> {
    let needed = with_conn(heap, con, |state| {
        if state.kind == ConnKind::File && !state.open {
            state
                .path
                .clone()
                .map(|path| (path, state.mode.starts_with('a')))
        } else {
            None
        }
    })
    .flatten();
    let Some((path, append)) = needed else {
        return Ok(());
    };
    if heap.io.browser_files_enabled {
        if !append || !r_core::vfile::file_exists(heap, &path) {
            r_core::vfile::write_file(heap, &path, b"")
                .map_err(|_| EvalError::Condition("cannot open the connection".to_owned()))?;
        }
    } else if !append {
        r_core::vfile::write_file(heap, &path, b"")
            .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
    } else {
        use std::io::Write;
        let path = r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), &path)
            .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
        file.write_all(b"")
            .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
    }
    let opened = with_conn(heap, con, |state| {
        state.open = true;
        state.readable = false;
    });
    if opened.is_some() {
        Ok(())
    } else {
        Err(EvalError::TypeError("invalid connection"))
    }
}

fn split_unz_description<'a>(heap: &Heap, desc: &'a str) -> Option<(&'a str, &'a str)> {
    // GNU R formats `unz` descriptions as `paste(zipfile, member, sep = ":")`.
    // Prefer a split whose left-hand side exists as a file (handles Windows
    // drive colons like `C:/a.zip:b.txt`), falling back to the last colon.
    for (idx, _) in desc.rmatch_indices(':') {
        let (left, right) = (&desc[..idx], &desc[idx + 1..]);
        if !left.is_empty() && !right.is_empty() && r_core::vfile::file_exists(heap, left) {
            return Some((left, right));
        }
    }
    desc.rsplit_once(':')
        .filter(|(l, r)| !l.is_empty() && !r.is_empty())
}

pub(in crate::primitives) fn unz_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    let desc = string_operand(heap, interner, operands[0]).ok_or(EvalError::TypeError(
        "'description' must be a character string",
    ))?;
    let mode = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let encoding = operands
        .get(2)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let text_encoding = TextEncoding::parse(&encoding).unwrap_or_default();
    let state = ConnState {
        description: desc,
        path: None,
        open: false,
        readable: false,
        read_buf: Vec::new(),
        input: FileInput::default(),
        cursor: 0,
        positions: FilePositions::default(),
        device: None,
        kind: ConnKind::Unz,
        mode: mode.clone(),
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
        text_encoding,
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    let con = make_connection_object(heap, interner, cell, "unz")?;
    if !mode.is_empty() {
        open_connection(heap, interner, con, mode, caller_env)?;
    }
    heap.eval.visible = true;
    Ok(con)
}

/// Materialize a closed lazy file connection for reading exactly as the
/// first scan use arranges. The logical read cursor starts at zero.
pub(in crate::primitives) fn ensure_file_read_open(
    heap: &mut Heap,
    con: ValueId,
) -> Result<(), EvalError> {
    let unz_desc = with_conn(heap, con, |state| {
        if state.kind == ConnKind::Unz && !state.open {
            Some((
                state.description.clone(),
                state.mode.clone(),
                state.text_encoding,
            ))
        } else {
            None
        }
    })
    .flatten();
    if let Some((desc, mode, text_encoding)) = unz_desc {
        let Some((zipfile, member)) = split_unz_description(heap, &desc) else {
            return Err(EvalError::Condition(
                "cannot open the connection".to_string(),
            ));
        };
        let raw = super::super::foreign::read_zip_member(heap, zipfile, member)
            .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
        let plain = if text_encoding.is_utf16() && !mode.contains('b') {
            text_encoding.decode_utf16(&raw)
        } else {
            raw
        };
        let opened = with_conn(heap, con, |state| {
            state.open = true;
            state.readable = true;
            if state.mode.is_empty() {
                state.mode = "r".to_string();
            }
            state.read_buf = plain;
            state.cursor = 0;
        });
        return if opened.is_some() {
            Ok(())
        } else {
            Err(EvalError::TypeError("invalid connection"))
        };
    }
    let needed = with_conn(heap, con, |state| {
        if state.kind == ConnKind::File && !state.open {
            state.path.clone().map(|path| {
                (
                    path,
                    state.mode.clone(),
                    state.compression.is_some(),
                    state.text_encoding,
                )
            })
        } else {
            None
        }
    })
    .flatten();
    let Some((path, mode, compressed_flavor, text_encoding)) = needed else {
        return Ok(());
    };
    let (input, plain) = if text_encoding.is_utf16() && !mode.contains('b') && !compressed_flavor {
        let raw = r_core::vfile::read_file(heap, &path)
            .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
        (FileInput::default(), text_encoding.decode_utf16(&raw))
    } else {
        FileInput::open(heap, &path, &mode, compressed_flavor)?
    };
    let opened = with_conn(heap, con, |state| {
        state.open = true;
        state.readable = true;
        state.input = input;
        state.positions = FilePositions::default();
        state.read_buf = plain;
        state.cursor = 0;
    });
    if opened.is_some() {
        Ok(())
    } else {
        Err(EvalError::TypeError("invalid connection"))
    }
}

/// `.Internal(open(con, open, blocking))` — open an unopened connection in
/// the requested mode, reading the backing file for read modes or creating /
/// truncating for write modes.
pub fn open_connection_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    let con = operands
        .first()
        .copied()
        .ok_or(EvalError::TypeError("invalid connection"))?;
    let mode_arg = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_else(|| "r".to_string());
    open_connection(heap, interner, con, mode_arg, caller_env)
}

pub(super) fn open_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    mode_arg: String,
    caller_env: ValueId,
) -> EvalResult {
    let Some((already_open, kind, path, description, flavor)) = with_conn(heap, con, |state| {
        (
            state.open,
            state.kind,
            state.path.clone(),
            state.description.clone(),
            compressed_flavor(state.compression),
        )
    }) else {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    };
    if already_open {
        return Err(EvalError::Condition("connection is already open".to_string()).into());
    }
    let mode = if mode_arg.is_empty() {
        "r".to_string()
    } else {
        mode_arg
    };
    let readable = if kind == ConnKind::File {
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
    } else {
        mode.starts_with('r') || mode.contains('+')
    };
    if kind == ConnKind::Unz {
        if !matches!(mode.as_str(), "r" | "rt" | "rb") {
            return Err(EvalError::Condition(
                "unz connections can only be opened for reading".to_string(),
            )
            .into());
        }
        let Some((zipfile, member)) = split_unz_description(heap, &description) else {
            return Err(EvalError::Condition("cannot open the connection".to_string()).into());
        };
        let raw = super::super::foreign::read_zip_member(heap, zipfile, member)?;
        let text_encoding = with_conn(heap, con, |state| state.text_encoding).unwrap_or_default();
        let plain = if text_encoding.is_utf16() && !mode.contains('b') {
            text_encoding.decode_utf16(&raw)
        } else {
            raw
        };
        let _ = with_conn(heap, con, |state| {
            state.open = true;
            state.readable = true;
            state.mode = mode;
            state.read_buf = plain;
            state.cursor = 0;
        });
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    if kind == ConnKind::File {
        let Some(path) = path else {
            return Err(EvalError::Condition("cannot open the connection".to_string()).into());
        };
        if flavor == "file" && path == "stdin" {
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
            let buf = super::file_open::read_stdin_bytes(heap);
            let _ = with_conn(heap, con, |state| {
                state.open = true;
                state.readable = true;
                state.mode = mode;
                state.read_buf = buf;
                state.cursor = 0;
            });
            heap.eval.visible = false;
            return Ok(ValueId::NIL);
        }
        check_file_target(
            heap,
            interner,
            caller_env,
            &path,
            &description,
            &mode,
            flavor,
        )?;
        let append = mode.starts_with('a');
        if mode.starts_with('w') || append && !r_core::vfile::file_exists(heap, &path) {
            r_core::vfile::write_file(heap, &path, &[]).map_err(|error| {
                open_error(heap, interner, caller_env, &description, flavor, error)
            })?;
        }
        let text_encoding = with_conn(heap, con, |state| state.text_encoding).unwrap_or_default();
        let (input, plain) = if readable {
            if text_encoding.is_utf16() && !mode.contains('b') {
                let raw = r_core::vfile::read_file(heap, &path).map_err(|error| {
                    open_error(heap, interner, caller_env, &description, flavor, error)
                })?;
                (FileInput::default(), text_encoding.decode_utf16(&raw))
            } else {
                FileInput::open_reporting(
                    heap,
                    interner,
                    caller_env,
                    &path,
                    &description,
                    &mode,
                    flavor,
                )?
            }
        } else {
            Default::default()
        };
        let write = if append {
            r_core::vfile::file_len(heap, &path).unwrap_or(0)
        } else {
            0
        };
        let _ = with_conn(heap, con, |state| {
            state.open = true;
            state.readable = readable;
            state.mode = mode;
            state.input = input;
            state.read_buf = plain;
            state.cursor = state.input.initial_read_position(write);
            state.positions = FilePositions {
                write,
                ..Default::default()
            };
        });
    } else {
        let _ = with_conn(heap, con, |state| {
            state.open = true;
            state.readable = readable;
            state.mode = mode;
        });
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}
