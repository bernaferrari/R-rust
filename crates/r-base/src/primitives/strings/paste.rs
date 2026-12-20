//! `paste`/`paste0` concatenation and ASCII-to-UTF-8 byte escaping helpers.

use super::super::*;
use super::coerce::{gnu_boolean_scalar, strings_of_value};

/// `paste(...)` — elementwise string concatenation with recycling. Tagged
/// `sep` and `collapse` arguments control joining; untagged arguments are
/// the vector operands in order. `paste0` maps here with an empty default
/// separator — resolved by call name at the import boundary, so the slice
/// reads the separator argument identically for both spellings.
pub fn paste_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    default_sep: &str,
) -> EvalResult {
    // GNU's internal contract is list-first:
    //   paste(list(...), sep, collapse, recycle0)
    //   paste0(list(...), collapse, recycle0)
    // The closure layer owns dots collection and defaults. This arm therefore
    // never interprets argument tags as vector operands; every operand is
    // positional exactly as do_paste arranges.
    let use_sep = default_sep == " ";
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        if use_sep { 4 } else { 3 },
        &roots,
    )?;
    let items: Vec<ValueId> = match heap.object(operands[0]) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Err(EvalError::Condition("invalid first argument".to_string()).into()),
    };
    use r_core::intern::{EncMark, InternedStr};
    let mut sep = None;
    let collapse_index;
    let recycle_index;
    if use_sep {
        let sep_value = operands[1];
        let valid =
            matches!(heap.object(sep_value), Some(RObject::String(vals)) if !vals.is_empty());
        if !valid {
            return Err(EvalError::Condition("invalid separator".to_string()).into());
        }
        sep = match heap.object(sep_value) {
            Some(RObject::String(vals)) => {
                let text = interner.string_text(vals[0]);
                if text == "\0NA" {
                    return Err(EvalError::Condition("invalid separator".to_string()).into());
                }
                if interner.enc_mark(vals[0]) == EncMark::Bytes {
                    return Err(EvalError::TypeError(
                        "translating strings with \"bytes\" encoding is not allowed",
                    )
                    .into());
                }
                Some(vals[0])
            }
            _ => unreachable!(),
        };
        collapse_index = 2;
        recycle_index = 3;
    } else {
        collapse_index = 1;
        recycle_index = 2;
    }
    let collapse_value = operands[collapse_index];
    let collapse: Option<InternedStr> = if collapse_value == ValueId::NIL
        || matches!(heap.object(collapse_value), Some(RObject::Nil))
    {
        None
    } else {
        let valid =
            matches!(heap.object(collapse_value), Some(RObject::String(vals)) if !vals.is_empty());
        if !valid {
            return Err(EvalError::Condition("invalid 'collapse' argument".to_string()).into());
        }
        match heap.object(collapse_value) {
            Some(RObject::String(vals)) => {
                let text = interner.string_text(vals[0]);
                if text == "\0NA" {
                    return Err(
                        EvalError::Condition("invalid 'collapse' argument".to_string()).into(),
                    );
                }
                Some(vals[0])
            }
            _ => unreachable!(),
        }
    };
    let recycle0 =
        gnu_boolean_scalar(heap, interner, operands[recycle_index]).map_err(RSignal::from)?;
    let empty_result = |heap: &mut Heap,
                        interner: &mut SymbolInterner,
                        collapse: &Option<InternedStr>|
     -> EvalResult {
        if collapse.is_some() {
            let empty = interner.intern_string("");
            Ok(heap.alloc(RObject::String(vec![empty])))
        } else {
            Ok(heap.alloc(RObject::String(Vec::new())))
        }
    };
    if items.is_empty() {
        return empty_result(heap, interner, &collapse);
    }

    let mut columns: Vec<Vec<InternedStr>> = Vec::new();
    let mut maxlen = 0usize;
    for item in items {
        // As in do_paste, a string is already a column, regardless of
        // class. Other objects go through the regular as.character call.
        let mut column = match heap.object(item) {
            Some(RObject::String(_)) => strings_of_value(heap, interner, item)?,
            _ if get_attrib(heap, interner, item, "class").is_some() => {
                let value = roots.protect(evaluation::eval_call_with_values(
                    heap,
                    interner,
                    caller_env,
                    "as.character",
                    &[item],
                )?);
                let Some(RObject::String(text)) = heap.object(value) else {
                    let op = if use_sep { "paste" } else { "paste0" };
                    return Err(EvalError::Condition(format!(
                        "non-string argument to .Internal({op})"
                    ))
                    .into());
                };
                heap.check_allocation(text.len(), size_of::<InternedStr>())?;
                text.clone()
            }
            Some(RObject::Symbol { name, .. }) => vec![interner.symbol_print_name(*name)],
            None if item == ValueId::MISSING => vec![interner.intern_string("")],
            // Preserve one label per top-level element. In particular,
            // expressions are data, and a nested vector is not flattened.
            Some(
                RObject::List(_) | RObject::Expression(_) | RObject::Real(_) | RObject::Complex(_),
            ) => coercion::character_labels(heap, interner, item)?,
            Some(RObject::Language { .. } | RObject::Pairlist { .. }) => {
                let value = roots.protect(coercion::coerce_character(heap, interner, item)?);
                strings_of_value(heap, interner, value)?
            }
            object
                if item == ValueId::EMPTY_ENV
                    || matches!(object, Some(RObject::Environment { .. })) =>
            {
                return Err(
                    EvalError::TypeError("environments cannot be coerced to other types").into(),
                );
            }
            Some(object @ (RObject::Closure { .. } | RObject::Primitive(_))) => {
                let ty = if matches!(object,RObject::Primitive(id) if id.is_special()) {
                    "special"
                } else {
                    r_core::prim::type_name(heap, item)
                };
                return Err(EvalError::Condition(format!(
                    "cannot coerce type '{ty}' to vector of type 'character'"
                ))
                .into());
            }
            _ => strings_of_value(heap, interner, item)?,
        };
        // paste deliberately renders NA_STRING as the two letters rather
        // than propagating missingness exactly as do_paste documents.
        for element in column.iter_mut() {
            if interner.string_text(*element) == "\0NA" {
                *element = interner.intern_string("NA");
            }
        }
        if recycle0 && column.is_empty() {
            return empty_result(heap, interner, &collapse);
        }
        maxlen = maxlen.max(column.len());
        columns.push(column);
    }
    if maxlen == 0 {
        return empty_result(heap, interner, &collapse);
    }

    if collapse.is_none()
        && columns.len() == 1
        && columns[0]
            .iter()
            .all(|&item| interner.string_bytes(item).is_ascii())
    {
        // A single ASCII column has no separators or encoding conversions.
        // Missing values have already been rendered as "NA".
        if let Some(column) = columns.pop() {
            return Ok(heap.alloc(RObject::String(column)));
        }
    }

    // GNU recycles nonzero columns silently. A zero-length column contributes
    // no characters, but the separator positions between columns remain —
    // paste(1:3, character(0)) therefore ends each element with sep.
    let mut out = Vec::with_capacity(maxlen);
    let mut row = Vec::with_capacity(columns.len());
    for i in 0..maxlen {
        row.clear();
        row.extend(
            columns
                .iter()
                .map(|column| column.get(i % column.len().max(1)).copied()),
        );
        out.push(join_paste_row(heap, interner, &row, sep, false)?);
    }
    if let Some(separator) = collapse {
        let row: Vec<_> = out.iter().copied().map(Some).collect();
        out = vec![join_paste_row(heap, interner, &row, Some(separator), true)?];
    }
    Ok(heap.alloc(RObject::String(out)))
}

/// Convert unknown native bytes in a C-locale UTF-8 paste. A diagnostic
/// may stop partway through an expansion at its fixed errbuf boundary.
pub(in crate::primitives) fn visit_ascii_as_utf8(
    bytes: &[u8],
    mut emit: impl FnMut(&[u8]) -> bool,
) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in bytes {
        let keep = if byte.is_ascii() {
            emit(std::slice::from_ref(byte))
        } else {
            emit(&[
                b'<',
                HEX[(byte >> 4) as usize],
                HEX[(byte & 15) as usize],
                b'>',
            ])
        };
        if !keep {
            break;
        }
    }
}

/// GNU `translateCharUTF8` as a byte operation. Unknown native text in a
/// UTF-8 locale passes through byte-for-byte — including invalid bytes —
/// while latin1 input uses the pinned CP1252 supplement. The two non-UTF-8
/// native families decode their byte encoding rather than treating the input
/// as UTF-8 merely because its bytes happen to parse that way.
fn paste_translate_utf8(
    interner: &SymbolInterner,
    id: r_core::intern::InternedStr,
    native: r_core::locale::NativeEncoding,
) -> Result<Vec<u8>, EvalError> {
    use r_core::intern::EncMark;
    use r_core::locale::NativeEncoding;
    let bytes = interner.string_bytes(id);
    match interner.enc_mark(id) {
        EncMark::Bytes => Err(EvalError::TypeError(
            "translating strings with \"bytes\" encoding is not allowed",
        )),
        EncMark::Utf8 => Ok(bytes.to_vec()),
        EncMark::Latin1 => Ok(r_core::intern::latin1_bytes_text(bytes).into_bytes()),
        EncMark::Unknown => match native {
            NativeEncoding::Utf8 => Ok(bytes.to_vec()),
            NativeEncoding::Latin1 => Ok(r_core::intern::latin1_bytes_text(bytes).into_bytes()),
            NativeEncoding::Ascii => {
                let mut out = Vec::with_capacity(bytes.len());
                visit_ascii_as_utf8(bytes, |piece| {
                    out.extend_from_slice(piece);
                    true
                });
                Ok(out)
            }
        },
    }
}

fn join_paste_row(
    heap: &Heap,
    interner: &mut SymbolInterner,
    row: &[Option<r_core::intern::InternedStr>],
    separator: Option<r_core::intern::InternedStr>,
    collapse: bool,
) -> Result<r_core::intern::InternedStr, EvalError> {
    use r_core::intern::EncMark;
    let marks = row
        .iter()
        .flatten()
        .copied()
        .chain(separator.filter(|_| row.len() > 1 || collapse));
    let mut bytes_mode = false;
    let mut utf8 = false;
    let mut known = false;
    let mut all_known = true;
    for id in marks {
        let mark = interner.enc_mark(id);
        bytes_mode |= mark == EncMark::Bytes;
        utf8 |= mark == EncMark::Utf8;
        known |= mark != EncMark::Unknown;
        all_known &= mark != EncMark::Unknown || interner.string_bytes(id).is_ascii();
    }
    let mark = if bytes_mode {
        EncMark::Bytes
    } else if utf8 || known && all_known {
        EncMark::Utf8
    } else {
        EncMark::Unknown
    };
    let mut bytes = Vec::new();
    for (index, id) in row.iter().enumerate() {
        for piece in separator.filter(|_| index != 0).into_iter().chain(*id) {
            // GNU chooses the translation family before concatenating: bytes
            // input copies storage verbatim, any UTF-8-marked input engages
            // translateCharUTF8 for the whole row, and otherwise every piece
            // passes through translateChar into the session native encoding.
            // The last arrangement still leaves unknown native bytes verbatim
            // while translating latin1, so invalid bytes survive without
            // suppressing the declared-encoding conversion.
            let part: std::borrow::Cow<'_, [u8]> = if bytes_mode {
                interner.string_bytes(piece).into()
            } else if utf8 {
                paste_translate_utf8(interner, piece, heap.io.native_encoding)?.into()
            } else {
                r_core::locale::translate_char_to_native(
                    interner.string_bytes(piece),
                    interner.enc_mark(piece),
                    heap.io.native_encoding,
                )
                .map_err(EvalError::TypeError)?
                .into()
            };
            let length = bytes
                .len()
                .checked_add(part.len())
                .ok_or(EvalError::TypeError("result would exceed 2^31-1 bytes"))?;
            if length > i32::MAX as usize {
                return Err(EvalError::TypeError("result would exceed 2^31-1 bytes"));
            }
            if length > bytes.capacity() {
                heap.check_allocation(length, 1)?;
                bytes
                    .try_reserve(part.len())
                    .map_err(|_| EvalError::TypeError("memory limit exceeded"))?;
            }
            bytes.extend_from_slice(&part);
        }
    }
    Ok(interner.intern_bytes_marked(&bytes, mark))
}
