use super::*;
use r_core::intern::InternedStr;
use std::fmt::Write;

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

/// Escape invalid UTF-8 bytes as lowercase `<xx>` per byte while preserving
/// valid UTF-8 sequences verbatim (GNU R 4.6+, r-dev-day issue 156).
fn intern_dcf_utf8(interner: &mut SymbolInterner, bytes: &[u8]) -> InternedStr {
    if let Ok(valid) = std::str::from_utf8(bytes) {
        return interner.intern_string(valid);
    }
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                out.push_str(valid);
                break;
            }
            Err(err) => {
                let good = err.valid_up_to();
                if good > 0
                    && let Ok(prefix) = std::str::from_utf8(&rest[..good])
                {
                    out.push_str(prefix);
                }
                let bad = rest[good];
                let _ = write!(&mut out, "<{bad:02x}>");
                rest = &rest[good + 1..];
            }
        }
    }
    interner.intern_string(&out)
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
                field_output_ids.push(intern_dcf_utf8(interner, tag));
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
                flat.push(intern_dcf_utf8(interner, bytes));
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
