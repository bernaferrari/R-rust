use super::*;
use r_core::heap::{OutputDiversion, SinkOwnership};

fn message_type(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: Option<ValueId>,
) -> Result<bool, EvalError> {
    let Some(value) = value.filter(|v| *v != ValueId::NIL) else {
        return Ok(false);
    };
    let Some(RObject::String(values)) = heap.object(value) else {
        return Err(EvalError::TypeError(
            "'arg' must be NULL or a character vector",
        ));
    };
    if let [a, b] = values.as_slice()
        && interner.string_text(*a) == "output"
        && interner.string_text(*b) == "message"
    {
        return Ok(false);
    }
    let [arg] = values.as_slice() else {
        return Err(EvalError::TypeError("'arg' must be of length 1"));
    };
    let arg = interner.string_text(*arg);
    if !arg.is_empty() {
        if "output".starts_with(arg) {
            return Ok(false);
        }
        if "message".starts_with(arg) {
            return Ok(true);
        }
    }
    let quotes = attributes::squote_marks(heap, interner);
    let (l, r) = match quotes.0.as_str() {
        "‘" => ("“", "”"),
        "`" => ("``", "''"),
        _ => ("\"", "\""),
    };
    Err(EvalError::Condition(format!(
        "'arg' should be one of {l}output{r}, {l}message{r}"
    )))
}

pub(in crate::primitives) fn sink_number(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let args = bind_formals(heap, interner, args, caller_env, &["type"])?;
    let depth = if message_type(heap, interner, args[0])? {
        heap.io
            .message_diversion
            .as_ref()
            .and_then(|dest| connection_index(heap, dest.connection))
            .unwrap_or(2)
    } else {
        heap.io.output_diversions.len()
    };
    Ok(heap.alloc(RObject::Integer(vec![depth as i32])))
}

fn check_connection(heap: &Heap, interner: &SymbolInterner, con: ValueId) -> Result<(), EvalError> {
    if !is_connection(heap, con)
        || get_attrib(heap, interner, con, "conn_id")
            .is_some_and(|id| Some(id) != connection_external(heap, con))
    {
        return Err(EvalError::TypeError("invalid connection"));
    }
    Ok(())
}

fn split_flag(
    heap: &Heap,
    interner: &SymbolInterner,
    value: Option<ValueId>,
    message: bool,
) -> Result<bool, EvalError> {
    let Some(value) = value else { return Ok(false) };
    let split = match heap.object(value) {
        Some(RObject::String(s)) => s.first().and_then(|id| match interner.string_text(*id) {
            "TRUE" | "T" | "True" | "true" => Some(true),
            "FALSE" | "F" | "False" | "false" => Some(false),
            _ => None,
        }),
        _ => coerce_logical_scalar(heap, value).ok().flatten(),
    }
    .ok_or(EvalError::TypeError(if message {
        "missing value where TRUE/FALSE needed"
    } else {
        "invalid 'split' argument"
    }))?;
    if message && split {
        return Err(EvalError::TypeError("cannot split the message connection"));
    }
    Ok(split)
}

fn destination(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    file: ValueId,
    append: bool,
    capture: bool,
    caller_env: ValueId,
) -> Result<(ValueId, SinkOwnership), RSignal> {
    let mode = if append { "a" } else { "w" };
    if let Some(RObject::String(paths)) = heap.object(file) {
        let [path] = paths.as_slice() else {
            return Err(EvalError::TypeError("invalid 'description' argument").into());
        };
        let path = interner.string_text(*path).to_owned();
        let con = open_file_connection(heap, interner, path, mode.into(), "file", caller_env)?;
        return Ok((con, SinkOwnership::Created));
    }
    if !class_contains(heap, interner, file, "connection") {
        return Err(EvalError::TypeError(if capture {
            "'file' must be NULL, a character string or a connection"
        } else {
            "'file' must be NULL, a connection or a character string"
        })
        .into());
    }
    check_connection(heap, interner, file)?;
    if connection_index(heap, file) == Some(0) {
        return Err(EvalError::TypeError("cannot switch output to stdin").into());
    }
    if let Some((open, writable)) = with_conn(heap, file, |state| (state.open, state.writable())) {
        if !open {
            open_connection(heap, interner, file, mode.into(), caller_env)?;
            return Ok((
                file,
                if capture {
                    SinkOwnership::Created
                } else {
                    SinkOwnership::Opened
                },
            ));
        }
        if !writable {
            return Err(EvalError::TypeError("cannot write to this connection").into());
        }
    }
    Ok((file, SinkOwnership::Borrowed))
}

fn write_pending(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    text: &str,
) -> Result<(), EvalError> {
    check_connection(heap, interner, con)?;
    if !text.is_empty() {
        write_text_payload(heap, interner, con, text)?;
    }
    Ok(())
}

pub(super) fn flush_pending(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
) -> Result<(), EvalError> {
    let Some(index) = connection_index(heap, con) else {
        return Ok(());
    };
    if index < 3 {
        return Ok(());
    }
    for i in 0..heap.io.output_diversions.len() {
        let sink = heap.io.output_diversions[i].connection;
        if connection_index(heap, sink) == Some(index) {
            let text = std::mem::take(&mut heap.io.output_diversions[i].text);
            write_pending(heap, interner, sink, &text)?;
        }
    }
    if let Some(dest) = heap.io.message_diversion.as_ref()
        && connection_index(heap, dest.connection) == Some(index)
        && let Some(dest) = heap.io.message_diversion.as_mut()
    {
        let con = dest.connection;
        let text = std::mem::take(&mut dest.text);
        write_pending(heap, interner, con, &text)?;
    }
    Ok(())
}

// Release the connection even if writing its buffered output failed. An
// explicitly opened caller connection stays open. sink(file(path)) only
// borrows a deferred handle, while capture.output owns the open/close pair.
fn finish(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    dest: OutputDiversion,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let con = dest.connection;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(con);
    check_connection(heap, interner, con)?;
    let written = write_pending(heap, interner, con, &dest.text);
    let closed = match dest.ownership {
        SinkOwnership::Created => close_connection(heap, interner, con, caller_env).map(|_| ()),
        SinkOwnership::Opened => {
            let compressed = finish_compressed_write(heap, con);
            let _ = with_conn(heap, con, |state| state.open = false);
            compressed.map(|_| ()).map_err(RSignal::from)
        }
        SinkOwnership::Borrowed => Ok(()),
    };
    written?;
    closed
}

fn reset_message(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    if let Some(dest) = heap.io.message_diversion.take() {
        finish(heap, interner, dest, caller_env)?;
    }
    Ok(())
}

pub fn sink_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_matched_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        &["file", "append", "type", "split"],
        &roots,
    )?;
    let file = args[0].unwrap_or(ValueId::NIL);
    let message = message_type(heap, interner, args[2])?;
    let split = split_flag(heap, interner, args[3], message)?;
    if message {
        if file != ValueId::NIL
            && (!class_contains(heap, interner, file, "connection")
                || with_conn(heap, file, |s| !s.open) == Some(true))
        {
            return Err(
                EvalError::TypeError("'file' must be NULL or an already open connection").into(),
            );
        }
        if file != ValueId::NIL {
            check_connection(heap, interner, file)?;
        }
        reset_message(heap, interner, caller_env)?;
        if file != ValueId::NIL && connection_index(heap, file) != Some(2) {
            heap.io.message_diversion = Some(OutputDiversion {
                connection: file,
                ..Default::default()
            });
        }
    } else if file == ValueId::NIL {
        if let Some(dest) = heap.io.output_diversions.pop() {
            finish(heap, interner, dest, caller_env)?;
        } else {
            signal_warning(heap, interner, "no sink to remove", caller_env)?;
        }
    } else {
        if heap.io.output_diversions.len() >= 19 {
            return Err(EvalError::TypeError("sink stack is full").into());
        }
        let append = args[1].is_some_and(|v| logical_scalar(heap, v));
        let (connection, ownership) = destination(heap, interner, file, append, false, caller_env)?;
        heap.io.output_diversions.push(OutputDiversion {
            connection,
            ownership,
            split,
            text: String::new(),
        });
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(in crate::primitives) fn capture_output_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    let mut exprs = Vec::new();
    let mut options = [None; 4];
    for (expr, tag) in raw_args_tagged(heap, args) {
        let key = pairlist_tag_text(heap, interner, tag);
        if let Some(i) = ["file", "append", "type", "split"]
            .iter()
            .position(|&s| s == key)
        {
            if options[i].replace(expr).is_some() {
                return Err(EvalError::Condition(format!(
                    "formal argument \"{key}\" matched by multiple actual arguments"
                ))
                .into());
            }
        } else {
            exprs.push(expr);
        }
    }
    let force = |heap: &mut Heap, interner: &mut SymbolInterner, index: usize| {
        options[index]
            .map(|v| force_arg(heap, interner, v, caller_env).map(|id| roots.protect(id)))
            .transpose()
    };
    let kind = force(heap, interner, 2)?;
    let message = message_type(heap, interner, kind)?;
    let file = force(heap, interner, 0)?.unwrap_or(ValueId::NIL);
    let append = if matches!(heap.object(file), Some(RObject::String(_)))
        || with_conn(heap, file, |s| !s.open) == Some(true)
    {
        match force(heap, interner, 1)? {
            Some(v) => coerce_logical_scalar(heap, v)?.ok_or(EvalError::TypeError(
                "missing value where TRUE/FALSE needed",
            ))?,
            None => false,
        }
    } else {
        false
    };
    let split = force(heap, interner, 3)?;
    let split = split_flag(heap, interner, split, message)?;
    if message {
        reset_message(heap, interner, caller_env)?;
    } else if heap.io.output_diversions.len() >= 19 {
        return Err(EvalError::TypeError("sink stack is full").into());
    }
    let (connection, ownership) = if file == ValueId::NIL {
        let con =
            make_text_connection(heap, interner, "rval".into(), "w".into(), Vec::new(), None)?;
        (con, SinkOwnership::Created)
    } else {
        destination(heap, interner, file, append, true, caller_env)?
    };
    roots.protect(connection);
    let index = heap.io.output_diversions.len();
    // The capture owns cleanup even when the body explicitly pops a sink.
    let dest = OutputDiversion {
        connection,
        split,
        ..Default::default()
    };
    if message {
        heap.io.message_diversion = Some(dest);
    } else {
        heap.io.output_diversions.push(dest);
    }
    let result = (|| -> Result<(), RSignal> {
        for arg in exprs {
            let frame = heap.eval.eval_roots.frame();
            let value = frame.protect(eval(heap, interner, arg, caller_env)?);
            if heap.eval.visible {
                printing::print_value_through_base_print(heap, interner, value, caller_env)?;
            }
        }
        Ok(())
    })();
    let dest = if message {
        heap.io.message_diversion.take()
    } else if heap
        .io
        .output_diversions
        .get(index)
        .is_some_and(|d| d.connection == connection)
    {
        Some(heap.io.output_diversions.remove(index))
    } else {
        None
    };
    let written = dest
        .map(|d| finish(heap, interner, d, caller_env))
        .transpose();
    let captured = if file == ValueId::NIL && result.is_ok() && written.is_ok() {
        text_connection_value(heap, interner, connection, true).map(|v| roots.protect(v))
    } else {
        Ok(ValueId::NIL)
    };
    let close = if matches!(ownership, SinkOwnership::Created)
        && check_connection(heap, interner, connection).is_ok()
    {
        close_connection(heap, interner, connection, caller_env)
    } else {
        Ok(ValueId::NIL)
    };
    result?;
    written?;
    close?;
    heap.eval.visible = file == ValueId::NIL;
    captured.map_err(RSignal::from)
}
