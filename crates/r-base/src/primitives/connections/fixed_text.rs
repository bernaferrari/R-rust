//! GNU src/main/connections.c do_readchar and do_writechar. The R
//! wrappers own path handling, default widths and as.integer conversion.
use super::*;
use r_core::{
    intern::{EncMark, InternedStr},
    locale::{NativeEncoding, decode_utf8_unit_strict, translate_char_to_native},
};

fn use_bytes(heap: &Heap, interner: &SymbolInterner, arg: ValueId) -> Result<bool, EvalError> {
    super::super::strings::gnu_boolean_scalar(heap, interner, arg)
        .map_err(|_| EvalError::TypeError("invalid 'useBytes' argument"))
}

fn widths(heap: &Heap, value: ValueId) -> Result<&[i32], EvalError> {
    let Some(RObject::Integer(v)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid 'nchars' argument"));
    };
    Ok(v)
}

// Return the number of bytes consumed and the number of characters
// missing. Each missing character contributes exactly one zero byte.
fn prefix(input: &[u8], n: usize, utf8: bool) -> Result<(usize, usize), EvalError> {
    if !utf8 {
        return Ok((input.len().min(n), n.saturating_sub(input.len())));
    }
    let mut pos = 0;
    for i in 0..n {
        if pos == input.len() {
            return Ok((pos, n - i));
        }
        let (_, width) = decode_utf8_unit_strict(input, pos)
            .ok_or(EvalError::TypeError("invalid UTF-8 input in readChar()"))?;
        pos += width;
    }
    Ok((pos, 0))
}

fn encoded(
    heap: &Heap,
    interner: &SymbolInterner,
    id: InternedStr,
    bytes: bool,
) -> Result<Vec<u8>, EvalError> {
    let text = interner.string_bytes(id);
    if text == b"\0NA" {
        return Ok(b"NA".to_vec());
    }
    if bytes || text.contains(&0) {
        return Ok(text.to_vec());
    }
    translate_char_to_native(text, interner.enc_mark(id), heap.io.native_encoding)
        .map_err(EvalError::TypeError)
}

pub fn writechar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller, 5, &roots)?;
    let con = args[1];
    let raw = matches!(heap.object(con), Some(RObject::Raw(_)));
    let bytes = use_bytes(heap, interner, args[4])?;
    let mut suffix = match heap.object(args[3]) {
        Some(RObject::String(v)) if v.len() == 1 => encoded(heap, interner, v[0], bytes)?,
        _ if args[3] == ValueId::NIL => Vec::new(),
        _ => return Err(EvalError::TypeError("invalid 'sep' argument").into()),
    };
    if args[3] != ValueId::NIL {
        suffix.push(0);
    }
    let Some(RObject::String(strings)) = heap.object(args[0]) else {
        return Err(EvalError::TypeError("invalid 'object' argument").into());
    };
    let counts = widths(heap, args[2])?;
    if strings.len() < counts.len() {
        return Err(EvalError::TypeError("'object' is too short").into());
    }
    let mut output = Vec::new();
    let mut padded = 0;
    for (&id, &n) in strings.iter().zip(counts) {
        heap.check_numerical_limits()?;
        let n =
            usize::try_from(n).map_err(|_| EvalError::TypeError("invalid 'nchars' argument"))?;
        let text = encoded(heap, interner, id, bytes)?;
        let utf8 = heap.io.native_encoding == NativeEncoding::Utf8 && !text.contains(&0);
        let (used, pad) =
            prefix(&text, n, utf8).map_err(|_| EvalError::TypeError("invalid multibyte string"))?;
        let end = output
            .len()
            .checked_add(used)
            .and_then(|len| len.checked_add(pad))
            .and_then(|len| len.checked_add(suffix.len()))
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(end, 1)?;
        output
            .try_reserve(end - output.len())
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        output.extend_from_slice(&text[..used]);
        output.resize(end - suffix.len(), 0);
        output.extend_from_slice(&suffix);
        if pad != 0 {
            padded += 1;
        }
    }
    for _ in 0..padded {
        signal_warning(
            heap,
            interner,
            "writeChar: more characters requested than are in the string - will zero-pad",
            caller,
        )?;
    }
    if raw {
        heap.eval.visible = true;
        return Ok(heap.alloc(RObject::Raw(output)));
    }
    let unopened = with_conn(heap, con, |state| !state.open).unwrap_or(false);
    let result = connection_write(heap, interner, con, &output);
    if unopened {
        with_conn(heap, con, |state| state.open = false);
    }
    result?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub fn readchar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller, 3, &roots)?;
    let con = args[0];
    let raw = matches!(heap.object(con), Some(RObject::Raw(_)));
    // Check the direction even for a zero-length request. A lazy file
    // connection opens temporarily for binary reading and stays silent.
    let (unopened, text, can_read_bytes) = if raw {
        (false, false, true)
    } else {
        if matches!(connection_index(heap, con), Some(1 | 2)) {
            return Err(EvalError::TypeError("cannot read from this connection").into());
        }
        with_conn(heap, con, |s| {
            if s.open && !s.readable {
                return Err(EvalError::TypeError("cannot read from this connection"));
            }
            Ok((!s.open, s.open && !s.binary(), s.kind != ConnKind::Text))
        })
        .ok_or(EvalError::TypeError("invalid connection"))??
    };
    if widths(heap, args[1])?.is_empty() {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let bytes = use_bytes(heap, interner, args[2])?;
    let utf8 = heap.io.native_encoding == NativeEncoding::Utf8 && !bytes;
    if text {
        // Handlers can collect, read recursively, or close the connection.
        // Never hold the RefCell borrow or follow a reused table index.
        let original =
            connection_external(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
        roots.protect(original);
        signal_warning(
            heap,
            interner,
            "text connection used with readChar(), results may be incorrect",
            caller,
        )?;
        if connection_external(heap, con) != Some(original) {
            return Err(EvalError::TypeError("invalid connection").into());
        }
    }
    if unopened {
        ensure_file_read_open(heap, con)?;
    }
    let limit = widths(heap, args[1])?
        .iter()
        .take_while(|&&n| n >= 0)
        .fold(0usize, |sum, &n| sum.saturating_add(n as usize));
    let request = Request::Bytes(if utf8 { limit.saturating_mul(4) } else { limit });
    let window = if raw {
        None
    } else {
        read_window(heap, con, request)?
    };
    let counts = widths(heap, args[1])?;
    let mut nul = false;
    let mut decode = |input: &[u8], cursor: &mut usize| -> Result<_, EvalError> {
        let mut out = Vec::new();
        for &n in counts {
            heap.check_numerical_limits()?;
            let n = usize::try_from(n)
                .map_err(|_| EvalError::TypeError("invalid 'nchars' argument"))?;
            // The multibyte decoder reads one character at a time. The byte
            // decoder still invokes the connection for a zero-byte request.
            if !can_read_bytes && (n != 0 || !utf8) {
                return Err(EvalError::TypeError(
                    "'read' not enabled for this connection",
                ));
            }
            let remaining = &input[(*cursor).min(input.len())..];
            if remaining.is_empty() && n != 0 {
                break;
            }
            let (used, _) = prefix(remaining, n, utf8)?;
            let mut record = &remaining[..used];
            *cursor += used;
            if let Some(i) = record.iter().position(|&byte| byte == 0) {
                if raw {
                    let escaped =
                        super::super::iconv::encode_string_for_nul_diagnostic(record, false);
                    return Err(EvalError::ByteCondition(
                        format!("embedded nul in string: '{escaped}'").into_bytes(),
                    ));
                }
                nul = true;
                record = &record[..i];
            }
            heap.check_allocation(out.len() + 1, size_of::<InternedStr>())?;
            out.try_reserve(1)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            out.push(interner.intern_bytes_marked(record, EncMark::Unknown));
        }
        Ok(out)
    };
    let output = if let Some(RObject::Raw(src)) = heap.object(con) {
        decode(src, &mut 0)
    } else {
        with_conn(heap, con, |s| {
            if !s.open || !s.readable {
                return Err(EvalError::TypeError("cannot read from this connection"));
            }
            s.begin_read();
            let mut used = 0;
            let result = decode(s.remaining(&window), &mut used);
            s.cursor += used;
            if unopened {
                s.close_input();
            }
            result
        })
        .ok_or(EvalError::TypeError("invalid connection"))?
    }?;
    if nul {
        signal_warning(
            heap,
            interner,
            "truncating string with embedded nuls",
            caller,
        )?;
    }
    Ok(heap.alloc(RObject::String(output)))
}
