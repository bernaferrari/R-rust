use super::file_open::check_file_target;
use super::state::TextEncoding;
use super::*;

/// `readLines(con)`: the file's lines as a character vector, trailing
/// newline not producing a spurious empty final element — GNU exactly.
// Text files can use CR, LF, or a single CRLF as the line terminator.
pub(super) fn text_line_records(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], usize)> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let end = bytes.iter().position(|b| matches!(b, b'\r' | b'\n'));
        let line = &bytes[..end.unwrap_or(bytes.len())];
        let consumed = match end {
            Some(index) if bytes[index..].starts_with(b"\r\n") => index + 2,
            Some(index) => index + 1,
            None => bytes.len(),
        };
        bytes = &bytes[consumed..];
        Some((line, consumed))
    })
}

// GNU asVecSize consumes the first element. A negative count asks for
// every remaining line, while -999 is the invalid-size sentinel.
pub(super) fn read_lines_limit(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<Option<usize>, RSignal> {
    match coercion::vector_size(heap, interner, value, caller_env)? {
        -999 => Err(EvalError::TypeError("invalid 'n' argument").into()),
        n if n < 0 => Ok(None),
        n => Ok(Some(usize::try_from(n).unwrap_or(usize::MAX))),
    }
}

pub fn readlines_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let slots = r_core::prim::eval_matched_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        &["con", "n", "ok", "warn", "encoding", "skipNul"],
        &roots,
    )?;
    let con_arg = slots[0].unwrap_or(ValueId::NIL);
    let n_limit = slots[1]
        .map(|v| read_lines_limit(heap, interner, v, caller_env))
        .transpose()?
        .flatten();
    let flag = |value: Option<ValueId>, default: bool, message| {
        let Some(value) = value else {
            return Ok(default);
        };
        let result = match heap.object(value) {
            Some(RObject::String(v)) => v.first().and_then(|s| match interner.string_text(*s) {
                "TRUE" | "True" | "true" | "T" => Some(true),
                "FALSE" | "False" | "false" | "F" => Some(false),
                _ => None,
            }),
            _ => coerce_logical_scalar(heap, value).ok().flatten(),
        };
        result.ok_or(EvalError::TypeError(message))
    };
    let ok = flag(slots[2], true, "invalid 'ok' argument")?;
    let warn_incomplete = flag(slots[3], true, "invalid 'warn' argument")?;
    let enc_mark = if let Some(enc) = slots[4] {
        let Some(RObject::String(v)) = heap.object(enc) else {
            return Err(EvalError::TypeError("invalid 'encoding' value").into());
        };
        if v.len() != 1 {
            return Err(EvalError::TypeError("invalid 'encoding' value").into());
        }
        match interner.string_text(v[0]) {
            "UTF-8" => r_core::intern::EncMark::Utf8,
            "latin1" => r_core::intern::EncMark::Latin1,
            "bytes" => r_core::intern::EncMark::Bytes,
            _ => r_core::intern::EncMark::Unknown,
        }
    } else {
        r_core::intern::EncMark::Unknown
    };
    let skip_nul = flag(slots[5], false, "invalid 'skipNul' argument")?;
    let conn_text_encoding =
        with_conn(heap, con_arg, |state| state.text_encoding).unwrap_or_default();
    let description = with_conn(heap, con_arg, |state| state.description.clone())
        .or_else(|| string_operand(heap, interner, con_arg));
    let content: Vec<u8> = if connection_index(heap, con_arg) == Some(0) {
        if let Some(stdin) = heap.io.script_stdin.as_mut() {
            let rest = &stdin.bytes[stdin.cursor.min(stdin.bytes.len())..];
            let count = match n_limit {
                Some(n) => text_line_records(rest)
                    .take(n)
                    .map(|(_, consumed)| consumed)
                    .sum(),
                None => rest.len(),
            };
            let chunk = rest[..count].to_vec();
            stdin.cursor += count;
            chunk
        } else {
            // Batch stdin with no attached script stream is at EOF exactly as
            // GNU's non-interactive terminal connection — character(0).
            Vec::new()
        }
    } else if is_connection(heap, con_arg) {
        if with_conn(heap, con_arg, |s| {
            !s.open && matches!(s.kind, ConnKind::File | ConnKind::Unz)
        }) == Some(true)
        {
            open_connection(heap, interner, con_arg, "r".to_string(), caller_env)?;
            heap.eval.visible = true;
        }
        // Connection reads stream from the cursor exactly as GNU — the
        // position advances past everything read so repeated calls
        // continue where the last stopped.
        let cell =
            connection_cell(heap, con_arg).ok_or(EvalError::TypeError("invalid connection"))?;
        let mut state = cell
            .0
            .try_borrow_mut()
            .map_err(|_| EvalError::TypeError("invalid connection"))?;
        if !state.open || !state.readable {
            return Err(EvalError::TypeError("invalid connection").into());
        }
        state.begin_read();
        let mut buf: Vec<u8> = Vec::new();
        let mut pb_taken = 0usize;
        while !state.pushback.is_empty() {
            if let Some(lim) = n_limit
                && pb_taken >= lim
            {
                break;
            }
            if let Some(line) = state.pushback.pop() {
                let extra = line.len().saturating_add(1);
                heap.check_allocation(buf.len().saturating_add(extra), 1)?;
                buf.try_reserve_exact(extra)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                buf.extend_from_slice(line.as_bytes());
                buf.push(b'\n');
                pb_taken += 1;
            }
        }
        let remaining = n_limit.map(|n| n.saturating_sub(pb_taken));
        if remaining != Some(0) {
            if let Some(prefix) = state.take_scan_prefix() {
                let mut tmp = [0u8; 4];
                buf.extend_from_slice(prefix.encode_utf8(&mut tmp).as_bytes());
            }
            let window = state.window(heap, remaining.map_or(Request::All, Request::Lines))?;
            let rest = state.remaining(&window);
            let count = match remaining {
                Some(n) => text_line_records(rest)
                    .take(n)
                    .map(|(_, consumed)| consumed)
                    .sum(),
                None => rest.len(),
            };
            let bytes = &rest[..count];
            heap.check_allocation(buf.len().saturating_add(bytes.len()), 1)?;
            buf.try_reserve_exact(bytes.len())
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            buf.extend_from_slice(bytes);
            let start = state.cursor;
            state.cursor += count;
            let end = state.input_len(heap)?;
            state.finish_text_read(start, end);
        }
        buf
    } else {
        let path = string_operand(heap, interner, con_arg).ok_or(EvalError::TypeError(
            "readLines connection must be a filename",
        ))?;
        check_file_target(heap, interner, caller_env, &path, &path, "r", "file")?;
        let (source, plain) =
            FileInput::open_reporting(heap, interner, caller_env, &path, &path, "r", "file")?;
        let window = source.window(heap, 0, n_limit.map_or(Request::All, Request::Lines))?;
        window.map_or(plain, |w| w.bytes)
    };
    let _content = heap.reserve_workspace(content.capacity())?;
    let count = text_line_records(&content)
        .take(n_limit.unwrap_or(usize::MAX))
        .count();
    heap.check_allocation(count, size_of::<r_core::intern::InternedStr>())?;
    let mut incomplete = false;
    let mut lines = Vec::new();
    lines
        .try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for (index, (bytes, consumed)) in text_line_records(&content).take(count).enumerate() {
        incomplete = bytes.len() == consumed;
        let mut stripped: Vec<u8>;
        let _scratch;
        let line_bytes: &[u8] = match bytes.iter().position(|&b| b == 0) {
            None => bytes,
            Some(pos) if !skip_nul => {
                if warn_incomplete {
                    signal_warning(
                        heap,
                        interner,
                        &format!("line {} appears to contain an embedded nul", index + 1),
                        caller_env,
                    )?;
                }
                &bytes[..pos]
            }
            Some(_) => {
                _scratch = heap.reserve_workspace(bytes.len())?;
                stripped = Vec::new();
                stripped
                    .try_reserve_exact(bytes.len())
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                stripped.extend(bytes.iter().copied().filter(|&b| b != 0));
                &stripped
            }
        };
        // GNU do_readLines tests the first returned record of each call
        // after skipNul filtering, even when the connection is midstream.
        let line_bytes = if index == 0
            && (conn_text_encoding == TextEncoding::Utf8Bom
                || heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8)
        {
            line_bytes
                .strip_prefix(&[0xEF, 0xBB, 0xBF])
                .unwrap_or(line_bytes)
        } else {
            line_bytes
        };
        lines.push(interner.intern_bytes_marked(line_bytes, enc_mark));
    }
    if warn_incomplete && incomplete {
        let where_ = description.unwrap_or_default();
        signal_warning(
            heap,
            interner,
            &format!("incomplete final line found on '{where_}'"),
            caller_env,
        )?;
    }
    // A failed short read still consumes the lines it found.
    if !ok && n_limit.is_none_or(|required| lines.len() < required) {
        return Err(EvalError::TypeError("too few lines read in readLines").into());
    }
    Ok(heap.alloc(RObject::String(lines)))
}
