use super::state::{FilePositions, TextEncoding, make_connection_object};
use super::*;

/// Tagged-argument collection shared by the binary IO primitives —
/// positionals in order plus the named size/endian/signed/n controls.
pub fn collect_bin_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(Vec<ValueId>, std::collections::HashMap<String, ValueId>), RSignal> {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: std::collections::HashMap<String, ValueId> = std::collections::HashMap::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name {
            Some(name) if !name.is_empty() => {
                named.insert(name, v);
            }
            _ => positional.push(v),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok((positional, named))
}

pub fn scalar_usize(heap: &Heap, value: Option<&ValueId>, default: usize) -> usize {
    match value.and_then(|v| heap.object(*v)) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            vals.first().copied().unwrap_or(default as i32) as usize
        }
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(default as f64) as usize,
        _ => default,
    }
}

/// rawConnectionValue(con) — snapshot the in-memory buffer of an open
/// writable raw connection exactly as GNU arranges; anything else is a
/// connection-type error rather than a fabricated answer.
pub fn rawconnectionvalue_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    enum Outcome {
        Snapshot(Vec<u8>),
        Closed,
        NotRaw,
        ReadMode,
    }
    sink::flush_pending(heap, interner, operands[0])?;
    let outcome = with_conn(heap, operands[0], |state| {
        if !state.open {
            return Outcome::Closed;
        }
        if state.kind != ConnKind::Raw {
            return Outcome::NotRaw;
        }
        if state.readable {
            return Outcome::ReadMode;
        }
        Outcome::Snapshot(state.read_buf.clone())
    });
    match outcome {
        Some(Outcome::Snapshot(bytes)) => {
            heap.eval.visible = true;
            Ok(heap.alloc(RObject::Raw(bytes)))
        }
        Some(Outcome::Closed) | None => Err(EvalError::TypeError("invalid connection").into()),
        Some(Outcome::NotRaw) => Err(EvalError::TypeError("'con' is not a rawConnection").into()),
        Some(Outcome::ReadMode) => {
            Err(EvalError::TypeError("'con' is not an output rawConnection").into())
        }
    }
}

/// rawConnection(object, open) — a connection whose byte source is the raw
/// vector exactly as GNU arranges: read modes snapshot at open, the cursor
/// advances as bytes are consumed.
pub fn rawconnection_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    // The object must be a raw vector exactly as GNU requires — anything
    // else is the invalid-raw error rather than a quietly empty buffer.
    let object = *operands
        .first()
        .ok_or(EvalError::TypeError("invalid 'raw' argument"))?;
    let description = raw_args(heap, args)
        .first()
        .map(|expr| r_core::print::deparse(heap, interner, *expr))
        .unwrap_or_default();
    let bytes = match heap.object(object) {
        Some(RObject::Raw(vals)) => vals.clone(),
        _ => return Err(EvalError::TypeError("invalid 'raw' argument").into()),
    };
    let mode = match operands.get(1) {
        Some(v) => string_operand(heap, interner, *v)
            .ok_or(EvalError::TypeError("'open' must be a character string"))?,
        None => "r".to_string(),
    };
    // Exactly GNU's mode letters — a direction letter optionally trailed
    // by the binary/text flavor. Update modes are rejected rather than
    // silently half-implemented.
    let direction = match mode.as_str() {
        "r" | "rb" | "rt" => 'r',
        "w" | "wb" | "wt" => 'w',
        "a" | "ab" | "at" => 'a',
        _ => {
            return Err(EvalError::Condition(format!(
                "unsupported raw connection open mode \u{22}{mode}\u{22}"
            ))
            .into());
        }
    };
    // The buffer always starts as the object's bytes: reads and plain
    // writes position the cursor at its head, appends at its end —
    // writes overwrite buffered content and extend only past the end.
    let readable = direction == 'r';
    let cursor = if direction == 'a' { bytes.len() } else { 0 };
    let state = ConnState {
        input: FileInput::default(),
        description,
        path: None,
        open: true,
        readable,
        read_buf: bytes,
        cursor,
        positions: FilePositions::default(),
        kind: ConnKind::Raw,
        mode,
        device: None,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
        text_encoding: TextEncoding::Native,
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    heap.eval.visible = true;
    make_connection_object(heap, interner, cell, "rawConnection").map_err(RSignal::from)
}
