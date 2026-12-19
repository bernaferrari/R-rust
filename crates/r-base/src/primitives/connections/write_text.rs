use super::*;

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
