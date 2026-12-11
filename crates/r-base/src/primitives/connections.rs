use super::*;

fn cat_object_type_name(object: Option<&RObject>) -> &'static str {
    match object {
        Some(RObject::List(_)) => "list",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Primitive(_)) => "builtin",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::Nil) | None => "NULL",
        _ => "unknown",
    }
}

/// GNU do_cat exactly: `.Internal(cat(list(...), file, sep, fill, labels,
/// append))`. The separator lattice, object separators for zero-length
/// non-NULL objects, fill wrapping, labels, and the terminal newline all
/// follow builtin.c's width/ntot bookkeeping rather than a joined-string
/// approximation.
pub fn cat_internal_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 6)?;
    let objs = operands[0];
    let file = operands[1];
    let sepr = operands[2];
    let fill = operands[3];
    let labels = operands[4];
    let append_v = operands[5];

    let objects: Vec<ValueId> = match heap.object(objs) {
        Some(RObject::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    let seps: Vec<String> = match heap.object(sepr) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => return Err(EvalError::Condition("invalid 'sep' specification".to_string()).into()),
    };
    let nlsep = seps.iter().any(|s| s.contains('\n'));

    let mut pwidth = usize::MAX;
    let mut fill_positive = false;
    match heap.object(fill) {
        Some(RObject::Logical(vals)) if vals.len() == 1 => {
            if vals[0] == 1 {
                let width_value = lookup_option(heap, interner, "width");
                let width = width_value
                    .and_then(|v| match heap.object(v) {
                        Some(RObject::Real(x)) => x.first().copied(),
                        Some(RObject::Integer(x)) => x.first().copied().map(|n| n as f64),
                        _ => None,
                    })
                    .unwrap_or(80.0);
                pwidth = width.max(1.0) as usize;
                fill_positive = true;
            }
        }
        Some(RObject::Integer(vals)) if vals.len() == 1 => {
            let n = vals[0];
            if n <= 0 {
                signal_warning(
                    heap,
                    interner,
                    "non-positive 'fill' argument will be ignored",
                    caller_env,
                )?;
            } else {
                pwidth = n as usize;
                fill_positive = true;
            }
        }
        Some(RObject::Real(vals)) if vals.len() == 1 => {
            let n = vals[0];
            if !n.is_finite() || n <= 0.0 {
                signal_warning(
                    heap,
                    interner,
                    "non-positive 'fill' argument will be ignored",
                    caller_env,
                )?;
            } else {
                pwidth = n as usize;
                fill_positive = true;
            }
        }
        _ => return Err(EvalError::Condition("invalid 'fill' argument".to_string()).into()),
    }

    let label_texts: Vec<String> = match heap.object(labels) {
        Some(RObject::Nil) | None => Vec::new(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => return Err(EvalError::Condition("invalid 'labels' argument".to_string()).into()),
    };
    if matches!(heap.object(append_v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == r_core::object::NA_INTEGER)
    {
        return Err(EvalError::Condition("invalid 'append' specification".to_string()).into());
    }

    // Validate the target before producing output. Standard output/input
    // indexes are fixed; user connections resolve through the table.
    if let Some(index) = connection_index(heap, file) {
        if index == 0 {
            return Err(EvalError::Condition("cannot write to this connection".to_string()).into());
        }
        if index >= 3 {
            let state = with_conn(heap, file, |state| (state.open, state.writable()));
            match state {
                Some((true, false)) => {
                    return Err(EvalError::Condition(
                        "cannot write to this connection".to_string(),
                    )
                    .into());
                }
                Some(_) => {}
                None => return Err(EvalError::TypeError("invalid connection").into()),
            }
        }
    } else {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    let wasopen = with_conn(heap, file, |state| state.open).unwrap_or(true);

    let digits = heap
        .eval
        .options
        .iter()
        .find(|(key, _)| key == "digits")
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Real(v)) => v.first().copied().map(|x| x as i32),
            Some(RObject::Integer(v)) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(7);

    let sep_at = |ntot: isize| -> &str {
        if seps.is_empty() {
            ""
        } else {
            seps[(ntot.max(0) as usize) % seps.len()].as_str()
        }
    };
    let sep_width = |ntot: isize| -> usize { sep_at(ntot).chars().count() };
    let mut output = String::new();
    let mut width = 0usize;
    let mut ntot = 0isize;
    let mut nlines = 0usize;
    let newline = |output: &mut String, width: &mut usize, nlines: usize| {
        output.push('\n');
        *width = 0;
        if fill_positive && !label_texts.is_empty() {
            let label = &label_texts[nlines % label_texts.len()];
            output.push_str(label);
            output.push(' ');
            *width += label.chars().count() + 1;
        }
    };

    for (iobj, object_id) in objects.iter().enumerate() {
        let is_null = matches!(heap.object(*object_id), Some(RObject::Nil) | None);
        if iobj != 0 && !is_null {
            output.push_str(sep_at(ntot));
            ntot += 1;
        }
        let n = vector_length(heap, *object_id).unwrap_or_else(|| {
            if matches!(heap.object(*object_id), Some(RObject::Symbol { .. })) {
                1
            } else {
                0
            }
        });
        if n == 0 {
            continue;
        }
        if !label_texts.is_empty() && iobj == 0 && fill_positive {
            let label = &label_texts[nlines % label_texts.len()];
            output.push_str(label);
            output.push(' ');
            width += label.chars().count() + 1;
            nlines += 1;
        }
        let object_snapshot = heap.object(*object_id).cloned();
        let Some(object) = object_snapshot else {
            continue;
        };
        let atomic = matches!(
            object,
            RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
        );
        if !atomic && !matches!(object, RObject::Symbol { .. }) {
            return Err(EvalError::Condition(format!(
                "argument {} (type '{}') cannot be handled by 'cat'",
                1 + iobj,
                cat_object_type_name(Some(&object))
            ))
            .into());
        }
        let cat_element = |object: &RObject, idx: usize| -> Result<String, EvalError> {
            if let RObject::String(values) = object {
                let id = values[idx];
                let bytes = interner.string_bytes(id);
                if bytes == b"\0NA" {
                    return Ok("NA".to_string());
                }
                let mark = interner.enc_mark(id);
                if matches!(
                    mark,
                    r_core::intern::EncMark::Utf8 | r_core::intern::EncMark::Latin1
                ) {
                    let translated = r_core::locale::translate_char_to_native(
                        bytes,
                        mark,
                        heap.io.native_encoding,
                    )
                    .map_err(EvalError::TypeError)?;
                    return Ok(String::from_utf8_lossy(&translated).into_owned());
                }
            }
            Ok(r_core::print::format_cat_element(
                interner, object, idx, digits,
            ))
        };
        let mut p = cat_element(&object, 0).map_err(RSignal::from)?;
        let mut w = p.chars().count();
        let mut sepw = sep_width(ntot);
        if iobj > 0 && width + w + sepw > pwidth {
            newline(&mut output, &mut width, nlines);
            nlines += 1;
        }
        let mut i = 0usize;
        while i < n {
            output.push_str(&p);
            width += w + sepw;
            if i + 1 < n {
                output.push_str(sep_at(ntot));
                p = cat_element(&object, i + 1).map_err(RSignal::from)?;
                w = p.chars().count();
                sepw = sep_width(ntot);
                if width + w + sepw > pwidth {
                    newline(&mut output, &mut width, nlines);
                    nlines += 1;
                }
            } else {
                ntot -= 1;
            }
            i += 1;
            ntot += 1;
        }
    }
    if pwidth != usize::MAX || nlsep {
        output.push('\n');
    }

    connection_write(heap, interner, file, output.as_bytes()).map_err(RSignal::from)?;
    if !wasopen && connection_index(heap, file).is_some_and(|index| index >= 3) {
        // cat's private cleanup closes the stream without unregistering the
        // connection object — unlike close(), the closed object remains a
        // valid connection and can reopen on a later write exactly as GNU.
        let _ = with_conn(heap, file, |state| state.open = false);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// `writeLines(text, con)`: every element of text plus a trailing newline,
/// con a filename string exactly as the conformance slice uses it.
pub fn writelines_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Tagged-argument walk: text positional first, con and sep by name or
    // position exactly as GNU's argument matching.
    let mut text_arg = ValueId::NIL;
    let mut con_arg = ValueId::NIL;
    let mut sep = "\n".to_string();
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("con") => con_arg = v,
            Some("sep") => {
                if let Some(s) = string_operand(heap, interner, v) {
                    sep = s;
                }
            }
            _ => {
                if positional == 1 {
                    text_arg = v;
                } else if positional == 2 {
                    con_arg = v;
                } else if positional == 3
                    && let Some(s) = string_operand(heap, interner, v)
                {
                    sep = s;
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let lines = string_vec(heap, interner, text_arg);
    let mut content = String::new();
    for line in &lines {
        content.push_str(if line == "\0NA" { "NA" } else { line });
        content.push_str(&sep);
    }
    // Connection objects write through the shared state; path strings
    // truncate-write exactly as the pre-connection behavior. GNU's
    // writeLines returns invisible NULL either way.
    if is_connection(heap, con_arg) {
        let wasopen = with_conn(heap, con_arg, |state| state.open).unwrap_or(true);
        connection_write(heap, interner, con_arg, content.as_bytes()).map_err(RSignal::from)?;
        if !wasopen {
            // GNU's write-use of a closed connection is transient: the
            // stream closes when writeLines returns, finalizing compressed
            // members just as an explicit close would.
            finish_compressed_write(heap, con_arg).map_err(RSignal::from)?;
            let _ = with_conn(heap, con_arg, |state| state.open = false);
        }
    } else if con_arg == ValueId::NIL || matches!(heap.object(con_arg), Some(RObject::Nil)) {
        // GNU's default connection exactly: writeLines absent con writes
        // stdout — the session capture stream cat shares.
        heap.emit(&content);
    } else {
        let path = string_operand(heap, interner, con_arg).ok_or(EvalError::TypeError(
            "writeLines connection must be a filename",
        ))?;
        r_core::vfile::write_file(heap, &path, content.as_bytes())
            .map_err(|_| RSignal::Error(EvalError::TypeError("writeLines: cannot open file")))?;
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn dcf_blank_line(line: &[u8]) -> bool {
    line.iter().all(|byte| matches!(byte, b' ' | b'\t'))
}

fn dcf_continuation_offset(line: &[u8]) -> Option<usize> {
    let count = line
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    (count > 0).then_some(count)
}

fn dcf_trailing_blank_start(line: &[u8]) -> usize {
    line.iter()
        .rposition(|byte| !matches!(byte, b' ' | b'\t'))
        .map(|pos| pos + 1)
        .unwrap_or(0)
}

fn dcf_escaped_blank_line(line: &[u8]) -> bool {
    let whitespace = |byte: u8| matches!(byte, b' ' | 0x0c | b'\r' | b'\t' | 0x0b);
    let lead = line.iter().take_while(|byte| whitespace(**byte)).count();
    if lead == 0 || line.get(lead) != Some(&b'.') {
        return false;
    }
    line[lead + 1..].iter().all(|byte| whitespace(*byte))
}

fn dcf_tag_line(line: &[u8]) -> Option<(&[u8], usize)> {
    let colon = line.iter().position(|byte| *byte == b':')?;
    if colon == 0 {
        return None;
    }
    let mut offset = colon + 1;
    while line
        .get(offset)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t'))
    {
        offset += 1;
    }
    Some((&line[..colon], offset))
}

fn dcf_error_prefix(line: &[u8]) -> String {
    String::from_utf8_lossy(&line[..line.len().min(20)]).into_owned()
}

/// `.Internal(readDCF(file, fields, keep.white))` — GNU main/dcf.c's
/// byte-oriented parser: dynamic field discovery, repeated-field last-win
/// behavior, ASCII blank/continuation rules, Debian escaped blank lines,
/// keep.white folding exclusions, comments, and the final transposed
/// character matrix with column dimnames exactly as the C implementation.
pub fn read_dcf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let con = operands[0];
    if !is_connection(heap, con) {
        return Err(EvalError::TypeError("invalid connection").into());
    }

    let field_ids = strings_of_value(heap, interner, operands[1]).map_err(RSignal::from)?;
    let mut fields: Vec<Vec<u8>> = field_ids
        .iter()
        .map(|id| interner.string_bytes(*id).to_vec())
        .collect();
    let mut field_output_ids = field_ids;
    let keep_white: Vec<Vec<u8>> = strings_of_value(heap, interner, operands[2])
        .map_err(RSignal::from)?
        .iter()
        .map(|id| interner.string_bytes(*id).to_vec())
        .collect();

    let wasopen = with_conn(heap, con, |state| state.open).unwrap_or(true);
    ensure_file_read_open(heap, con).map_err(RSignal::from)?;
    let payload = with_conn(heap, con, |state| {
        if !state.open || !state.readable {
            return None;
        }
        state.begin_read();
        let start = state.cursor.min(state.read_buf.len());
        let bytes = state.read_buf[start..].to_vec();
        state.cursor = state.read_buf.len();
        Some(bytes)
    })
    .flatten();
    if !wasopen {
        let _ = with_conn(heap, con, |state| state.open = false);
    }
    let Some(payload) = payload else {
        return Err(EvalError::Condition("cannot read from this connection".to_string()).into());
    };

    let mut lines = Vec::new();
    let mut start = 0usize;
    for (index, byte) in payload.iter().enumerate() {
        if *byte == b'\n' {
            lines.push(&payload[start..index]);
            start = index + 1;
        }
    }
    if start < payload.len() {
        lines.push(&payload[start..]);
    }

    let dynamic_fields = fields.is_empty();
    let mut rows: Vec<Vec<Option<Vec<u8>>>> = vec![vec![None; fields.len()]];
    let mut k = 0usize;
    let mut lastm: Option<usize> = None;
    let mut blank_skip = true;
    let mut field_skip = false;
    let mut field_fold = true;
    let mut n_eblanklines = 0usize;

    for line in lines {
        if line.is_empty() || dcf_blank_line(line) {
            if !blank_skip {
                k += 1;
                rows.push(vec![None; fields.len()]);
                blank_skip = true;
                lastm = None;
                field_skip = false;
                field_fold = true;
                n_eblanklines = 0;
            }
            continue;
        }
        if line.first() == Some(&b'#') {
            continue;
        }
        blank_skip = false;
        if let Some(continuation_offset) = dcf_continuation_offset(line) {
            if lastm.is_none() && !field_skip {
                return Err(EvalError::Condition(format!(
                    "Found continuation line starting '{} ...' at begin of record.",
                    dcf_error_prefix(line)
                ))
                .into());
            }
            if let Some(field_index) = lastm {
                let is_eblankline = dcf_escaped_blank_line(line);
                if is_eblankline && field_fold {
                    n_eblanklines += 1;
                    continue;
                }
                let mut content = Vec::new();
                if !is_eblankline {
                    let end = if field_fold {
                        dcf_trailing_blank_start(line)
                    } else {
                        line.len()
                    };
                    let offset = if field_fold { continuation_offset } else { 0 };
                    content.extend_from_slice(&line[offset.min(end)..end]);
                }
                let cell = rows[k][field_index].get_or_insert_with(Vec::new);
                if !cell.is_empty() || !field_fold {
                    cell.push(b'\n');
                }
                if !is_eblankline {
                    for _ in 0..n_eblanklines {
                        cell.push(b'\n');
                    }
                    n_eblanklines = 0;
                    cell.extend_from_slice(&content);
                }
            }
            continue;
        }

        let Some((tag, value_offset)) = dcf_tag_line(line) else {
            return Err(EvalError::Condition(format!(
                "Line starting '{} ...' is malformed!",
                dcf_error_prefix(line)
            ))
            .into());
        };
        let known = fields.iter().position(|field| field.as_slice() == tag);
        let field_index = if let Some(index) = known {
            field_skip = false;
            Some(index)
        } else {
            field_skip = true;
            if dynamic_fields {
                field_skip = false;
                fields.push(tag.to_vec());
                field_output_ids.push(interner.intern_bytes(tag));
                for row in &mut rows {
                    row.push(None);
                }
                Some(fields.len() - 1)
            } else {
                None
            }
        };
        if let Some(index) = field_index {
            lastm = Some(index);
            field_fold = !keep_white.iter().any(|excluded| excluded.as_slice() == tag);
            let end = if field_fold {
                dcf_trailing_blank_start(line)
            } else {
                line.len()
            };
            let offset = value_offset.min(end);
            rows[k][index] = Some(line[offset..end].to_vec());
        } else {
            lastm = None;
        }
    }
    if !blank_skip {
        k += 1;
    }
    rows.truncate(k);

    let missing = interner.intern_string("\0NA");
    let nrow = rows.len();
    let ncolumn = fields.len();
    let mut flat = Vec::with_capacity(nrow * ncolumn);
    for column in 0..ncolumn {
        for row in &rows {
            if let Some(bytes) = &row[column] {
                flat.push(interner.intern_bytes(bytes));
            } else {
                flat.push(missing);
            }
        }
    }
    let out = heap.alloc(RObject::String(flat));
    let dims = heap.alloc(RObject::Integer(vec![nrow as i32, ncolumn as i32]));
    let field_names = heap.alloc(RObject::String(field_output_ids));
    let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, field_names]));
    let out = copy_with_attrib(heap, interner, out, "dim", dims).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, out, "dimnames", dimnames).map_err(RSignal::from)
}

/// `readLines(con)`: the file's lines as a character vector, trailing
/// newline not producing a spurious empty final element — GNU exactly.
// Text files can use CR, LF, or a single CRLF as the line terminator.
fn text_line_records(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], usize)> {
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

pub fn readlines_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Tagged-argument walk: con positional, n limits lines, warn ignored
    // in the migration slice.
    let mut con_arg = ValueId::NIL;
    let mut n_limit: Option<usize> = None;
    let mut warn_incomplete = true;
    let mut positional = 0usize;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("n") => {
                let parsed = match heap.object(v) {
                    Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as isize),
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        vals.first().copied().map(|x| x as isize)
                    }
                    _ => None,
                };
                if let Some(n) = parsed
                    && n >= 0
                {
                    n_limit = Some(n as usize);
                }
            }
            Some("warn") => {
                warn_incomplete = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(1) == 1);
            }
            _ => {
                if positional == 1 {
                    con_arg = v;
                } else if positional == 2 && n_limit.is_none() {
                    let parsed = match heap.object(v) {
                        Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as isize),
                        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                            vals.first().copied().map(|x| x as isize)
                        }
                        _ => None,
                    };
                    if let Some(n) = parsed
                        && n >= 0
                    {
                        n_limit = Some(n as usize);
                    }
                } else if positional == 4 {
                    warn_incomplete = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(1) == 1);
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // skipNul: TRUE strips embedded nul bytes; FALSE truncates each line
    // at the first nul exactly as GNU's C-string line reading.
    let mut skip_nul = false;
    let mut scan = args;
    let mut scan_positional = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, scan) {
        scan_positional += 1;
        let is_skip = matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "skipNul")
            || (tag == ValueId::NIL && scan_positional == 6);
        if is_skip {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let v = force_if_promise(heap, interner, evaluated)?;
            skip_nul = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1);
        }
        if cdr == ValueId::NIL {
            break;
        }
        scan = cdr;
    }
    let description = with_conn(heap, con_arg, |state| state.path.clone())
        .flatten()
        .or_else(|| string_operand(heap, interner, con_arg));
    let content = if connection_index(heap, con_arg) == Some(0) {
        // Batch stdin is at EOF exactly as GNU's non-interactive terminal
        // connection — no bytes, hence character(0) after line splitting.
        String::new()
    } else if is_connection(heap, con_arg) {
        ensure_file_read_open(heap, con_arg).map_err(RSignal::from)?;
        // Connection reads stream from the cursor exactly as GNU — the
        // position advances past everything read so repeated calls
        // continue where the last stopped.
        let taken = with_conn(heap, con_arg, |state| {
            if !state.open {
                return None;
            }
            if !state.readable {
                return None;
            }
            state.begin_read();
            let mut text = String::new();
            let mut pb_taken = 0usize;
            while !state.pushback.is_empty() {
                if let Some(lim) = n_limit
                    && pb_taken >= lim
                {
                    break;
                }
                if let Some(line) = state.pushback.pop() {
                    text.push_str(&line);
                    text.push('\n');
                    pb_taken += 1;
                }
            }
            let remaining = n_limit.map(|n| n.saturating_sub(pb_taken));
            if remaining != Some(0) {
                let rest = &state.read_buf[state.cursor.min(state.read_buf.len())..];
                let count = match remaining {
                    Some(n) => text_line_records(rest)
                        .take(n)
                        .map(|(_, consumed)| consumed)
                        .sum(),
                    None => rest.len(),
                };
                text.push_str(&String::from_utf8_lossy(&rest[..count]));
                state.cursor += count;
            }
            Some(text)
        });
        match taken {
            Some(Some(text)) => text,
            _ => return Err(EvalError::TypeError("invalid connection").into()),
        }
    } else {
        let path = string_operand(heap, interner, con_arg).ok_or(EvalError::TypeError(
            "readLines connection must be a filename",
        ))?;
        r_core::vfile::read_file(heap, &path)
            .map_err(|_| EvalError::TypeError("readLines: cannot open file"))
            .and_then(|bytes| {
                String::from_utf8(decompress_transparent(bytes))
                    .map_err(|_| EvalError::TypeError("readLines: invalid utf8"))
            })
            .map_err(|_| RSignal::Error(EvalError::TypeError("readLines: cannot open file")))?
    };
    let mut incomplete = false;
    let lines = text_line_records(content.as_bytes())
        .take(n_limit.unwrap_or(usize::MAX))
        .map(|(bytes, consumed)| {
            incomplete = bytes.len() == consumed;
            let line = std::str::from_utf8(bytes).expect("line boundaries are ASCII");
            let text = if skip_nul {
                line.replace('\0', "")
            } else {
                line.split('\0').next().unwrap_or("").to_string()
            };
            interner.intern_string(&text)
        })
        .collect();
    if warn_incomplete && incomplete {
        let where_ = description.unwrap_or_default();
        signal_warning(
            heap,
            interner,
            &format!("incomplete final line found on '{where_}'"),
            caller_env,
        )?;
    }
    Ok(heap.alloc(RObject::String(lines)))
}

/// `file.exists(paths)` — elementwise existence probe.
pub fn file_exists_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    // The virtual layer decides exactly as the write contract arranges —
    // browser-files hits exist, host resolution governs otherwise. Routing
    // through vfile keeps existence consistent with writes.
    let out: Vec<i32> = paths
        .iter()
        .map(|p| {
            if r_core::vfile::file_exists(heap, p) {
                1
            } else {
                0
            }
        })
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
    // GNU's ... form: every argument contributes paths exactly as one
    // concatenated vector.
    let raw = raw_args(heap, args);
    let mut paths: Vec<String> = Vec::new();
    for expr in &raw {
        let v = eval(heap, interner, *expr, caller_env)?;
        paths.extend(string_vec(heap, interner, v));
    }
    let mut out: Vec<i32> = Vec::new();
    for p in &paths {
        // The central contract owns removal exactly as unlink arranges.
        let removed = r_core::vfile::remove_file(heap, p).is_ok();
        out.push(if removed { 1 } else { 0 });
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

#[cfg(not(target_arch = "wasm32"))]
fn host_copy_create_staged(
    parent: &std::path::Path,
) -> std::io::Result<(std::fs::File, std::path::PathBuf)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".rport-copy-{}-{serial}", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((file, path)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "cannot create temporary copy file",
    ))
}

/// Publish a complete staged file without replacing a concurrently created
/// destination. Hard links are the portable exclusive publication, but some
/// otherwise-valid volumes reject them; use the platform's exclusive rename
/// operation as the fallback where one exists.
#[cfg(not(target_arch = "wasm32"))]
fn publish_staged_exclusive_with(
    staged: &std::path::Path,
    destination: &std::path::Path,
    hard_link: impl FnOnce(&std::path::Path, &std::path::Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    match hard_link(staged, destination) {
        Ok(()) => {
            std::fs::remove_file(staged)?;
            Ok(())
        }
        Err(link_error) => exclusive_rename(staged, destination).map_err(|rename_error| {
            if rename_error.kind() == std::io::ErrorKind::Unsupported {
                link_error
            } else {
                rename_error
            }
        }),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "redox"))]
fn exclusive_rename(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(|error| std::io::Error::from_raw_os_error(error.raw_os_error()))
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "macos", target_os = "linux", target_os = "redox"))
))]
fn exclusive_rename(_from: &std::path::Path, _to: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "exclusive rename is unavailable on this platform",
    ))
}

/// Copy one host file through a complete temporary file in the destination
/// directory. Publication is atomic: replacements use rename and new files
/// use an exclusive operation, so failed copies leave any previous target
/// bytes intact and concurrent destination creation is never clobbered.
#[cfg(not(target_arch = "wasm32"))]
fn copy_host_file_atomically(
    from: &std::path::Path,
    to: &std::path::Path,
    overwrite: bool,
) -> std::io::Result<()> {
    use std::io::Write;
    let source_metadata = std::fs::metadata(from)?;
    if !source_metadata.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "copy source is not a regular file",
        ));
    }
    if let Ok(destination_metadata) = std::fs::symlink_metadata(to) {
        if destination_metadata.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "copy destination is a symbolic link",
            ));
        }
        if !overwrite {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "copy destination already exists",
            ));
        }
    }
    let parent = to
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let (mut output, staged) = host_copy_create_staged(parent)?;
    let cleanup = scopeguard(staged.clone());
    let mut input = std::fs::File::open(from)?;
    let copied = std::io::copy(&mut input, &mut output)?;
    if copied < source_metadata.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "copy source shrank while reading",
        ));
    }
    output.flush()?;
    output.set_permissions(source_metadata.permissions())?;
    output.sync_all()?;
    drop(output);
    let replace = std::fs::symlink_metadata(to).is_ok();
    let result = if replace {
        std::fs::rename(&staged, to)
    } else {
        publish_staged_exclusive_with(&staged, to, |from, to| std::fs::hard_link(from, to))
    };
    if result.is_ok() {
        cleanup.keep();
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
fn scopeguard(path: std::path::PathBuf) -> CopyCleanup {
    CopyCleanup(Some(path))
}

#[cfg(not(target_arch = "wasm32"))]
struct CopyCleanup(Option<std::path::PathBuf>);

#[cfg(not(target_arch = "wasm32"))]
impl CopyCleanup {
    fn keep(mut self) {
        self.0 = None;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for CopyCleanup {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn copy_host_file_atomically(
    _from: &std::path::Path,
    _to: &std::path::Path,
    _overwrite: bool,
) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "host file copies are unavailable in the browser runtime",
    ))
}

/// `file.copy(from, to)` — scalar copy with logical success.
pub fn file_copy_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let from = string_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("file.copy source"))?;
    let to = string_operand(heap, interner, operands[1])
        .ok_or(EvalError::TypeError("file.copy target"))?;
    // GNU's recursive and overwrite lattice exactly — directories copy
    // themselves into the target recursively when recursive rides, the
    // overwrite flag guarding existing files exactly as file.copy arranges.
    // GNU defaults overwrite to the recursive value exactly — plain copies
    // refuse existing destinations, recursive copies replacing them unless
    // the caller arranges otherwise.
    let mut recursive = false;
    let mut overwrite: Option<bool> = None;
    {
        let mut cursor = args;
        for _ in 0..1000 {
            if cursor == ValueId::NIL {
                break;
            }
            let (car, tag, next) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            let tag_name = match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
                _ => None,
            };
            match tag_name.as_deref() {
                Some("recursive") => {
                    let v = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, v)?;
                    recursive = logical_scalar(heap, v);
                }
                Some("overwrite") => {
                    let v = eval(heap, interner, car, caller_env)?;
                    let v = force_if_promise(heap, interner, v)?;
                    overwrite = Some(logical_scalar(heap, v));
                }
                _ => {}
            }
            cursor = next;
        }
    }
    let overwrite = overwrite.unwrap_or(recursive);
    if heap.io.browser_files_enabled {
        let ok =
            r_core::vfile::browser_copy(heap, &from, &to, recursive, overwrite).unwrap_or(false);
        return Ok(heap.alloc(RObject::Logical(vec![i32::from(ok)])));
    }
    let host_from = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &from);
    let host_to = r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), &to);
    // Virtual / baked runtime files (e.g. /rport/builtin-library/base/DESCRIPTION)
    // live in browser_files even on host sessions; copy them to host_to cleanly.
    if let Some(bytes) = heap.io.browser_files.get(&from).cloned() {
        let ok = if let Some(host_to_path) = host_to.as_ref().map(std::path::PathBuf::from) {
            // GNU's directory arrangement exactly — a directory
            // destination receives the source beneath its own basename
            // exactly as file.copy arranges.
            let base = std::path::Path::new(&from)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let target = if host_to_path.is_dir() && !base.is_empty() {
                host_to_path.join(&base)
            } else {
                host_to_path.clone()
            };
            if (heap.io.path_policy.is_some() && target.is_symlink())
                || (target.exists() && !overwrite)
            {
                false
            } else {
                std::fs::write(&target, &bytes).is_ok()
            }
        } else {
            r_core::vfile::write_file(heap, &to, &bytes).is_ok()
        };
        return Ok(heap.alloc(RObject::Logical(vec![i32::from(ok)])));
    }
    if let (Some(host_from), Some(host_to)) = (
        host_from.clone().map(std::path::PathBuf::from),
        host_to.clone().map(std::path::PathBuf::from),
    ) {
        if host_from.is_dir() && recursive {
            // GNU's arrangement exactly — the directory itself copies into
            // the target, the tree replicating beneath exactly as
            // file.copy recursive arranges. Files conflicting under
            // overwrite = FALSE skip with the whole answering FALSE, the
            // remainder copying regardless exactly as GNU.
            let base = host_from
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let dest_root = host_to.join(&base);
            if dest_root.starts_with(&host_from) {
                return Ok(heap.alloc(RObject::Logical(vec![0])));
            }
            let mut all_ok = true;
            let mut stack: Vec<(std::path::PathBuf, std::path::PathBuf)> =
                vec![(host_from.clone(), dest_root.clone())];
            while let Some((src_dir, dst_dir)) = stack.pop() {
                if src_dir.is_symlink() || dst_dir.is_symlink() {
                    all_ok = false;
                    continue;
                }
                if !dst_dir.exists() && std::fs::create_dir_all(&dst_dir).is_err() {
                    all_ok = false;
                    continue;
                }
                let entries = match std::fs::read_dir(&src_dir) {
                    Ok(e) => e,
                    Err(_) => {
                        all_ok = false;
                        continue;
                    }
                };
                for entry in entries.flatten() {
                    let sp = entry.path();
                    let dp = dst_dir.join(entry.file_name());
                    if heap.io.path_policy.is_some() && (sp.is_symlink() || dp.is_symlink()) {
                        all_ok = false;
                        continue;
                    }
                    if sp.is_dir() {
                        stack.push((sp, dp));
                    } else {
                        let skip_existing = dp.exists() && !overwrite;
                        let copy_failed = !skip_existing
                            && copy_host_file_atomically(&sp, &dp, overwrite).is_err();
                        if skip_existing || copy_failed {
                            all_ok = false;
                        }
                    }
                }
            }
            return Ok(heap.alloc(RObject::Logical(vec![if all_ok { 1 } else { 0 }])));
        }
        if host_from.is_dir() && !recursive {
            return Ok(heap.alloc(RObject::Logical(vec![0])));
        }
        // GNU's directory arrangement exactly — a directory destination
        // receives the source beneath its own basename exactly as
        // file.copy arranges.
        let host_to = if host_to.is_dir() {
            let base = host_from
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if base.is_empty() {
                host_to.clone()
            } else {
                host_to.join(&base)
            }
        } else {
            host_to.clone()
        };
        if host_to.exists() && !overwrite {
            return Ok(heap.alloc(RObject::Logical(vec![0])));
        }
        let ok = copy_host_file_atomically(&host_from, &host_to, overwrite).is_ok();
        return Ok(heap.alloc(RObject::Logical(vec![if ok { 1 } else { 0 }])));
    }
    // Copy is the read-write composite exactly as the virtual contract
    // arranges — bytes travel the same layer either side regardless of
    // whether the store or the host backs each path.
    let virtual_mode = heap.io.browser_files_enabled
        || heap.io.browser_files.contains_key(&from)
        || heap.io.browser_files.contains_key(&to);
    let ok = if virtual_mode {
        match r_core::vfile::read_file(heap, &from) {
            Ok(bytes) => r_core::vfile::write_file(heap, &to, &bytes).is_ok(),
            Err(_) => false,
        }
    } else {
        false
    };
    Ok(heap.alloc(RObject::Logical(vec![if ok { 1 } else { 0 }])))
}

/// `file.rename(from, to)` — scalar rename with logical success.
pub fn file_rename_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let from = string_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("file.rename source"))?;
    let to = string_operand(heap, interner, operands[1])
        .ok_or(EvalError::TypeError("file.rename target"))?;
    let ok = if heap.io.browser_files_enabled {
        r_core::vfile::browser_rename_file(heap, &from, &to).is_ok()
    } else if heap.io.browser_files.contains_key(&from) || heap.io.browser_files.contains_key(&to) {
        if from == to {
            true
        } else {
            let bytes = r_core::vfile::read_file(heap, &from);
            bytes.is_ok_and(|bytes| {
                r_core::vfile::write_file(heap, &to, &bytes).is_ok()
                    && r_core::vfile::remove_file(heap, &from).is_ok()
            })
        }
    } else {
        match (
            r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), &from),
            r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), &to),
        ) {
            (Some(host_from), Some(host_to)) => std::fs::rename(&host_from, &host_to).is_ok(),
            _ => false,
        }
    };
    Ok(heap.alloc(RObject::Logical(vec![if ok { 1 } else { 0 }])))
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

/// write.table/write.csv2 — tabular serialization: the header row of
/// column names precedes the rows, empty frames write the bare quoted
/// empty header exactly as GNU's three-byte artifact.
pub fn write_table_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "x",
            "file",
            "sep",
            "row.names",
            "col.names",
            "quote",
            "dec",
            "qmethod",
        ],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError("write.table requires x"))
        .map_err(RSignal::from)?;
    let default_sep = if op == WRITE_CSV2 { ";" } else { " " };
    let sep = bound[2]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| default_sep.to_string());
    let mut text = String::new();
    if let Some(RObject::List(items)) = heap.object(x).cloned() {
        let names = get_attrib(heap, interner, x, "names")
            .map(|n| string_vec(heap, interner, n))
            .unwrap_or_default();
        let nrows = items
            .first()
            .map(|c| vector_length(heap, *c).unwrap_or(0))
            .unwrap_or(0);
        if items.is_empty() {
            // The empty frame artifact: the quoted empty header alone.
            text.push_str("\"\"\n");
        } else {
            text.push_str(
                &names
                    .iter()
                    .map(|n| format!("\"{n}\""))
                    .collect::<Vec<_>>()
                    .join(&sep),
            );
            text.push('\n');
            for row in 0..nrows {
                let mut fields: Vec<String> = Vec::new();
                for col in &items {
                    let field = match heap.object(*col) {
                        Some(RObject::Real(vals)) => {
                            if vals[row].is_nan() {
                                "NA".to_string()
                            } else if vals[row].fract() == 0.0 {
                                format!("{}", vals[row] as i64)
                            } else {
                                format!("{}", vals[row])
                            }
                        }
                        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                            if vals[row] == r_core::object::NA_INTEGER {
                                "NA".to_string()
                            } else {
                                vals[row].to_string()
                            }
                        }
                        Some(RObject::String(vals)) => {
                            let s = interner.string_text(vals[row]);
                            if s == "\0NA" {
                                "NA".to_string()
                            } else {
                                format!("\"{s}\"")
                            }
                        }
                        _ => "NA".to_string(),
                    };
                    fields.push(field);
                }
                text.push_str(&fields.join(&sep));
                text.push('\n');
            }
        }
    }
    let path = bound[1]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_default();
    r_core::vfile::write_file(heap, &path, text.as_bytes())
        .map_err(|e| RSignal::from(EvalError::Condition(format!("cannot write file: {e}"))))?;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// read.fwf — fixed-width field parsing: positive widths read columns,
/// zero widths contribute all-NA logical columns, negative widths skip
/// characters exactly as GNU.
pub fn read_fwf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(heap, interner, args, caller_env, &["file", "widths"])?;
    let file_val = bound[0]
        .ok_or(EvalError::TypeError("read.fwf requires a file"))
        .map_err(RSignal::from)?;
    let path = string_operand(heap, interner, file_val).unwrap_or_default();
    let widths_val = bound[1]
        .ok_or(EvalError::TypeError("read.fwf requires widths"))
        .map_err(RSignal::from)?;
    let widths: Vec<i32> = match heap.object(widths_val) {
        Some(RObject::Integer(v)) => v.clone(),
        Some(RObject::Real(v)) => v.iter().map(|x| *x as i32).collect(),
        _ => return Err(EvalError::TypeError("widths must be numeric").into()),
    };
    let column_count = widths.iter().filter(|w| **w >= 0).count();
    // Zero retained columns fail inside GNU's R-level implementation exactly as the
    // rep_len call there reports — the error carries that frame's call, so
    // the parsed form of GNU's internal invocation installs ahead of the
    // raise exactly as the error_call attachment contract arranges.
    if column_count == 0 {
        if let Ok(exprs) = r_core::parser::parse_native_expressions(
            "rep_len(sep, length(first) - 1L)",
            heap,
            interner,
        ) && let Some(call_expr) = exprs.first()
        {
            heap.conditions.error_call = *call_expr;
        }
        return Err(RSignal::Error(EvalError::Condition(
            "invalid 'length.out' value".to_string(),
        )));
    }
    let content = r_core::vfile::read_file(heap, &path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| {
            RSignal::from(EvalError::Condition(
                "cannot open file: No such file or directory (os error 2)".to_string(),
            ))
        })?;
    let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
    // Column extraction per line — negative widths skip, zero reads nothing.
    let mut columns: Vec<Vec<String>> = vec![Vec::new(); column_count];
    let mut zero_width_flags: Vec<bool> = Vec::new();
    for w in widths.iter().filter(|w| **w >= 0) {
        zero_width_flags.push(*w == 0);
    }
    for line in &lines {
        let chars: Vec<char> = line.chars().collect();
        let mut pos = 0usize;
        let mut col_idx = 0usize;
        for w in &widths {
            if *w < 0 {
                pos += (-*w) as usize;
                continue;
            }
            let width = *w as usize;
            let end = (pos + width).min(chars.len());
            let field: String = if pos < chars.len() {
                chars[pos..end].iter().collect()
            } else {
                String::new()
            };
            columns[col_idx].push(field.trim().to_string());
            col_idx += 1;
            pos += width;
        }
    }
    // Per-column type inference: all-parseable numeric stays numeric,
    // zero-width columns are logical NA throughout exactly as GNU.
    let mut column_objects: Vec<ValueId> = Vec::new();
    for (i, col) in columns.iter().enumerate() {
        if zero_width_flags[i] {
            let nas = vec![r_core::object::NA_INTEGER; col.len()];
            column_objects.push(heap.alloc(RObject::Logical(nas)));
            continue;
        }
        let all_numeric = col.iter().all(|f| f.is_empty() || f.parse::<f64>().is_ok());
        if all_numeric && !col.is_empty() {
            let vals: Vec<f64> = col
                .iter()
                .map(|f| {
                    if f.is_empty() {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        f.parse().unwrap()
                    }
                })
                .collect();
            // Integer fidelity for whole-valued columns exactly as the
            // golden's integer printing shows.
            if vals.iter().all(|v| v.is_nan() || v.fract() == 0.0) {
                let ints: Vec<i32> = vals
                    .iter()
                    .map(|v| {
                        if v.is_nan() {
                            r_core::object::NA_INTEGER
                        } else {
                            *v as i32
                        }
                    })
                    .collect();
                column_objects.push(heap.alloc(RObject::Integer(ints)));
            } else {
                column_objects.push(heap.alloc(RObject::Real(vals)));
            }
        } else {
            let interned: Vec<_> = col
                .iter()
                .map(|f| {
                    if f.is_empty() {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(f)
                    }
                })
                .collect();
            column_objects.push(heap.alloc(RObject::String(interned)));
        }
    }
    let names = (1..=column_count).map(|i| format!("V{i}")).collect();
    build_data_frame(heap, interner, column_objects, names)
}

/// sink — output diversion. sink(file) opens the diversion; sink() with no
/// arguments restores the capture buffer.
pub fn sink_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["file", "append", "type", "split"],
    )?;
    let file = operands[0].unwrap_or(ValueId::NIL);
    let append = operands[1].is_some_and(|arg| logical_scalar(heap, arg));
    let split = operands[3].is_some_and(|arg| logical_scalar(heap, arg));
    if file == ValueId::NIL {
        if heap
            .io
            .output_diversions
            .last()
            .is_some_and(|out| out.connection != ValueId::NIL)
        {
            let destination = heap.io.output_diversions.pop().unwrap();
            heap.io.sink_depth -= 1;
            connection_write(
                heap,
                interner,
                destination.connection,
                destination.text.as_bytes(),
            )?;
        } else {
            heap.io.sink_file = None;
            heap.io.sink_depth = 0;
        }
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    if is_connection(heap, file) || heap.io.browser_files_enabled {
        let file = if is_connection(heap, file) {
            file
        } else {
            let path = string_operand(heap, interner, file)
                .ok_or(EvalError::TypeError("invalid sink file"))?;
            open_file_connection(
                heap,
                interner,
                path,
                if append { "a" } else { "w" }.into(),
                "file",
            )?
        };
        heap.io
            .output_diversions
            .push(r_core::heap::OutputDiversion {
                connection: file,
                text: String::new(),
                split,
            });
        heap.io.sink_depth += 1;
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    let path = string_operand(heap, interner, file).unwrap_or_default();
    let path = r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), &path)
        .map_err(|_| EvalError::TypeError("cannot open sink file"))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&path)
        .map_err(|e| RSignal::from(EvalError::Condition(format!("cannot open sink file: {e}"))))?;
    heap.io.sink_file = Some(file);
    heap.io.sink_depth = 1;
    Ok(ValueId::NIL)
}

/// GNU scan's whitespace tokenizer: quote characters open fields only at a
/// field boundary, never inside an ordinary word; a closing quote terminates
/// that field immediately even when ordinary text follows without whitespace.
/// Newlines inside an open quote are data. A backslash escapes the active
/// quote character even when allowEscapes is false, exactly as scan's quote
/// lattice arranges.
fn scan_whitespace_tokens(content: &str, quote_chars: &str) -> Vec<String> {
    let chars: Vec<char> = content.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut active = false;
    let mut field_start = true;
    let mut quote = None;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if let Some(active_quote) = quote {
            if ch == '\\' && index + 1 < chars.len() && chars[index + 1] == active_quote {
                current.push(active_quote);
                index += 2;
                continue;
            }
            if ch == active_quote {
                quote = None;
                tokens.push(std::mem::take(&mut current));
                active = false;
                field_start = true;
            } else {
                current.push(ch);
            }
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            if active {
                tokens.push(std::mem::take(&mut current));
                active = false;
            }
            field_start = true;
        } else if field_start && quote_chars.contains(ch) {
            quote = Some(ch);
            active = true;
            field_start = false;
        } else {
            current.push(ch);
            active = true;
            field_start = false;
        }
        index += 1;
    }
    if active {
        tokens.push(current);
    }
    tokens
}

/// scan — whitespace-delimited file scanning driven by the template
/// argument's type. The NA token decodes to the type's missing value.
pub fn scan_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "what",
            "nmax",
            "n",
            "sep",
            "quote",
            "dec",
            "skip",
            "nlines",
            "na.strings",
            "flush",
            "fill",
            "strip.white",
            "quiet",
            "blank.lines.skip",
            "multi.line",
            "comment.char",
            "allowEscapes",
            "fileEncoding",
            "encoding",
            "text",
            "skipNul",
        ],
    )?;
    // GNU's nlines lattice exactly — the line cap trimming the input
    // exactly as the arrangement arranges.
    let nlines_val = bound[8].unwrap_or(ValueId::NIL);
    let nlines_cap = numerics_of(heap, nlines_val)
        .ok()
        .and_then(|v| v.first().copied())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as usize);
    // GNU's text lattice exactly — the string input substituting for the
    // file exactly as the arrangement arranges.
    let text_val = bound[20].unwrap_or(ValueId::NIL);
    let content = if !matches!(heap.object(text_val), Some(RObject::Nil) | None)
        && text_val != ValueId::NIL
    {
        string_vec(heap, interner, text_val).join("\n")
    } else {
        let file_val = bound[0]
            .ok_or(EvalError::TypeError("scan requires a file"))
            .map_err(RSignal::from)?;
        if is_connection(heap, file_val) {
            ensure_file_read_open(heap, file_val).map_err(RSignal::from)?;
            let taken = with_conn(heap, file_val, |state| {
                if !state.open || !state.readable {
                    return None;
                }
                state.begin_read();
                // scan(1) fills its input buffer through the connection;
                // the connection position therefore advances over the
                // buffered bytes even when nmax consumes fewer fields.
                // An nlines cap stops the reader right after the last
                // requested line exactly as GNU's scanchar loop does, so a
                // following scan() or readLines() resumes on the next line.
                let start = state.cursor.min(state.read_buf.len());
                let rest = &state.read_buf[start..];
                let consumed = match nlines_cap {
                    Some(cap) => rest
                        .iter()
                        .enumerate()
                        .filter(|(_, byte)| **byte == b'\n')
                        .nth(cap - 1)
                        .map_or(rest.len(), |(at, _)| at + 1),
                    None => rest.len(),
                };
                let text = String::from_utf8_lossy(&rest[..consumed]).into_owned();
                state.cursor = start + consumed;
                Some(text)
            });
            match taken {
                Some(Some(text)) => text,
                _ => return Err(EvalError::TypeError("invalid connection").into()),
            }
        } else {
            let path = string_operand(heap, interner, file_val).unwrap_or_default();
            r_core::vfile::read_to_string(heap, &path).map_err(|e| {
                RSignal::from(EvalError::Condition(format!("cannot open file: {e}")))
            })?
        }
    };
    let what = bound[1].unwrap_or(ValueId::NIL);
    let want_character = matches!(heap.object(what), Some(RObject::String(_)));
    let want_integer = matches!(heap.object(what), Some(RObject::Integer(_)));
    let want_logical = matches!(heap.object(what), Some(RObject::Logical(_)));
    let capped_content = if let Some(cap) = nlines_cap {
        content.lines().take(cap).collect::<Vec<_>>().join("\n")
    } else {
        content.clone()
    };
    // GNU's sep lattice exactly — the delimiter arrangement splitting
    // exactly as the field arrangement arranges.
    let sep_val = bound[4].unwrap_or(ValueId::NIL);
    let sep_text = string_operand(heap, interner, sep_val).unwrap_or_default();
    let quote_text = bound[5]
        .and_then(|quote| string_operand(heap, interner, quote))
        .unwrap_or_else(|| if sep_text == "\n" { "" } else { "'\"" }.to_string());
    let mut owned_tokens: Vec<String> = if sep_text.is_empty() {
        scan_whitespace_tokens(&capped_content, &quote_text)
    } else {
        capped_content
            .split(&sep_text)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty() || sep_text.is_empty())
            .collect()
    };
    // GNU's nmax lattice exactly — the item cap exactly as the
    // arrangement arranges.
    let nmax_val = bound[2].unwrap_or_else(|| bound[3].unwrap_or(ValueId::NIL));
    if let Some(cap) = numerics_of(heap, nmax_val)
        .ok()
        .and_then(|v| v.first().copied())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as usize)
    {
        owned_tokens.truncate(cap);
    }
    // GNU's quiet lattice exactly — the item count reporting exactly as
    // the arrangement arranges.
    let quiet_val = bound[13].unwrap_or(ValueId::NIL);
    let quiet = truthy(heap, quiet_val).unwrap_or(false);
    if !quiet {
        heap.io
            .emit_message(&format!("Read {} items\n", owned_tokens.len()));
    }
    let tokens: Vec<&str> = owned_tokens.iter().map(|t| t.as_str()).collect();
    if want_character {
        let out: Vec<_> = tokens
            .iter()
            .map(|tok| {
                if *tok == "NA" {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(tok)
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    if want_logical {
        let out: Vec<i32> = tokens
            .iter()
            .map(|tok| match *tok {
                "NA" => i32::MIN,
                "TRUE" | "T" | "true" | "1" => 1,
                _ => 0,
            })
            .collect();
        return Ok(heap.alloc(RObject::Logical(out)));
    }
    let out: Vec<f64> = tokens
        .iter()
        .map(|tok| {
            if *tok == "NA" {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else {
                tok.parse::<f64>()
                    .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS))
            }
        })
        .collect();
    // GNU's what lattice exactly — the integer template yielding integer
    // output exactly as the arrangement arranges.
    if want_integer {
        let ints: Vec<i32> = out
            .iter()
            .map(|v| if v.is_nan() { i32::MIN } else { *v as i32 })
            .collect();
        return Ok(heap.alloc(RObject::Integer(ints)));
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// Connection state — the write-through design: write modes append bytes
/// to the real file on every write call so flush is observationally exact,
/// read modes snapshot the file at open and track the cursor position.
/// Mutation flows through RefCell interior mutability inside the shared
/// External Rc — every alias of the connection observes the same state.
pub struct ConnCell(pub std::cell::RefCell<ConnState>);

pub struct ConnState {
    description: String,
    /// The backing path for file connections — raw connections carry no
    /// path at all, their bytes live in the in-memory buffer. Pipe
    /// connections carry the command text here.
    pub path: Option<String>,
    pub open: bool,
    pub readable: bool,
    pub read_buf: Vec<u8>,
    pub cursor: usize,
    positions: FilePositions,
    /// GNU's connection flavor — file/raw/pipe behavior differs even when
    /// the byte buffer shape is shared.
    pub kind: ConnKind,
    /// The mode requested at creation — closed file connections reopen
    /// through the temporary write-text mode exactly as GNU's cat and
    /// writeLines arrange.
    pub mode: String,
    /// Buffered payload for write pipes. rport materializes the pipe at
    /// close rather than streaming bytes into the child incrementally.
    pub pipe_buf: Vec<u8>,
    /// Exit status captured when a read pipe completes (or updated on close
    /// for write pipes), returned invisibly by `close(pipe_con)`.
    pub pipe_status: Option<i32>,
    /// Compressed-connection codec and level when this is a gzfile,
    /// bzfile, or xzfile write stream.
    pub compression: Option<(CompressionCodec, i32)>,
    /// Plain bytes accepted through a compressed write connection. They
    /// become exactly one compressed member when the connection closes.
    pub compression_buf: Vec<u8>,
    /// Stack of lines pushed back via `pushBack()` (top-of-stack = next line read).
    pub pushback: Vec<String>,
}

#[derive(Default)]
struct FilePositions {
    read: usize,
    write: usize,
    writing: bool,
}

impl ConnState {
    pub(super) fn writable(&self) -> bool {
        !self.readable || self.mode.contains('+')
    }

    pub(super) fn begin_read(&mut self) {
        if self.kind == ConnKind::File && self.positions.writing {
            self.positions.write = self.cursor;
            self.cursor = self.positions.read;
            self.positions.writing = false;
        }
    }

    fn binary(&self) -> bool {
        self.kind == ConnKind::Raw || self.mode.ends_with('b')
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConnKind {
    Text,
    File,
    Raw,
    Pipe,
}

/// The compression codec a gzfile/bzfile/xzfile connection applies to
/// its write stream. The plain bytes buffer in the connection and the
/// container is materialized through the backing file when the stream
/// closes — the same complete-member bytes GNU's codec close emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompressionCodec {
    Gzip,
    Bzip2,
    Xz,
}

/// Plain file connections transparently inflate compressed text input,
/// while binary mode exposes the exact source bytes to readBin and to
/// compression wrappers. Update modes cannot transparently decode because
/// writes must address the original byte stream.
fn file_open_bytes(bytes: Vec<u8>, mode: &str, compressed_flavor: bool) -> Vec<u8> {
    let read_mode = mode.is_empty() || mode.starts_with('r');
    if read_mode && !mode.contains('+') && (compressed_flavor || !mode.ends_with('b')) {
        decompress_transparent(bytes)
    } else {
        bytes
    }
}

/// Extract GNU's connection-table index from the integer vector object.
fn connection_index(heap: &Heap, value: ValueId) -> Option<usize> {
    match heap.object(value) {
        Some(RObject::Integer(vals)) if vals.len() == 1 && vals[0] >= 0 => Some(vals[0] as usize),
        _ => None,
    }
}

/// Resolve the external identity object GNU's conn_id attribute exposes.
/// User connections resolve through the session's integer-indexed table;
/// pre-conversion external objects remain readable as a compatibility
/// fallback inside this implementation slice.
fn connection_external(heap: &Heap, value: ValueId) -> Option<ValueId> {
    if matches!(heap.object(value), Some(RObject::External(_))) {
        return Some(value);
    }
    let index = connection_index(heap, value)?;
    if index < 3 {
        return None;
    }
    heap.io.connection_table.get(index).copied().flatten()
}

/// Scoped access to the connection state through the shared cell — the
/// downcast reference is enough because RefCell provides the mutation.
pub fn with_conn<R>(heap: &Heap, value: ValueId, f: impl FnOnce(&mut ConnState) -> R) -> Option<R> {
    let external = connection_external(heap, value)?;
    match heap.object(external) {
        Some(RObject::External(any)) => any
            .downcast_ref::<ConnCell>()
            .map(|cell| f(&mut cell.0.borrow_mut())),
        _ => None,
    }
}

/// Register a user connection in GNU's lowest-free-slot table discipline —
/// stdin/stdout/stderr own indexes 0/1/2, so user connections start at 3.
fn register_connection(heap: &mut Heap, external: ValueId) -> i32 {
    for index in 3..heap.io.connection_table.len() {
        if heap.io.connection_table[index].is_none() {
            heap.io.connection_table[index] = Some(external);
            return index as i32;
        }
    }
    while heap.io.connection_table.len() < 3 {
        heap.io.connection_table.push(None);
    }
    heap.io.connection_table.push(Some(external));
    (heap.io.connection_table.len() - 1) as i32
}

/// Construct GNU's user-visible connection object: a length-one integer
/// vector carrying the table index, classed by flavor, with the shared
/// external identity in the conn_id attribute.
fn make_connection_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    cell: std::rc::Rc<ConnCell>,
    flavor: &str,
) -> Result<ValueId, EvalError> {
    let external = heap.alloc(RObject::External(cell));
    let index = register_connection(heap, external);
    let conn = heap.alloc(RObject::Integer(vec![index]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string(flavor),
        interner.intern_string("connection"),
    ]));
    let conn = copy_with_attrib(heap, interner, conn, "class", class)?;
    copy_with_attrib(heap, interner, conn, "conn_id", external)
}

/// GNU's standard connection objects — integer indexes 0, 1 and 2 with
/// only the terminal/connection class attribute.
fn standard_connection_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    index: i32,
) -> Result<ValueId, EvalError> {
    let conn = heap.alloc(RObject::Integer(vec![index]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("terminal"),
        interner.intern_string("connection"),
    ]));
    copy_with_attrib(heap, interner, conn, "class", class)
}

pub fn is_connection(heap: &Heap, value: ValueId) -> bool {
    if matches!(heap.object(value), Some(RObject::External(any)) if any.downcast_ref::<ConnCell>().is_some())
    {
        return true;
    }
    match connection_index(heap, value) {
        Some(index) if index < 3 => true,
        Some(index) => heap
            .io.connection_table
            .get(index)
            .copied()
            .flatten()
            .is_some_and(|external| matches!(heap.object(external), Some(RObject::External(any)) if any.downcast_ref::<ConnCell>().is_some())),
        None => false,
    }
}

/// file(path, mode) — create the connection exactly as GNU: write modes
/// truncate the target immediately, read modes snapshot at open.
pub fn file_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 6)?;
    let path = string_operand(heap, interner, operands[0]).ok_or(EvalError::TypeError(
        "'description' must be a character string",
    ))?;
    let mode = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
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
    // only the native/UTF-8/latin1 input lattice is accepted. An unknown
    // encoding raises "invalid connection" and leaves no table entry behind.
    let mut cursor = args;
    let mut encoding = None;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tagged = matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "encoding");
        if tagged {
            let value = eval(heap, interner, car, caller_env)?;
            let value = force_if_promise(heap, interner, value)?;
            encoding = string_operand(heap, interner, value);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if encoding.is_none()
        && let Some(value) = operands.get(3)
    {
        encoding = string_operand(heap, interner, *value);
    }
    if let Some(encoding) = encoding
        && !matches!(encoding.as_str(), "" | "native.enc" | "UTF-8" | "latin1")
    {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    }
    // GNU hands the mode to fopen(), which rejects anything but r/w/a
    // with optional '+' and 'b'/'t': the open fails with a warning and
    // "cannot open the connection", leaving the target file untouched.
    let valid_mode = mode.is_empty() || {
        let mut chars = mode.chars();
        matches!(chars.next(), Some('r' | 'w' | 'a')) && chars.all(|c| matches!(c, '+' | 'b' | 't'))
    };
    if !valid_mode && !path.is_empty() {
        signal_warning(
            heap,
            interner,
            &format!("cannot open file '{path}': Invalid argument"),
            caller_env,
        )?;
        return Err(EvalError::Condition("cannot open the connection".to_string()).into());
    }
    heap.eval.visible = true;
    open_file_connection(heap, interner, path, mode, "file")
}

pub fn open_file_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    path: String,
    mode: String,
    flavor: &str,
) -> EvalResult {
    if path == "\0NA" {
        return Err(EvalError::Condition("invalid 'description' argument".to_string()).into());
    }
    let anonymous = flavor == "file" && path.is_empty();
    let mode = if anonymous && mode != "w+b" {
        "w+".to_owned()
    } else {
        mode
    };
    let description = path.clone();
    let path = if !anonymous && heap.io.browser_files_enabled {
        r_core::vfile::browser_absolute(heap, &path)
            .map_err(|_| EvalError::Condition("cannot open the connection".into()))?
    } else {
        path
    };
    let lazy = matches!(flavor, "file" | "gzfile" | "bzfile" | "xzfile") && mode.is_empty();
    let readable = mode.starts_with('r') || mode.contains('+');
    let mut read_buf = Vec::new();
    if !anonymous && !lazy {
        let existing_append = mode.starts_with('a') && r_core::vfile::file_exists(heap, &path);
        if mode.starts_with('r') || existing_append && readable {
            let bytes = r_core::vfile::read_file(heap, &path)
                .map_err(|_| EvalError::Condition("cannot open the connection".into()))?;
            read_buf = file_open_bytes(
                bytes,
                &mode,
                matches!(flavor, "gzfile" | "bzfile" | "xzfile"),
            );
        } else if !existing_append {
            r_core::vfile::write_file(heap, &path, &[])
                .map_err(|_| EvalError::Condition("cannot open the connection".into()))?;
        }
    }
    let write = if mode.starts_with('a') {
        r_core::vfile::file_len(heap, &path)
            .map_err(|_| EvalError::Condition("cannot open the connection".into()))?
    } else {
        0
    };
    let state = ConnState {
        description,
        path: (!anonymous).then_some(path),
        open: !lazy,
        readable,
        read_buf,
        cursor: 0,
        positions: FilePositions {
            write,
            ..Default::default()
        },
        kind: ConnKind::File,
        mode,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    make_connection_object(heap, interner, cell, flavor).map_err(RSignal::from)
}

/// Encode one complete compressed member exactly as GNU's connection
/// codecs emit it: gzip carries mtime zero and the Unix OS byte, bzip2
/// uses the requested block level, and xz uses liblzma's CRC32 check —
/// the header shape GNU R's connections produce.
fn compress_connection_bytes(
    bytes: &[u8],
    codec: CompressionCodec,
    level: i32,
) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    match codec {
        CompressionCodec::Gzip => {
            let level = level.clamp(0, 9) as u32;
            let mut encoder = flate2::GzBuilder::new()
                .mtime(0)
                .operating_system(3)
                .write(Vec::new(), flate2::Compression::new(level));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("gzip compression failed: {e}")))
        }
        CompressionCodec::Bzip2 => {
            let level = level.clamp(1, 9) as u32;
            let mut encoder =
                bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(level));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("bzip2 compression failed: {e}")))
        }
        CompressionCodec::Xz => {
            let preset = level.unsigned_abs().min(9);
            let mut options = lzma_rust2::XzOptions::with_preset(preset);
            options.set_check_sum_type(lzma_rust2::CheckType::Crc32);
            let mut encoder = lzma_rust2::XzWriter::new(Vec::new(), options)
                .map_err(|e| EvalError::Condition(format!("xz compression failed: {e}")))?;
            encoder
                .write_all(bytes)
                .map_err(|e| EvalError::Condition(format!("xz compression failed: {e}")))?;
            encoder
                .finish()
                .map_err(|e| EvalError::Condition(format!("xz compression failed: {e}")))
        }
    }
}

/// Compress bytes exactly as GNU memCompress's codec switch arranges.
/// gzip here is zlib's RFC1950 stream (not the gzip file container) at
/// level 6; bzip2 uses block level 9; xz uses liblzma's 9|EXTREME filter
/// settings with a CRC32 stream check. The zlib deflater is the vendored
/// pure-Rust stock-zlib port so the emitted bytes are canonical zlib's,
/// not merely another valid deflate stream.
fn compress_mem_bytes(bytes: &[u8], codec: i32) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    match codec {
        1 => Ok(bytes.to_vec()),
        2 => Ok(zlib_bitexact_rs::zlib_compress_level6(bytes)),
        3 => {
            let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("internal error in memCompress: {e}")))
        }
        4 => {
            // lzma_lzma_preset(9 | LZMA_PRESET_EXTREME): dict 64MiB,
            // lc=3 lp=0 pb=2, normal/bt4, nice_len=273, depth=512.
            let lzma_options = lzma_rust2::LzmaOptions::new(
                1 << 26,
                3,
                0,
                2,
                lzma_rust2::EncodeMode::Normal,
                273,
                lzma_rust2::MfType::Bt4,
                512,
            );
            let mut options = lzma_rust2::XzOptions::with_preset(9);
            options.lzma_options = lzma_options;
            options.set_check_sum_type(lzma_rust2::CheckType::Crc32);
            let mut encoder = lzma_rust2::XzWriter::new(Vec::new(), options)
                .map_err(|e| EvalError::Condition(format!("internal error in memCompress: {e}")))?;
            encoder
                .write_all(bytes)
                .map_err(|e| EvalError::Condition(format!("internal error in memCompress: {e}")))?;
            encoder
                .finish()
                .map_err(|e| EvalError::Condition(format!("internal error in memCompress: {e}")))
        }
        5 => Err(EvalError::Condition(
            "Zstd compression support was not included in this R binary.".to_string(),
        )),
        _ => Ok(bytes.to_vec()),
    }
}

/// GNU internal memCompress(from, type): raw input in, compressed raw out.
/// The base closure performs character conversion and codec-name matching;
/// this entry receives the positional integer codec exactly as do_memCompress.
pub fn mem_compress_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let input = match heap.object(operands[0]) {
        Some(RObject::Raw(bytes)) => bytes.clone(),
        _ => {
            return Err(EvalError::Condition("'from' must be raw or character".to_string()).into());
        }
    };
    let codec = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0),
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i32,
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0),
        _ => 0,
    };
    let compressed = compress_mem_bytes(&input, codec)?;
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Raw(compressed)))
}

fn inflate_zlib_or_gzip(input: &[u8]) -> Result<Vec<u8>, EvalError> {
    use std::io::Read;
    let mut out = Vec::new();
    let result = if input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b {
        flate2::read::GzDecoder::new(input).read_to_end(&mut out)
    } else {
        flate2::read::ZlibDecoder::new(input).read_to_end(&mut out)
    };
    result
        .map_err(|_| {
            EvalError::Condition("internal error -3 in memDecompress(type = \"gzip\")".to_string())
        })
        .map(|_| out)
}

fn inflate_bzip2_mem(input: &[u8]) -> Result<Vec<u8>, EvalError> {
    use std::io::Read;
    let mut out = Vec::new();
    bzip2::read::BzDecoder::new(input)
        .read_to_end(&mut out)
        .map_err(|_| {
            EvalError::Condition("internal error -5 in memDecompress(type = \"bzip2\")".to_string())
        })
        .map(|_| out)
}

fn inflate_xz_mem(input: &[u8]) -> Result<Vec<u8>, EvalError> {
    use std::io::Read;
    let mut out = Vec::new();
    lzma_rust2::XzReader::new(input, true)
        .read_to_end(&mut out)
        .map_err(|_| {
            EvalError::Condition(
                "internal error 7 in memDecompress(type = \"xz\") at 1".to_string(),
            )
        })
        .map(|_| out)
}

/// GNU internal memDecompress(from, type). The unknown codec sniffs the
/// same magic family as comp_type_from_memory — gzip files and zlib's
/// default 78 9c header, bzip2's block magic, xz and zstd — warning and
/// passing input through when nothing is recognized.
pub fn mem_decompress_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let input = match heap.object(operands[0]) {
        Some(RObject::Raw(bytes)) => bytes.clone(),
        _ => {
            return Err(EvalError::Condition("'from' must be raw or character".to_string()).into());
        }
    };
    let mut codec = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0),
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i32,
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0),
        _ => 0,
    };
    if codec == 5 {
        if input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b
            || input.len() >= 2 && input[0] == 0x78 && input[1] == 0x9c
        {
            codec = 2;
        } else if input.len() >= 10
            && input.starts_with(b"BZh")
            && (b'1'..=b'9').contains(&input[3])
            && (input[4..10] == [0x31, 0x41, 0x59, 0x26, 0x53, 0x59]
                || input[4..10] == [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
        {
            codec = 3;
        } else if input.len() >= 5 && input[0] == 0xfd && input[1..5] == *b"7zXZ" {
            codec = 4;
        } else if input.len() >= 4 && input[..4] == [0x28, 0xb5, 0x2f, 0xfd] {
            codec = 6;
        } else {
            signal_warning(
                heap,
                interner,
                "unknown compression, assuming none",
                caller_env,
            )?;
            codec = 1;
        }
    }
    let plain = match codec {
        1 => input,
        2 => inflate_zlib_or_gzip(&input)?,
        3 => inflate_bzip2_mem(&input)?,
        4 => inflate_xz_mem(&input)?,
        6 => {
            return Err(EvalError::Condition(
                "Zstd compression support was not included in this R binary.".to_string(),
            )
            .into());
        }
        _ => input,
    };
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Raw(plain)))
}

/// Materialize a compressed write stream into its backing file. Returns
/// true when the connection is a compressed write stream, whether or not
/// payload bytes were accepted; closing an opened empty compressed stream
/// still emits that codec's empty member exactly as GNU.
fn finish_compressed_write(heap: &mut Heap, con: ValueId) -> Result<bool, EvalError> {
    let pending = with_conn(heap, con, |state| {
        let (codec, level) = state.compression?;
        if state.readable || !state.open {
            return None;
        }
        let payload = std::mem::take(&mut state.compression_buf);
        let path = state.path.clone();
        let append = state.mode.starts_with('a');
        Some((codec, level, payload, path, append))
    })
    .flatten();
    let Some((codec, level, payload, path, append)) = pending else {
        return Ok(with_conn(heap, con, |state| state.compression.is_some()).unwrap_or(false));
    };
    let compressed = compress_connection_bytes(&payload, codec, level)?;
    if let Some(path) = path {
        let pos = if append {
            r_core::vfile::file_len(heap, &path).unwrap_or(0)
        } else {
            0
        };
        r_core::vfile::write_file_at(heap, &path, pos, append, &compressed)
            .map_err(|e| EvalError::Condition(e.to_string()))?;
    }
    let _ = with_conn(heap, con, |state| {
        state.cursor = compressed.len();
    });
    Ok(true)
}

/// gzfile/bzfile/xzfile(description, open, encoding, compression) — the
/// compressed file constructors. GNU's base closures supply their codec's
/// default compression level; the empty open mode stays a closed read
/// connection until the first use exactly as file() does, and a write use
/// reopens in the temporary write direction.
pub fn compressed_file_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    codec: CompressionCodec,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 4)?;
    let path = string_operand(heap, interner, operands[0]).ok_or(EvalError::TypeError(
        "'description' must be a character string",
    ))?;
    let mode = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let default_level = match codec {
        CompressionCodec::Gzip | CompressionCodec::Xz => 6,
        CompressionCodec::Bzip2 => 9,
    };
    let level = operands
        .get(3)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.first().copied(),
            Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as i32),
            _ => None,
        })
        .unwrap_or(default_level);
    let flavor = match codec {
        CompressionCodec::Gzip => "gzfile",
        CompressionCodec::Bzip2 => "bzfile",
        CompressionCodec::Xz => "xzfile",
    };
    let con = open_file_connection(heap, interner, path, mode, flavor)?;
    let registered = with_conn(heap, con, |state| {
        state.compression = Some((codec, level));
    });
    if registered.is_none() {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    heap.eval.visible = true;
    Ok(con)
}

/// Inflate one gzip stream into a temporary vector before publishing it to
/// the connection. The chunk loop checks the session allocation budget
/// before growth so compressed input cannot bypass admission merely because
/// connection payloads live outside object slots. Failure leaves the source
/// connection untouched and therefore closeable/reusable.
fn inflate_gzcon_bytes(heap: &Heap, compressed: &[u8]) -> Result<(Vec<u8>, bool), EvalError> {
    use std::io::Read;
    if compressed.len() < 2 || compressed[0] != 0x1f || compressed[1] != 0x8b {
        return Ok((compressed.to_vec(), false));
    }
    let mut decoder = flate2::read::MultiGzDecoder::new(compressed);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = decoder
            .read(&mut chunk)
            .map_err(|_| EvalError::Condition("invalid compressed data".to_owned()))?;
        if count == 0 {
            break;
        }
        let end = out
            .len()
            .checked_add(count)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(end, 1)?;
        out.try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        out.extend_from_slice(&chunk[..count]);
    }
    Ok((out, true))
}

/// gzcon(con, level, allowNonCompressed, text) — wrap the active binary
/// connection stream. The compressed bytes come from the connection's own
/// admitted snapshot/cursor, never by re-reading the description through the
/// host filesystem; browser files therefore decode exactly as uploaded while
/// their stored source bytes remain unchanged.
pub fn gzcon_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let con = operands[0];
    let allow_noncompressed = coerce_logical_scalar(heap, operands[2])
        .map_err(RSignal::from)?
        .unwrap_or(true);
    let _text = coerce_logical_scalar(heap, operands[3])
        .map_err(RSignal::from)?
        .unwrap_or(false);
    if !is_connection(heap, con) {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    let compressed = with_conn(heap, con, |state| {
        if !state.open {
            return Err(EvalError::Condition("connection is not open".to_owned()));
        }
        // GNU's PR#14237 lattice exactly — a writable text connection
        // fails with its specific guidance ahead of the generic binary
        // mode check exactly as do_gzcon arranges.
        if state.kind == ConnKind::Text && state.mode.starts_with('w') {
            return Err(EvalError::Condition(
                "cannot create a 'gzcon' connection from a writable textConnection; maybe use rawConnection"
                    .to_owned(),
            ));
        }
        if !state.binary() {
            return Err(EvalError::Condition(
                "can only use read- or write- binary connections".to_owned(),
            ));
        }
        if !state.readable {
            return Err(EvalError::Condition(
                "'read' not enabled for this connection".to_owned(),
            ));
        }
        state.begin_read();
        let cursor = state.cursor.min(state.read_buf.len());
        Ok(state.read_buf[cursor..].to_vec())
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    let (inflated, compressed_input) = inflate_gzcon_bytes(heap, &compressed)?;
    if !compressed_input && !allow_noncompressed {
        signal_warning(
            heap,
            interner,
            "file stream does not have gzip magic number",
            caller_env,
        )?;
    }
    let published = with_conn(heap, con, |state| {
        state.read_buf = inflated;
        state.cursor = 0;
        state.positions = FilePositions::default();
        state.description = format!("gzcon({})", state.description);
    });
    if published.is_none() {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    let index = connection_index(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
    let external =
        connection_external(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
    let alias = heap.alloc(RObject::Integer(vec![index as i32]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("gzcon"),
        interner.intern_string("connection"),
    ]));
    let alias = copy_with_attrib(heap, interner, alias, "class", class).map_err(RSignal::from)?;
    let alias =
        copy_with_attrib(heap, interner, alias, "conn_id", external).map_err(RSignal::from)?;
    heap.eval.visible = true;
    Ok(alias)
}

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
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&command)
            .output()
            .map_err(|e| EvalError::Condition(format!("cannot open the connection: {e}")))?;
        (output.stdout, Some(output.status.code().unwrap_or(0)))
    } else {
        (Vec::new(), Some(0))
    };
    let state = ConnState {
        description: command.clone(),
        path: Some(command),
        open: true,
        readable,
        read_buf,
        cursor: 0,
        positions: FilePositions::default(),
        kind: ConnKind::Pipe,
        mode,
        pipe_buf: Vec::new(),
        pipe_status,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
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
    if let Some(index) = connection_index(heap, operands[0])
        && index < 3
    {
        return Err(EvalError::Condition("cannot close standard connections".to_string()).into());
    }
    if let Some(index) = connection_index(heap, operands[0])
        && let Some((env, sym)) = heap.io.text_connection_targets.get(&index).copied()
    {
        let value = text_connection_value(heap, interner, operands[0], true)?;
        r_core::env::mutate_binding_public(heap, env, sym, |b| {
            b.value = value;
            b.locked = false;
        })
        .map_err(|_| EvalError::TypeError("invalid text connection binding"))?;
        heap.io.text_connection_targets.remove(&index);
    }
    finish_compressed_write(heap, operands[0])?;
    let outcome = with_conn(heap, operands[0], |state| {
        state.open = false;
        let pipe_write = if state.kind == ConnKind::Pipe && !state.readable {
            Some((
                state.path.clone().unwrap_or_default(),
                std::mem::take(&mut state.pipe_buf),
            ))
        } else {
            None
        };
        (pipe_write, state.pipe_status)
    });
    match outcome {
        Some((pipe_write, mut pipe_status)) => {
            if let Some((command, payload)) = pipe_write {
                system::require_host_process(heap)?;
                let child = std::process::Command::new("/bin/sh")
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
            if let Some(index) = connection_index(heap, operands[0])
                && index >= 3
                && index < heap.io.connection_table.len()
            {
                heap.io.connection_table[index] = None;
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
fn ensure_file_write_open(heap: &mut Heap, con: ValueId) -> Result<(), EvalError> {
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

/// Materialize a closed lazy file connection for reading exactly as the
/// first readLines/scan use arranges — the bytes enter the shared buffer
/// and the cursor starts at the head.
pub(super) fn ensure_file_read_open(heap: &mut Heap, con: ValueId) -> Result<(), EvalError> {
    let needed = with_conn(heap, con, |state| {
        if state.kind == ConnKind::File && !state.open {
            state
                .path
                .clone()
                .map(|path| (path, state.mode.clone(), state.compression.is_some()))
        } else {
            None
        }
    })
    .flatten();
    let Some((path, mode, compressed_flavor)) = needed else {
        return Ok(());
    };
    let bytes = r_core::vfile::read_file(heap, &path)
        .map_err(|_| EvalError::Condition("cannot open the connection".to_owned()))?;
    let plain = file_open_bytes(bytes, &mode, compressed_flavor);
    let opened = with_conn(heap, con, |state| {
        state.open = true;
        state.readable = true;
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
    let Some((already_open, kind, path, compressed_flavor)) = with_conn(heap, con, |state| {
        (
            state.open,
            state.kind,
            state.path.clone(),
            state.compression.is_some(),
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
    let readable = mode.starts_with('r');
    if kind == ConnKind::File {
        let Some(path) = path else {
            return Err(EvalError::Condition("cannot open the connection".to_string()).into());
        };
        if readable {
            let bytes = r_core::vfile::read_file(heap, &path)
                .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
            let plain = file_open_bytes(bytes, &mode, compressed_flavor);
            let _ = with_conn(heap, con, |state| {
                state.open = true;
                state.readable = true;
                state.mode = mode;
                state.read_buf = plain;
                state.cursor = 0;
            });
        } else {
            if mode.starts_with('w') {
                r_core::vfile::write_file(heap, &path, &[])
                    .map_err(|_| EvalError::Condition("cannot open the connection".to_string()))?;
            }
            let write = if mode.starts_with('a') {
                r_core::vfile::file_len(heap, &path).unwrap_or(0)
            } else {
                0
            };
            let _ = with_conn(heap, con, |state| {
                state.open = true;
                state.readable = false;
                state.mode = mode;
                state.cursor = 0;
                state.positions.write = write;
            });
        }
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
    if with_conn(heap, con, |state| state.pushback.clear()).is_none() {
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
    let len = with_conn(heap, con, |state| state.pushback.len() as i32).unwrap_or(0);
    Ok(heap.alloc(RObject::Integer(vec![len])))
}

/// Append bytes through a write connection — file connections write
/// through to disk, raw connections grow their in-memory buffer exactly
/// as GNU's raw connection arranges. Direction is checked before any
/// byte moves and real I/O errors propagate instead of being swallowed.
pub fn connection_write(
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
                heap.emit(&String::from_utf8_lossy(bytes));
                return Ok(());
            }
            2 => {
                heap.io.emit_message(&String::from_utf8_lossy(bytes));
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
        let buffered = state.path.is_none() || state.readable;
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
        let value = text_connection_value(heap, interner, con, false)?;
        r_core::env::mutate_binding_public(heap, env, sym, |b| b.value = value)
            .map_err(|_| EvalError::TypeError("invalid text connection binding"))?;
    }
    Ok(())
}

/// writeChar(object, con, nchars, eos) — raw bytes through the connection
/// exactly as GNU's binary write, nchars truncating the text.
pub fn writechar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut nchars: Option<usize> = None;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("nchars") => {
                nchars = match heap.object(v) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        vals.first().copied().map(|x| x as usize)
                    }
                    Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as usize),
                    _ => None,
                };
            }
            Some("eos") | Some("useBytes") => {}
            _ => positional.push(v),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if positional.len() >= 2 {
        let text = string_vec(heap, interner, positional[0]).join("");
        let bytes: Vec<u8> = match nchars {
            Some(n) => text.bytes().take(n).collect(),
            None => text.bytes().collect(),
        };
        connection_write(heap, interner, positional[1], &bytes).map_err(RSignal::from)?;
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// readChar(con, nchars, useBytes) — n raw bytes from the cursor as one
/// string advancing exactly as GNU's binary read; the path form reads
/// the file head directly.
pub fn readchar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let n = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            vals.first().copied().unwrap_or(0) as usize
        }
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as usize,
        _ => 0,
    };
    if is_connection(heap, operands[0]) {
        let outcome = with_conn(heap, operands[0], |state| {
            if !state.open {
                return None;
            }
            state.begin_read();
            let start = state.cursor.min(state.read_buf.len());
            let end = start.saturating_add(n).min(state.read_buf.len());
            let slice = state.read_buf[start..end].to_vec();
            state.cursor = end;
            Some(slice)
        });
        return match outcome {
            Some(Some(slice)) => {
                let text: String = slice.iter().map(|b| *b as char).collect();
                Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
            }
            _ => Err(EvalError::TypeError("invalid connection").into()),
        };
    }
    if let Some(path) = string_operand(heap, interner, operands[0]) {
        let bytes = r_core::vfile::read_file(heap, &path)
            .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
        let slice: Vec<u8> = bytes.into_iter().take(n).collect();
        let text: String = slice.iter().map(|b| *b as char).collect();
        return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
    }
    Err(EvalError::TypeError("invalid connection").into())
}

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
        description,
        path: None,
        open: true,
        readable,
        read_buf: bytes,
        cursor,
        positions: FilePositions::default(),
        kind: ConnKind::Raw,
        mode,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    heap.eval.visible = true;
    make_connection_object(heap, interner, cell, "rawConnection").map_err(RSignal::from)
}

mod binary;
pub use binary::{readbin_primitive, writebin_primitive};
mod position;
pub(super) use position::{
    connection_summary, get_all_connections, get_connection, is_seekable, seek,
};

pub(super) fn capture_output_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Each argument evaluates in order; everything the evaluation
    // writes to the output buffer drains into the result as one
    // element per line exactly as GNU's sink capture.
    let roots = heap.eval.eval_roots.frame();
    let mut exprs = Vec::new();
    let mut messages = false;
    let mut file = ValueId::NIL;
    let mut append = false;
    let mut split = false;
    for (expr, tag) in raw_args_tagged(heap, args) {
        match pairlist_tag_text(heap, interner, tag).as_str() {
            "type" => {
                let kind = force_arg(heap, interner, expr, caller_env)?;
                let kind = string_operand(heap, interner, kind).unwrap_or_default();
                if !matches!(kind.as_str(), "output" | "message") {
                    return Err(EvalError::TypeError("invalid capture type").into());
                }
                messages = kind == "message";
            }
            "file" => {
                file = force_arg(heap, interner, expr, caller_env)?;
                roots.protect(file);
            }
            "append" => {
                let flag = force_arg(heap, interner, expr, caller_env)?;
                append = logical_scalar(heap, flag);
            }
            "split" => {
                let flag = force_arg(heap, interner, expr, caller_env)?;
                split = logical_scalar(heap, flag);
            }
            _ => exprs.push(expr),
        }
    }
    let index = if messages {
        let index = heap.io.message_captures.len();
        heap.io.message_captures.push(String::new());
        index
    } else {
        let index = heap.io.output_diversions.len();
        heap.io
            .output_diversions
            .push(r_core::heap::OutputDiversion {
                connection: ValueId::NIL,
                text: String::new(),
                split,
            });
        index
    };
    let result = (|| -> Result<(), RSignal> {
        for arg in exprs {
            let value = eval(heap, interner, arg, caller_env)?;
            if heap.eval.visible {
                printing::print_value_through_base_print(heap, interner, value, caller_env)?;
            }
        }
        Ok(())
    })();
    let captured = if messages {
        heap.io.message_captures.remove(index)
    } else if index < heap.io.output_diversions.len() {
        heap.io.output_diversions.remove(index).text
    } else {
        String::new()
    };
    if file != ValueId::NIL {
        let written = if is_connection(heap, file) {
            connection_write(heap, interner, file, captured.as_bytes())
        } else if let Some(path) = string_operand(heap, interner, file) {
            let written = if append {
                r_core::vfile::write_file_at(heap, &path, 0, true, captured.as_bytes()).map(|_| ())
            } else {
                r_core::vfile::write_file(heap, &path, captured.as_bytes())
            };
            written.map_err(|error| EvalError::Condition(format!("cannot open sink file: {error}")))
        } else {
            Err(EvalError::TypeError(
                "'file' must be NULL, a character string or a connection",
            ))
        };
        result?;
        written?;
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    result?;
    let lines: Vec<r_core::intern::InternedStr> = captured
        .lines()
        .map(|l| interner.intern_string(l))
        .collect();
    Ok(heap.alloc(RObject::String(lines)))
}

pub(super) fn text_connection(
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
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(line.as_bytes());
        bytes.push(b'\n');
    }
    let cursor = if readable { 0 } else { bytes.len() };
    let state = ConnState {
        description,
        mode,
        open: true,
        readable,
        read_buf: bytes,
        cursor,
        kind: ConnKind::Text,
        path: None,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        positions: FilePositions::default(),
        pushback: Vec::new(),
    };
    if let Some((env, sym)) = target
        && r_core::env::binding_is_locked(heap, env, sym)
    {
        return Err(EvalError::TypeError("binding is locked").into());
    }
    let conn = make_connection_object(
        heap,
        names,
        std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state))),
        "textConnection",
    )?;
    if let Some((env, sym)) = target {
        let value = text_connection_value(heap, names, conn, false)?;
        r_core::env::define(heap, env, sym, value)
            .map_err(|_| EvalError::TypeError("cannot bind text connection"))?;
        r_core::env::lock_binding(heap, env, sym)
            .map_err(|_| EvalError::TypeError("cannot lock text connection binding"))?;
        heap.io
            .text_connection_targets
            .insert(connection_index(heap, conn).unwrap(), (env, sym));
    }
    Ok(conn)
}

pub(super) fn text_connection_value(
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod atomic_copy_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn sandbox() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "rport-atomic-copy-test-{}-{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn exclusive_publication_falls_back_when_hard_links_are_rejected() {
        let root = sandbox();
        let staged = root.join("staged");
        let destination = root.join("destination");
        std::fs::write(&staged, b"new").unwrap();
        publish_staged_exclusive_with(&staged, &destination, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected hard-link rejection",
            ))
        })
        .unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        assert!(!staged.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn exclusive_publication_preserves_a_concurrent_destination() {
        let root = sandbox();
        let staged = root.join("staged");
        let destination = root.join("destination");
        std::fs::write(&staged, b"new").unwrap();
        std::fs::write(&destination, b"old").unwrap();
        let error = publish_staged_exclusive_with(&staged, &destination, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected hard-link rejection",
            ))
        })
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_copy_replaces_bytes_and_cleans_staging() {
        let root = sandbox();
        let source = root.join("source");
        let destination = root.join("destination");
        std::fs::write(&source, b"new").unwrap();
        std::fs::write(&destination, b"old").unwrap();
        copy_host_file_atomically(&source, &destination, true).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
