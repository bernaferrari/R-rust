use super::*;

pub(in crate::primitives) fn seek(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let args = eval_args(heap, interner, args, caller, 4)?;
    sink::flush_pending(heap, interner, args[0])?;
    let scalar = |value| {
        r_core::prim::reals_of_value(heap, value)?
            .first()
            .copied()
            .ok_or(EvalError::TypeError("invalid seek argument"))
    };
    let offset = scalar(args[1])?;
    let origin = scalar(args[2])? as i32;
    let rw = scalar(args[3])? as i32;
    let previous = with_conn(heap, args[0], |s| -> Result<usize, EvalError> {
        if !s.open {
            return Err(EvalError::TypeError("connection is not open"));
        }
        if s.kind == ConnKind::Pipe {
            return Err(EvalError::TypeError("seek not enabled for this connection"));
        }
        let mut previous = s.cursor;
        if s.kind == ConnKind::File {
            if s.positions.writing {
                s.positions.write = s.cursor;
            } else {
                s.positions.read = s.cursor;
            }
            match rw {
                1 if !s.readable => {
                    return Err(EvalError::TypeError("connection is not open for reading"));
                }
                2 if !s.writable() => {
                    return Err(EvalError::TypeError("connection is not open for writing"));
                }
                1 => {
                    s.positions.writing = false;
                    previous = s.positions.read;
                }
                2 => {
                    s.positions.writing = true;
                    previous = s.positions.write;
                }
                _ => {}
            }
        }
        // GNU file_seek changes direction even on a query, without moving the physical offset.
        if !offset.is_nan() {
            // A query reports the logical offset. Repositioning returns
            // the underlying file offset before discarding buffered input.
            if !s.positions.writing {
                previous = previous.max(s.positions.text_buffer_end);
            }
            let base = match origin {
                2 => s.cursor,
                3 if s.kind == ConnKind::File && s.path.is_some() && s.writable() => {
                    r_core::vfile::file_len(heap, &s.description)
                        .map_err(|e| EvalError::Condition(e.to_string()))?
                }
                3 => s.read_buf.len(),
                _ => 0,
            };
            let target = if s.kind == ConnKind::Raw {
                base as f64 + offset
            } else {
                base as f64 + offset.trunc()
            };
            if !target.is_finite() || target >= usize::MAX as f64 {
                return Err(EvalError::TypeError("invalid 'where' argument"));
            }
            if s.kind == ConnKind::Raw && (target < 0.0 || target > s.read_buf.len() as f64) {
                return Err(EvalError::TypeError(
                    "attempt to seek outside the range of the raw connection",
                ));
            }
            if target >= 0.0 {
                s.discard_pushback();
                s.cursor = target as usize;
                if origin != 2 || s.cursor > s.positions.text_buffer_end {
                    s.positions.text_buffer_end = 0;
                }
                if s.positions.writing {
                    s.positions.write = s.cursor;
                } else {
                    s.positions.read = s.cursor;
                }
            }
        }
        Ok(previous)
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    Ok(heap.alloc(RObject::Real(vec![previous as f64])))
}

pub(in crate::primitives) fn is_seekable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller, 1)?[0];
    let answer = if connection_index(heap, con).is_some_and(|i| i < 3) {
        false
    } else {
        with_conn(heap, con, |s| s.kind != ConnKind::Pipe)
            .ok_or(EvalError::TypeError("invalid connection"))?
    };
    Ok(heap.alloc(RObject::Logical(vec![i32::from(answer)])))
}

/// GNU getAllConnections(): the fixed stdin/stdout/stderr indexes followed
/// by every occupied user slot in ascending table order.
pub(in crate::primitives) fn get_all_connections(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let _ = eval_args(heap, interner, args, caller, 0)?;
    let mut indexes = vec![0, 1, 2];
    for (index, slot) in heap.io.connection_table.iter().enumerate().skip(3) {
        if slot.is_some() {
            indexes.push(index as i32);
        }
    }
    Ok(heap.alloc(RObject::Integer(indexes)))
}

/// GNU getConnection(what): coerce the scalar selector to the connection
/// table index and materialize the live object for that slot. User objects
/// are fresh integer vectors carrying the same conn_id external identity and
/// flavor class, so identical(getConnection(i), original) holds exactly as
/// GNU even though the integer vector object itself is newly allocated.
pub(in crate::primitives) fn get_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller, 1)?;
    let coerced = coerce_integer(heap, interner, operands[0], caller)?;
    let index = first_as_integer(heap, coerced);
    if (0..=2).contains(&index) {
        return standard_connection_object(heap, interner, index).map_err(RSignal::from);
    }
    let external = (index >= 3)
        .then_some(index as usize)
        .and_then(|slot| heap.io.connection_table.get(slot).copied().flatten());
    let Some(external) = external else {
        return Err(EvalError::Condition(format!("there is no connection {index}")).into());
    };
    let flavor = match heap.object(external) {
        Some(RObject::External(any)) => any
            .downcast_ref::<ConnCell>()
            .map(|cell| {
                let state = cell.0.borrow();
                match state.kind {
                    ConnKind::Text => "textConnection",
                    ConnKind::Raw => "rawConnection",
                    ConnKind::Pipe => "pipe",
                    ConnKind::File => match state.compression.map(|(codec, _)| codec) {
                        Some(CompressionCodec::Gzip) => "gzfile",
                        Some(CompressionCodec::Bzip2) => "bzfile",
                        Some(CompressionCodec::Xz) => "xzfile",
                        None => "file",
                    },
                }
            })
            .unwrap_or("connection"),
        _ => "connection",
    };
    let conn = heap.alloc(RObject::Integer(vec![index]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string(flavor),
        interner.intern_string("connection"),
    ]));
    let conn = copy_with_attrib(heap, interner, conn, "class", class).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, conn, "conn_id", external).map_err(RSignal::from)
}

pub(in crate::primitives) fn connection_summary(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller, 1)?[0];
    let (description, class, mode, binary, open, read, write) = match connection_index(heap, con) {
        Some(i @ 0..=2) => (
            ["stdin", "stdout", "stderr"][i].to_owned(),
            "terminal".into(),
            if i == 0 { "r" } else { "w" }.into(),
            false,
            true,
            i == 0,
            i != 0,
        ),
        _ => {
            let class = class_vector(heap, interner, con)
                .into_iter()
                .next()
                .unwrap_or_default();
            with_conn(heap, con, |s| {
                (
                    s.description.clone(),
                    class,
                    if s.mode.is_empty() {
                        "r".into()
                    } else {
                        s.mode.clone()
                    },
                    s.binary(),
                    s.open,
                    s.readable || !s.open,
                    s.writable() || !s.open,
                )
            })
            .ok_or(EvalError::TypeError("invalid connection"))?
        }
    };
    let fields = [
        ("description", description.as_str()),
        ("class", class.as_str()),
        ("mode", mode.as_str()),
        ("text", if binary { "binary" } else { "text" }),
        ("opened", if open { "opened" } else { "closed" }),
        ("can read", if read { "yes" } else { "no" }),
        ("can write", if write { "yes" } else { "no" }),
    ];
    let entries = fields
        .into_iter()
        .map(|(name, text)| {
            (
                name,
                heap.alloc(RObject::String(vec![interner.intern_string(text)])),
            )
        })
        .collect();
    r_core::prim::named_list(heap, interner, entries)
}
