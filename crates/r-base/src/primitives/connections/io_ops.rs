use super::file_open::device_error;
use super::lifecycle::ensure_file_write_open;
use super::state::TextEncoding;
use super::text_conn::text_snapshot;
use super::*;

/// `.Internal(pushBack(data, connection, newLine, encoding))` — push character
/// lines back onto an open readable connection so subsequent `readLines()` /
/// `parse()` calls consume them before the underlying buffer.
pub fn push_back_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 4)?;
    if operands.len() < 2 {
        return Err(EvalError::Condition("invalid arguments to 'pushBack'".to_string()).into());
    }
    let data = operands[0];
    let con = operands[1];
    let lines = string_vec(heap, interner, data);
    let ok = with_conn(heap, con, |state| {
        if !state.open || !state.readable {
            return false;
        }
        for line in lines.into_iter().rev() {
            state.pushback.push(line);
        }
        true
    });
    match ok {
        Some(true) => {
            heap.eval.visible = false;
            Ok(ValueId::NIL)
        }
        Some(false) => {
            Err(EvalError::Condition("cannot pushBack on this connection".to_string()).into())
        }
        None => Err(EvalError::Condition("invalid connection".to_string()).into()),
    }
}

/// `.Internal(clearPushBack(connection))` — discard all pushed-back lines.
pub fn clear_push_back_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let con = operands[0];
    if with_conn(heap, con, ConnState::discard_pushback).is_none() {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// `pushBackLength(connection)` — number of lines currently in the pushback stack.
pub fn push_back_length_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let con = operands[0];
    let len = with_conn(heap, con, |state| {
        state.pushback.len() as i32 + i32::from(state.positions.scan_lookahead.is_some())
    })
    .unwrap_or(0);
    Ok(heap.alloc(RObject::Integer(vec![len])))
}

/// Append bytes through a write connection — file connections write
/// through to disk, raw connections grow their in-memory buffer exactly
/// as GNU's raw connection arranges. Direction is checked before any
/// byte moves and real I/O errors propagate instead of being swallowed.
pub(in crate::primitives) fn connection_write_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    text: &str,
) -> Result<(), EvalError> {
    sink::flush_pending(heap, interner, con)?;
    write_text_payload(heap, interner, con, text)
}

pub(super) fn write_text_payload(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    text: &str,
) -> Result<(), EvalError> {
    if with_conn(heap, con, |state| {
        state.text_encoding == TextEncoding::Latin1 && !state.binary()
    })
    .unwrap_or(false)
        && !text.is_ascii()
    {
        let bytes = r_core::locale::translate_char_to_native(
            text.as_bytes(),
            r_core::intern::EncMark::Utf8,
            r_core::locale::NativeEncoding::Latin1,
        )
        .map_err(EvalError::TypeError)?;
        write_payload(heap, interner, con, &bytes)
    } else {
        write_payload(heap, interner, con, text.as_bytes())
    }
}

pub fn connection_write(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    bytes: &[u8],
) -> Result<(), EvalError> {
    sink::flush_pending(heap, interner, con)?;
    write_payload(heap, interner, con, bytes)
}

fn write_payload(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    bytes: &[u8],
) -> Result<(), EvalError> {
    // Terminal indexes write through the runtime output/error channel;
    // stdout routes through heap.emit so sink diversion and the output cap
    // observe exactly the same byte stream as ordinary R output.
    if let Some(index) = connection_index(heap, con) {
        match index {
            1 => {
                match std::str::from_utf8(bytes) {
                    Ok(text) => heap.emit(text),
                    Err(_) => heap.io.emit_bytes(bytes),
                }
                return Ok(());
            }
            2 => {
                match std::str::from_utf8(bytes) {
                    Ok(text) => heap.io.emit_message(text),
                    Err(_) => heap.io.emit_message_bytes(bytes),
                }
                return Ok(());
            }
            0 => return Err(EvalError::TypeError("cannot write to this connection")),
            _ => {}
        }
    }
    ensure_file_write_open(heap, con)?;
    // GNU accepts a filename in place of a connection — the write opens
    // the path directly, truncating exactly as a freshly opened write
    // connection would.
    if let Some(path) = string_operand(heap, interner, con) {
        return r_core::vfile::write_file(heap, &path, bytes)
            .map_err(|_| EvalError::TypeError("invalid connection"));
    }
    let virtual_fs = heap.io.browser_files_enabled;
    let target = with_conn(heap, con, |state| -> Result<_, EvalError> {
        if !state.open || !state.writable() {
            return Err(EvalError::TypeError("cannot write to this connection"));
        }
        if let Some(mut device) = state.device.take() {
            use std::io::Write;
            if let Err(err) = device.write_all(bytes) {
                // Report this failure once. In particular, close() from an
                // on.exit handler must not retry the partial output.
                let capacity = device.capacity();
                let (file, _) = device.into_parts();
                state.device = Some(std::io::BufWriter::with_capacity(capacity, file));
                return Err(EvalError::Condition(format!(
                    "Error writing to connection:  {}",
                    device_error(&err)
                )));
            }
            state.device = Some(device);
            return Ok(None);
        }
        if state.kind == ConnKind::Pipe {
            state.pipe_buf.extend_from_slice(bytes);
            return Ok(None);
        }
        if state.compression.is_some() {
            let end = state
                .compression_buf
                .len()
                .checked_add(bytes.len())
                .ok_or(EvalError::TypeError("write position overflow"))?;
            heap.check_allocation(bytes.len(), 1)?;
            state.compression_buf.extend_from_slice(bytes);
            state.cursor = end;
            return Ok(None);
        }
        let file = state.kind == ConnKind::File;
        let append = file && state.mode.starts_with('a');
        let pos = if file && !state.positions.writing {
            state.positions.write
        } else {
            state.cursor
        };
        let buffered = state.path.is_none() || state.readable && !state.input.live();
        let start = if append && buffered {
            r_core::vfile::file_len(heap, &state.description)
                .map_err(|e| EvalError::Condition(e.to_string()))?
        } else {
            pos
        };
        let end = start
            .checked_add(bytes.len())
            .ok_or(EvalError::TypeError("write position overflow"))?;
        if buffered && end > state.read_buf.len() && !bytes.is_empty() {
            if file
                && state.path.is_none()
                && virtual_fs
                && end > r_core::support::MAX_BROWSER_FILE_BYTES
            {
                return Err(EvalError::TypeError("file exceeds browser file size limit"));
            }
            let extra = end - state.read_buf.len();
            heap.check_allocation(extra, 1)?;
            state
                .read_buf
                .try_reserve(extra)
                .map_err(|_| EvalError::TypeError("file is too large"))?;
        }
        Ok(Some((state.path.clone(), pos, append, buffered)))
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    let Some((path, pos, append, buffered)) = target else {
        return Ok(());
    };
    if bytes.is_empty() {
        return Ok(());
    }
    let end = if let Some(path) = path {
        r_core::vfile::write_file_at(heap, &path, pos, append, bytes)
            .map_err(|e| EvalError::Condition(e.to_string()))?
    } else {
        pos + bytes.len()
    };
    with_conn(heap, con, |state| {
        if state.kind == ConnKind::File && !state.positions.writing {
            state.positions.read = state.cursor;
            state.positions.writing = true;
        }
        state.cursor = end;
        if !buffered {
            return;
        }
        if end > state.read_buf.len() {
            state.read_buf.resize(end, 0);
        }
        state.read_buf[end - bytes.len()..end].copy_from_slice(bytes);
    });
    if let Some(index) = connection_index(heap, con)
        && let Some((env, sym)) = heap.io.text_connection_targets.get(&index).copied()
    {
        let value = text_snapshot(heap, interner, con, false)?;
        r_core::env::mutate_binding_public(heap, env, sym, |b| b.value = value)
            .map_err(|_| EvalError::TypeError("invalid text connection binding"))?;
    }
    Ok(())
}
