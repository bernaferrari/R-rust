use super::*;

mod input;
pub(super) mod table_header;
use input::FileInput;
pub(super) use input::{Request, read_window};

fn cat_object_type_name(object: Option<&RObject>) -> &'static str {
    match object {
        Some(RObject::List(_)) => "list",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Primitive(id)) => id.type_name(),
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
    use std::borrow::Cow;
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 6, &roots)?;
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
    let seps = match heap.object(sepr) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => return Err(EvalError::Condition("invalid 'sep' specification".to_string()).into()),
    };
    let nlsep = seps
        .iter()
        .any(|&id| interner.string_bytes(id).contains(&b'\n'));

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
            if !(1.0..(f64::from(i32::MAX) + 1.0)).contains(&n) {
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

    let label_ids = match heap.object(labels) {
        Some(RObject::Nil) | None => Vec::new(),
        Some(RObject::String(vals)) => vals.clone(),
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

    let scipen = lookup_option(heap, interner, "scipen")
        .map(|v| first_as_integer(heap, v))
        .filter(|&v| v != i32::MIN)
        .unwrap_or(0);
    let native = heap.io.native_encoding;
    let put = |heap: &Heap, output: &mut Vec<u8>, part: &[u8]| -> Result<(), EvalError> {
        if part.len() > output.capacity() - output.len() {
            heap.check_allocation(output.len().saturating_add(part.len()), 1)?;
            output
                .try_reserve(part.len())
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            heap.check_allocation(output.capacity(), 1)?;
        }
        output.extend_from_slice(part);
        Ok(())
    };
    let render = |heap: &Heap, id| -> Result<Cow<'_, [u8]>, EvalError> {
        use r_core::intern::EncMark;
        let bytes = interner.string_bytes(id);
        if bytes == b"\0NA" {
            return Ok(Cow::Borrowed(b"NA"));
        }
        let mark = interner.enc_mark(id);
        if mark == EncMark::Unknown
            || (mark == EncMark::Utf8 && native == r_core::locale::NativeEncoding::Utf8)
        {
            return Ok(Cow::Borrowed(bytes));
        }
        if mark == EncMark::Bytes {
            let mut out = Vec::new();
            const HEX: &[u8; 16] = b"0123456789abcdef";
            for &b in bytes {
                if (32..=127).contains(&b) {
                    put(heap, &mut out, &[b])?;
                } else {
                    put(
                        heap,
                        &mut out,
                        &[b'\\', b'x', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]],
                    )?;
                }
            }
            return Ok(Cow::Owned(out));
        }
        let mut out = Vec::new();
        let mut status = Ok(());
        r_core::locale::visit_native_bytes(bytes, mark, native, |part| {
            status = put(heap, &mut out, part);
            status.is_ok()
        })
        .map_err(EvalError::TypeError)?;
        status?;
        Ok(Cow::Owned(out))
    };
    // GNU measures separators and labels with Rstrlen, but uses the
    // translated byte length (strlen) of each data element.
    let columns = |id| {
        let bytes = interner.string_bytes(id);
        if bytes
            .iter()
            .all(|&b| (b' '..=b'~').contains(&b) && b != b'\\')
        {
            bytes.len()
        } else {
            r_core::print::encode_string_field(interner, id, None, native).2
        }
    };
    heap.check_allocation(seps.len(), size_of::<(Cow<'_, [u8]>, usize)>())?;
    let mut separators = Vec::new();
    separators
        .try_reserve_exact(seps.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for id in seps {
        let text = render(heap, id)?;
        let width = if fill_positive { columns(id) } else { 0 };
        separators.push((text, width));
    }
    let sep_at = |ntot: isize| -> (&[u8], usize) {
        if separators.is_empty() {
            (b"", 0)
        } else {
            let (text, width) = &separators[(ntot.max(0) as usize) % separators.len()];
            (text, *width)
        }
    };
    let mut output = Vec::new();
    let mut width = 0usize;
    let mut ntot = 0isize;
    let mut nlines = 0usize;
    let newline = |heap: &Heap,
                   output: &mut Vec<u8>,
                   width: &mut usize,
                   nlines: usize|
     -> Result<(), EvalError> {
        put(heap, output, b"\n")?;
        *width = 0;
        // Only the first label uses trChar. cat_newline calls
        // EncodeString with a minimum width of one and left adjustment.
        if fill_positive && !label_ids.is_empty() {
            let id = label_ids[nlines % label_ids.len()];
            let (label, field_width) =
                r_core::print::encode_character_field(interner, id, None, native);
            put(heap, output, label.as_bytes())?;
            if field_width == 0 {
                put(heap, output, b" ")?;
            }
            put(heap, output, b" ")?;
            *width = columns(id) + 1;
        }
        Ok(())
    };

    let mut invalid = None;
    for (iobj, &object_id) in objects.iter().enumerate() {
        materialize_operand(heap, object_id)?;
        let is_null =
            object_id == ValueId::NIL || matches!(heap.object(object_id), Some(RObject::Nil));
        if iobj != 0 && !is_null {
            put(heap, &mut output, sep_at(ntot).0)?;
            ntot += 1;
        }
        // cat skips empty objects, including empty environments. A closure
        // has length one and a populated environment has a nonempty frame.
        let n = vectors::storage_length(heap, object_id)?;
        if n == 0 {
            continue;
        }
        if !label_ids.is_empty() && iobj == 0 && fill_positive {
            let id = label_ids[0];
            put(heap, &mut output, &render(heap, id)?)?;
            put(heap, &mut output, b" ")?;
            width += columns(id) + 1;
            nlines += 1;
        }
        let Some(object) = heap.object(object_id) else {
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
            // The previous arguments and separator have already been
            // written in GNU. Flush that prefix through the same connection
            // and cleanup as success, without appending a final newline.
            invalid = Some(EvalError::Condition(format!(
                "argument {} (type '{}') cannot be handled by 'cat'",
                1 + iobj,
                cat_object_type_name(Some(object))
            )));
            break;
        }
        let cat_element = |object: &RObject, idx: usize| -> Result<Cow<'_, [u8]>, EvalError> {
            if let RObject::String(values) = object {
                return render(heap, values[idx]);
            }
            Ok(Cow::Owned(
                r_core::print::format_cat_element_with_scipen(
                    interner, object, idx, digits, scipen,
                )
                .into_bytes(),
            ))
        };
        let mut p = cat_element(object, 0).map_err(RSignal::from)?;
        let mut w = p.len();
        let mut sepw = sep_at(ntot).1;
        if iobj > 0 && width + w + sepw > pwidth {
            newline(heap, &mut output, &mut width, nlines)?;
            nlines += 1;
        }
        let mut i = 0usize;
        while i < n {
            put(heap, &mut output, &p)?;
            width += w + sepw;
            if i + 1 < n {
                put(heap, &mut output, sep_at(ntot).0)?;
                p = cat_element(object, i + 1).map_err(RSignal::from)?;
                w = p.len();
                sepw = sep_at(ntot).1;
                if width + w + sepw > pwidth {
                    newline(heap, &mut output, &mut width, nlines)?;
                    nlines += 1;
                }
            } else {
                ntot -= 1;
            }
            i += 1;
            ntot += 1;
        }
    }
    if invalid.is_none() && (pwidth != usize::MAX || nlsep) {
        put(heap, &mut output, b"\n")?;
    }

    connection_write(heap, interner, file, &output).map_err(RSignal::from)?;
    if !wasopen && connection_index(heap, file).is_some_and(|index| index >= 3) {
        // cat's private cleanup closes the stream without unregistering the
        // connection object — unlike close(), the closed object remains a
        // valid connection and can reopen on a later write exactly as GNU.
        let _ = with_conn(heap, file, |state| state.open = false);
    }
    if let Some(error) = invalid {
        return Err(error.into());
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
        connection_write_text(heap, interner, con_arg, &content).map_err(RSignal::from)?;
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
    let window = read_window(heap, con, Request::All)?;
    let payload = with_conn(heap, con, |state| {
        if !state.open || !state.readable {
            return None;
        }
        let bytes = state.remaining(&window);
        let len = bytes.len();
        let result = heap.check_allocation(len, 1).map(|_| bytes.to_vec());
        state.cursor += len;
        Some(result)
    })
    .flatten()
    .transpose()?;
    if !wasopen {
        let _ = with_conn(heap, con, ConnState::close_input);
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

// GNU asVecSize consumes the first element. A negative count asks for
// every remaining line, while -999 is the invalid-size sentinel.
fn read_lines_limit(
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
        let line_bytes =
            if index == 0 && heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8 {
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

mod copy;
pub use copy::{file_copy_primitive, file_rename_primitive};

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

mod sink;
pub use sink::sink_primitive;
pub(super) use sink::{capture_output_builtin, sink_number};

mod scan;
pub use scan::scan_primitive;

/// Connection state — the write-through design: write modes append bytes
/// to the real file on every write call so flush is observationally exact,
/// regular files fetch bounded windows at their logical cursor.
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
    input: FileInput,
    pub cursor: usize,
    positions: FilePositions,
    device: Option<std::io::BufWriter<std::fs::File>>,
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
    text_encoding: TextEncoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TextEncoding {
    #[default]
    Native,
    Latin1,
    Utf16Le,
    Utf16Be,
    Utf16,
}

impl TextEncoding {
    fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "" | "native.enc" | "utf-8" | "utf8" | "utf-8-bom" => Some(Self::Native),
            "latin1" | "iso-8859-1" => Some(Self::Latin1),
            "ucs-2le" | "ucs2le" | "utf-16le" | "utf16le" => Some(Self::Utf16Le),
            "ucs-2be" | "ucs2be" | "utf-16be" | "utf16be" => Some(Self::Utf16Be),
            "ucs-2" | "ucs2" | "utf-16" | "utf16" => Some(Self::Utf16),
            _ => None,
        }
    }

    fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16Le | Self::Utf16Be | Self::Utf16)
    }

    fn decode_utf16(self, bytes: &[u8]) -> Vec<u8> {
        let (little_endian, payload) = match self {
            Self::Utf16Le => (true, bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes)),
            Self::Utf16Be => (false, bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes)),
            Self::Utf16 => {
                if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
                    (true, rest)
                } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
                    (false, rest)
                } else {
                    (cfg!(target_endian = "little"), bytes)
                }
            }
            _ => return bytes.to_vec(),
        };
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if little_endian {
                    u16::from_le_bytes(c)
                } else {
                    u16::from_be_bytes(c)
                }
            })
            .collect();
        let text: String = char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        text.into_bytes()
    }
}

#[derive(Default)]
struct FilePositions {
    // Underlying file offset after filling GNU's text connection buffer.
    // The logical cursor still tracks only bytes the caller has consumed.
    text_buffer_end: usize,
    // scan() reads one byte of the following field and pushes it back
    // without a line break. Binary reads bypass this byte.
    scan_lookahead: Option<(usize, u8)>,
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

    fn take_scan_prefix(&mut self) -> Option<char> {
        let (index, byte) = self.positions.scan_lookahead.take()?;
        if self.cursor == index + 1 {
            // Rejoin the byte with its source before decoding UTF-8.
            self.cursor = index;
            None
        } else {
            // An intervening binary read moved the underlying cursor.
            Some(char::from(byte))
        }
    }

    fn discard_pushback(&mut self) {
        self.pushback.clear();
        self.positions.scan_lookahead = None;
    }

    fn finish_text_read(&mut self, start: usize, end: usize) {
        // File connections fill 4096 bytes at a time, starting at the
        // current file offset after an explicit seek.
        const BUFFER_SIZE: usize = 4096;
        if self.kind == ConnKind::File && !self.binary() && self.compression.is_none() {
            let base = start.max(self.positions.text_buffer_end);
            if self.cursor > base {
                let fills = (self.cursor - base).div_ceil(BUFFER_SIZE);
                self.positions.text_buffer_end = base
                    .saturating_add(fills.saturating_mul(BUFFER_SIZE))
                    .min(end);
            }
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
    Unz,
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

fn connection_payload(heap: &Heap, value: ValueId) -> Option<&std::rc::Rc<dyn std::any::Any>> {
    let external = connection_external(heap, value)?;
    let RObject::External(payload) = heap.object(external)? else {
        return None;
    };
    Some(
        payload
            .downcast_ref::<r_core::object::ConnectionIdentity>()
            .map_or(payload, |id| &id.cell),
    )
}

pub(super) fn connection_cell(heap: &Heap, value: ValueId) -> Option<std::rc::Rc<ConnCell>> {
    connection_payload(heap, value)?.clone().downcast().ok()
}

/// Borrow the shared state directly for operations that cannot mutate the heap.
pub fn with_conn<R>(heap: &Heap, value: ValueId, f: impl FnOnce(&mut ConnState) -> R) -> Option<R> {
    let cell = connection_payload(heap, value)?.downcast_ref::<ConnCell>()?;
    Some(f(&mut cell.0.borrow_mut()))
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
    let serial = heap
        .io
        .connection_serial
        .checked_add(1)
        .ok_or(EvalError::TypeError("connection identity exhausted"))?;
    heap.io.connection_serial = serial;
    let external = heap.alloc(RObject::External(std::rc::Rc::new(
        r_core::object::ConnectionIdentity { serial, cell },
    )));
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
    matches!(connection_index(heap, value), Some(0..=2))
        || connection_payload(heap, value).is_some_and(|payload| payload.is::<ConnCell>())
}

/// file(path, mode) — create the connection exactly as GNU: write modes
/// truncate the target immediately. Ordinary input reads live file windows.
pub fn file_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "description",
            "open",
            "blocking",
            "encoding",
            "method",
            "raw",
        ],
    )?;
    let path = match bound[0] {
        Some(id) => string_operand(heap, interner, id).ok_or(EvalError::TypeError(
            "'description' must be a character string",
        ))?,
        None => String::new(),
    };
    let mode = bound[1]
        .and_then(|id| string_operand(heap, interner, id))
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
    // an unknown encoding raises "invalid connection" and leaves no table entry behind.
    let encoding = bound[3]
        .and_then(|id| string_operand(heap, interner, id))
        .unwrap_or_default();
    let text_encoding = TextEncoding::parse(&encoding)
        .ok_or_else(|| EvalError::Condition("invalid connection".to_string()))?;
    if !bound[5].is_some_and(|v| logical_scalar(heap, v)) && system::directory_exists(heap, &path) {
        signal_warning(
            heap,
            interner,
            &format!("'raw = FALSE' but '{path}' is not a regular file"),
            caller_env,
        )?;
    }
    heap.eval.visible = true;
    let connection = open_file_connection(
        heap,
        interner,
        path.clone(),
        mode.clone(),
        "file",
        caller_env,
    )?;
    let decoded_utf16 = if text_encoding.is_utf16()
        && !mode.contains('b')
        && !mode.is_empty()
        && (mode.starts_with('r') || mode.contains('+'))
    {
        r_core::vfile::read_file(heap, &path)
            .ok()
            .map(|raw| text_encoding.decode_utf16(&raw))
    } else {
        None
    };
    with_conn(heap, connection, |state| {
        state.text_encoding = text_encoding;
        if let Some(decoded) = decoded_utf16 {
            state.input = FileInput::default();
            state.read_buf = decoded;
            state.cursor = 0;
        }
    });
    Ok(connection)
}

// Character devices are streams. A positioned write can fail before it
// reaches the device and loses the distinction between a failed write
// and a failed close. Keep their output buffered like a C FILE stream.
#[cfg(unix)]
fn device_stream(
    heap: &Heap,
    path: &str,
) -> Result<Option<std::io::BufWriter<std::fs::File>>, EvalError> {
    use std::os::unix::fs::FileTypeExt;
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) {
        return Ok(None);
    }
    let host = r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), path)
        .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
    if !std::fs::metadata(&host).is_ok_and(|m| m.file_type().is_char_device()) {
        return Ok(None);
    }
    heap.check_allocation(4096, 1)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(host)
        .map_err(|_| EvalError::TypeError("cannot open the connection"))?;
    if !file
        .metadata()
        .is_ok_and(|m| m.file_type().is_char_device())
    {
        return Err(EvalError::TypeError("cannot open the connection"));
    }
    Ok(Some(std::io::BufWriter::with_capacity(4096, file)))
}

fn device_error(err: &std::io::Error) -> String {
    let message = err.to_string();
    if let Some((text, _)) = message.split_once(" (os error ") {
        text.to_owned()
    } else {
        message
    }
}

pub fn flush_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use std::io::Write;
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    sink::flush_pending(heap, interner, con)?;
    if let Some(Err(err)) =
        with_conn(heap, con, |state| state.device.as_mut().map(Write::flush)).flatten()
    {
        return Err(EvalError::Condition(format!(
            "Error writing to connection:  {}",
            device_error(&err)
        ))
        .into());
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn isatty_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args(heap, interner, args, caller_env, 1)?;
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

pub(super) fn is_incomplete_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    if with_conn(heap, con, |_| ()).is_none() {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    }
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

pub(super) fn truncate_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let con = eval_args(heap, interner, args, caller_env, 1)?[0];
    let Some(writable) = with_conn(heap, con, |state| state.writable()) else {
        return Err(EvalError::Condition("invalid connection".to_string()).into());
    };
    if !writable {
        return Err(
            EvalError::Condition("can only truncate a writable connection".to_string()).into(),
        );
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn check_file_target(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    path: &str,
    description: &str,
    mode: &str,
    flavor: &str,
) -> Result<(), RSignal> {
    if !system::directory_exists(heap, path) {
        return Ok(());
    }
    if flavor != "gzfile" && mode.starts_with(['w', 'a']) {
        return Err(open_error(
            heap,
            interner,
            caller,
            description,
            flavor,
            std::io::ErrorKind::IsADirectory.into(),
        ));
    }
    signal_warning(
        heap,
        interner,
        &format!("cannot open file '{description}': it is a directory"),
        caller,
    )?;
    Err(EvalError::Condition("cannot open the connection".to_owned()).into())
}

fn open_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller: ValueId,
    path: &str,
    flavor: &str,
    error: std::io::Error,
) -> RSignal {
    let reason = system::file_reason(&error);
    let message = match flavor {
        "bzfile" => format!("cannot open bzip2-ed file '{path}', probable reason '{reason}'"),
        "gzfile" | "xzfile" => {
            format!("cannot open compressed file '{path}', probable reason '{reason}'")
        }
        _ => format!("cannot open file '{path}': {reason}"),
    };
    match signal_warning(heap, interner, &message, caller) {
        Err(signal) => signal,
        Ok(()) => EvalError::Condition("cannot open the connection".to_string()).into(),
    }
}

/// Validate before any create/truncate, for both constructors and open().
/// GNU gzip defaults unknown modes to reading. Do not emulate the unsafe
/// interpretation of an embedded 'w' as permission to truncate.
fn file_readable(mode: &str, flavor: &str) -> Option<bool> {
    let mut chars = mode.chars();
    let first = chars.next()?;
    if !matches!(first, 'r' | 'w' | 'a')
        || !matches!(
            chars.as_str(),
            "" | "b" | "t" | "+" | "+b" | "b+" | "+t" | "t+"
        )
    {
        return (flavor == "gzfile" && !mode.contains(['w', '+']) && !mode.starts_with('a'))
            .then_some(true);
    }
    Some(first == 'r' || mode.contains('+'))
}

fn compressed_flavor(compression: Option<(CompressionCodec, i32)>) -> &'static str {
    match compression {
        Some((CompressionCodec::Gzip, _)) => "gzfile",
        Some((CompressionCodec::Bzip2, _)) => "bzfile",
        Some((CompressionCodec::Xz, _)) => "xzfile",
        None => "file",
    }
}

pub fn open_file_connection(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    path: String,
    mode: String,
    flavor: &str,
    caller_env: ValueId,
) -> EvalResult {
    if path == "\0NA" {
        return Err(EvalError::Condition("invalid 'description' argument".to_string()).into());
    }
    let anonymous = flavor == "file" && path.is_empty();
    let mode = if flavor == "url" && mode.is_empty() {
        "r".to_string()
    } else if anonymous && mode != "w+b" {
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
    let readable = if lazy {
        false
    } else {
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
    };
    let mut input = FileInput::default();
    let mut read_buf = Vec::new();
    if !anonymous && !lazy {
        check_file_target(
            heap,
            interner,
            caller_env,
            &path,
            &description,
            &mode,
            flavor,
        )?;
        let existing_append = mode.starts_with('a') && r_core::vfile::file_exists(heap, &path);
        if (mode.starts_with('w') || mode.starts_with('a')) && !existing_append {
            r_core::vfile::write_file(heap, &path, &[]).map_err(|error| {
                open_error(heap, interner, caller_env, &description, flavor, error)
            })?;
        }
        if readable {
            (input, read_buf) = FileInput::open_reporting(
                heap,
                interner,
                caller_env,
                &path,
                &description,
                &mode,
                flavor,
            )?;
        }
    }
    let write = if mode.starts_with('a') {
        r_core::vfile::file_len(heap, &path)
            .map_err(|_| EvalError::Condition("cannot open the connection".into()))?
    } else {
        0
    };
    #[cfg(unix)]
    let device = if flavor == "file" && !anonymous && mode == "w" {
        device_stream(heap, &path)?
    } else {
        None
    };
    #[cfg(not(unix))]
    let device = None;
    let cursor = input.initial_read_position(write);
    let state = ConnState {
        input,
        description,
        path: (!anonymous).then_some(path),
        open: !lazy,
        readable,
        read_buf,
        cursor,
        positions: FilePositions {
            write,
            ..Default::default()
        },
        kind: ConnKind::File,
        mode,
        device,
        pipe_buf: Vec::new(),
        pipe_status: None,
        compression: None,
        compression_buf: Vec::new(),
        pushback: Vec::new(),
        text_encoding: TextEncoding::Native,
    };
    let cell = std::rc::Rc::new(ConnCell(std::cell::RefCell::new(state)));
    make_connection_object(heap, interner, cell, flavor).map_err(RSignal::from)
}

/// Encode one complete compressed member exactly as GNU's connection
/// codecs emit it: gzip carries mtime zero and the Unix OS byte, bzip2
/// uses the requested block level, and xz uses liblzma's CRC32 check —
/// the header shape GNU R's connections produce.
pub(super) fn compress_connection_bytes(
    heap: &Heap,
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
            super::serialization::encode_xz(heap, bytes, options)
        }
    }
}

/// Compress bytes exactly as GNU memCompress's codec switch arranges.
/// gzip here is zlib's RFC1950 stream (not the gzip file container) at
/// level 6; bzip2 uses block level 9; xz uses liblzma's 9|EXTREME filter
/// settings with a CRC32 stream check. The zlib deflater is the vendored
/// pure-Rust stock-zlib port so the emitted bytes are canonical zlib's,
/// not merely another valid deflate stream.
fn compress_mem_bytes(heap: &Heap, bytes: &[u8], codec: i32) -> Result<Vec<u8>, EvalError> {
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
            super::serialization::encode_xz(heap, bytes, options)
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
    let compressed = compress_mem_bytes(heap, &input, codec)?;
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Raw(compressed)))
}

fn inflate_zlib_or_gzip(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    let result = if input.starts_with(&[0x1f, 0x8b]) {
        super::serialization::read_payload(Some(heap), || flate2::read::GzDecoder::new(input))
    } else {
        super::serialization::read_payload(Some(heap), || flate2::read::ZlibDecoder::new(input))
    };
    result.map_err(|_| {
        EvalError::Condition(r#"internal error -3 in memDecompress(type = "gzip")"#.into())
    })
}

fn inflate_bzip2_mem(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    super::serialization::read_payload(Some(heap), || bzip2::read::BzDecoder::new(input)).map_err(
        |_| EvalError::Condition(r#"internal error -5 in memDecompress(type = "bzip2")"#.into()),
    )
}

fn inflate_xz_mem(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    super::serialization::read_xz(Some(heap), input).map_err(|_| {
        EvalError::Condition(r#"internal error 7 in memDecompress(type = "xz") at 1"#.into())
    })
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
        2 => inflate_zlib_or_gzip(heap, &input)?,
        3 => inflate_bzip2_mem(heap, &input)?,
        4 => inflate_xz_mem(heap, &input)?,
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
    let compressed = match compress_connection_bytes(heap, &payload, codec, level) {
        Ok(bytes) => bytes,
        Err(error) => {
            with_conn(heap, con, |state| state.compression_buf = payload);
            return Err(error);
        }
    };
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
    let con = open_file_connection(heap, interner, path, mode, flavor, caller_env)?;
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
        heap.check_allocation(compressed.len(), 1)?;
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
    let window = read_window(heap, con, Request::All)?;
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
        let bytes=state.remaining(&window);heap.check_allocation(bytes.len(),1)?;Ok(bytes.to_vec())
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    drop(window);
    let _compressed = heap.reserve_workspace(compressed.capacity())?;
    let (inflated, compressed_input) = inflate_gzcon_bytes(heap, &compressed)?;
    let input = FileInput::retained(heap, inflated.capacity())?;
    if !compressed_input && !allow_noncompressed {
        signal_warning(
            heap,
            interner,
            "file stream does not have gzip magic number",
            caller_env,
        )?;
    }
    let published = with_conn(heap, con, |state| {
        state.input = input;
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

fn close_connection(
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

pub(super) fn unz_internal(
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
pub(super) fn ensure_file_read_open(heap: &mut Heap, con: ValueId) -> Result<(), EvalError> {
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
        let raw = super::foreign::read_zip_member(heap, zipfile, member)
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

fn open_connection(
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
        let raw = super::foreign::read_zip_member(heap, zipfile, member)?;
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
pub(super) fn connection_write_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    con: ValueId,
    text: &str,
) -> Result<(), EvalError> {
    sink::flush_pending(heap, interner, con)?;
    write_text_payload(heap, interner, con, text)
}

fn write_text_payload(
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

mod fixed_text;
pub use fixed_text::{readchar_primitive, writechar_primitive};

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

mod binary;
pub use binary::{readbin_primitive, writebin_primitive};
mod position;
pub(super) use position::{
    connection_summary, get_all_connections, get_connection, is_seekable, seek,
};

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
    make_text_connection(heap, names, description, mode, lines, target)
}

fn make_text_connection(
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
    sink::flush_pending(heap, names, con)?;
    text_snapshot(heap, names, con, flush)
}

fn text_snapshot(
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

#[cfg(test)]
mod stream_tests {
    use super::with_conn;
    use crate::session::Session;
    use std::io::BufWriter;

    #[test]
    fn buffered_stream_failure_is_reported_at_write_or_close() {
        let mut session = Session::new();
        for size in [1, 8192] {
            let con = session.eval_value("con <- file('', 'w+')").unwrap();
            // A read-only handle supplies a deterministic write failure,
            // including on hosts that don't have a full device.
            let read_only =
                std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
            with_conn(&session.heap, con, |state| {
                state.device = Some(BufWriter::with_capacity(4096, read_only))
            })
            .unwrap();
            let observed=session.eval_script(&format!(r#"
                tryCatch({{
                    writeLines(strrep('x', {size}), con)
                    close(con)
                }}, warning=function(w) cat('warning',startsWith(conditionMessage(w),'Problem closing connection')),
                    error=function(e) cat('error',startsWith(conditionMessage(e),'Error writing to connection')))
            "#)).unwrap();
            assert_eq!(
                observed,
                if size == 1 {
                    "warning TRUE"
                } else {
                    "error TRUE"
                }
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn full_device_distinguishes_small_and_large_table_writes() {
        let mut session = Session::new();
        let output = session
            .eval_script(
                r#"
            for(n in c(1L, 10000L)){
                tryCatch(write.table(data.frame(x=seq_len(n)), file="/dev/full"),
                         warning=function(w)cat(conditionMessage(w),"\n",sep=""),
                         error=function(e)cat(conditionMessage(e),"\n",sep=""))
            }
        "#,
            )
            .unwrap();
        assert_eq!(
            output,
            concat!(
                "Problem closing connection:  No space left on device\n",
                "Error writing to connection:  No space left on device\n"
            )
        );
    }
}
