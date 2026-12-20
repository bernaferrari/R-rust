use super::state::{FilePositions, TextEncoding, make_connection_object};
use super::*;

pub(in crate::primitives) fn text_connection(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, names, args, env, 5)?;
    let description = string_operand(heap, names, values[0]).unwrap_or_default();
    let mode = string_operand(heap, names, values[2]).unwrap_or_default();
    let readable = mode.is_empty() || mode.starts_with('r');
    let mut target = None;
    let lines = if readable {
        if !matches!(heap.object(values[1]), Some(RObject::String(_))) {
            return Err(EvalError::TypeError("invalid 'text' argument").into());
        }
        string_vec(heap, names, values[1])
    } else if mode.starts_with('w') || mode.starts_with('a') {
        if values[1] != ValueId::NIL {
            let label = string_operand(heap, names, values[1])
                .ok_or(EvalError::TypeError("invalid 'text' argument"))?;
            let sym = names.intern_symbol(&label);
            target = Some((values[3], sym));
        }
        target
            .and_then(|(env, sym)| r_core::env::lookup_in_frame(heap, env, sym))
            .filter(|_| mode.starts_with('a'))
            .map(|b| string_vec(heap, names, b.value))
            .unwrap_or_default()
    } else {
        return Err(EvalError::TypeError("invalid 'open' argument").into());
    };
    make_text_connection(heap, names, description, mode, lines, target)
}

pub(super) fn make_text_connection(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    description: String,
    mode: String,
    lines: Vec<String>,
    target: Option<(ValueId, r_core::intern::SymId)>,
) -> EvalResult {
    let readable = mode.is_empty() || mode.starts_with('r');
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(line.as_bytes());
        bytes.push(b'\n');
    }
    let cursor = if readable { 0 } else { bytes.len() };
    let state = ConnState {
        input: FileInput::default(),
        description,
        mode,
        open: true,
        readable,
        read_buf: bytes,
        cursor,
        kind: ConnKind::Text,
        path: None,
        device: None,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        positions: FilePositions::default(),
        pushback: Vec::new(),
        text_encoding: TextEncoding::Native,
    };
    if let Some((env, sym)) = target
        && let Some(existing) = r_core::env::lookup_in_frame(heap, env, sym)
    {
        if existing.locked {
            return Err(EvalError::Condition(
                r_core::env::EnvError::LockedBinding.message(names.symbol_name(sym)),
            )
            .into());
        }
        if existing.active {
            return Err(EvalError::Condition(format!(
                "cannot bind text connection to active binding '{}'",
                names.symbol_name(sym)
            ))
            .into());
        }
    }
    let conn = make_connection_object(
        heap,
        names,
        std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state))),
        "textConnection",
    )?;
    if let Some((env, sym)) = target {
        let value = text_connection_value(heap, names, conn, false)?;
        r_core::env::define(heap, env, sym, value).map_err(|error| {
            RSignal::error(EvalError::Condition(error.message(names.symbol_name(sym))))
        })?;
        r_core::env::lock_binding(heap, env, sym).map_err(|error| {
            RSignal::error(EvalError::Condition(error.message(names.symbol_name(sym))))
        })?;
        if let Some(index) = connection_index(heap, conn) {
            heap.io.text_connection_targets.insert(index, (env, sym));
        }
    }
    Ok(conn)
}

pub(in crate::primitives) fn text_connection_value(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    con: ValueId,
    flush: bool,
) -> Result<ValueId, EvalError> {
    sink::flush_pending(heap, names, con)?;
    text_snapshot(heap, names, con, flush)
}

pub(super) fn text_snapshot(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    con: ValueId,
    flush: bool,
) -> Result<ValueId, EvalError> {
    let lines = with_conn(heap, con, |s| {
        if s.kind != ConnKind::Text || s.readable || !s.open {
            return Err(EvalError::TypeError("not an output text connection"));
        }
        let mut lines = Vec::new();
        for segment in s.read_buf.split_inclusive(|b| *b == b'\n') {
            let line = if let Some(t) = segment.strip_suffix(b"\n") {
                t
            } else if flush {
                segment
            } else {
                break;
            };
            lines.push(names.intern_string(&String::from_utf8_lossy(line)));
        }
        Ok(lines)
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    Ok(heap.alloc(RObject::String(lines)))
}
