use super::*;

/// `file.exists(paths)` — elementwise existence probe.
pub fn file_exists_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = concat_primitive(heap, interner, args, caller_env)?;
    let paths = system::expanded_paths(heap, interner, value, "invalid 'file' argument")?;
    let out = paths
        .iter()
        .map(|p| i32::from(!p.is_empty() && p != "\0NA" && r_core::vfile::file_exists(heap, p)))
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

/// `file.remove(paths)` — elementwise removal with logical success exactly
/// as GNU.
pub fn file_remove_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = concat_primitive(heap, interner, args, caller_env)?;
    let paths = system::expanded_paths(heap, interner, value, "invalid first filename")?;
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        if path == "\0NA" {
            out.push(0);
            continue;
        }
        match r_core::vfile::remove_file(heap, &path) {
            Ok(()) => out.push(1),
            Err(error) => {
                let reason = system::file_reason(&error);
                signal_warning(
                    heap,
                    interner,
                    &format!("cannot remove file '{path}', reason '{reason}'"),
                    caller_env,
                )?;
                out.push(0);
            }
        }
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

/// The internal file.path kernel receives a list of components and a separator.
pub fn file_path_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::EncMark;
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let roots = heap.eval.eval_roots.frame();
    for operand in &operands {
        roots.protect(*operand);
    }
    let items = match heap.object(operands[0]) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::TypeError("invalid first argument").into()),
    };
    if items.is_empty() {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let separator = match heap.object(operands[1]) {
        Some(RObject::String(values))
            if !values.is_empty() && interner.string_text(values[0]) != "\0NA" =>
        {
            interner.string_bytes(values[0]).to_vec()
        }
        _ => return Err(EvalError::TypeError("invalid separator").into()),
    };
    let mut columns = Vec::with_capacity(items.len());
    for item in items {
        let column = if let Some(RObject::Symbol { name, .. }) = heap.object(item) {
            let text = interner.symbol_name(*name).to_owned();
            vec![interner.intern_string(&text)]
        } else if !matches!(heap.object(item), Some(RObject::String(_)))
            && let Some(coerced) =
                coerce_s3_method(heap, interner, "as.character", item, caller_env)
        {
            match heap.object(coerced) {
                Some(RObject::String(values)) => values.clone(),
                _ => {
                    return Err(EvalError::TypeError(
                        "non-string argument to .Internal(file.path)",
                    )
                    .into());
                }
            }
        } else {
            strings_of_value(heap, interner, item)?
        };
        if column.is_empty() {
            return Ok(heap.alloc(RObject::String(Vec::new())));
        }
        columns.push(column);
    }
    if columns
        .iter()
        .flatten()
        .any(|id| interner.enc_mark(*id) == EncMark::Bytes)
    {
        return Err(EvalError::TypeError("strings with \"bytes\" encoding are not allowed").into());
    }
    let width = columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut paths = Vec::with_capacity(width);
    for i in 0..width {
        let mut bytes = Vec::new();
        for (column_index, column) in columns.iter().enumerate() {
            let id = column[i % column.len()];
            if interner.enc_mark(id) == EncMark::Latin1 {
                let original = interner.string_bytes(id);
                if original
                    .iter()
                    .any(|byte| !r_core::intern::latin1_byte_is_defined(*byte))
                {
                    return Err(EvalError::ByteCondition(
                        format!(
                            "unable to translate '{}' to UTF-8",
                            r_core::intern::latin1_bytes_text(original)
                        )
                        .into_bytes(),
                    )
                    .into());
                }
            }
            let text = if interner.string_text(id) == "\0NA" {
                "NA".into()
            } else {
                interner.utf8_text(id)
            };
            if column_index != 0 {
                bytes.extend_from_slice(&separator);
            }
            bytes.extend_from_slice(text.as_bytes());
        }
        #[cfg(windows)]
        if matches!(separator.as_slice(), b"/" | b"\\")
            && bytes.ends_with(&separator)
            && bytes.len() > 1
            && !(bytes.len() == 3 && bytes[1] == b':')
        {
            bytes.pop();
        }
        paths.push(interner.intern_bytes_marked(&bytes, EncMark::Utf8));
    }
    Ok(heap.alloc(RObject::String(paths)))
}
