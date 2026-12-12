use super::*;

/// Coerce a value to its character representation with GNU formatting for
/// the atomic types in the migration slice.
pub fn strings_of_value(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::intern::InternedStr>, EvalError> {
    // Factor-classed input coerces through level labels exactly as GNU's
    // character coercion — the codes index the levels attribute.
    if is_factor(heap, interner, value)
        && let Some(levels_id) = get_attrib(heap, interner, value, "levels")
    {
        if let (Some(RObject::Integer(codes)), Some(RObject::String(levels))) =
            (heap.object(value), heap.object(levels_id))
            && levels
                .iter()
                .all(|&level| interner.string_bytes(level).is_ascii())
        {
            let missing = interner.intern_string("NA");
            return Ok(codes
                .iter()
                .map(|&code| {
                    usize::try_from(code)
                        .ok()
                        .and_then(|code| code.checked_sub(1))
                        .and_then(|index| levels.get(index))
                        .copied()
                        .unwrap_or(missing)
                })
                .collect());
        }
        let levels = string_vec(heap, interner, levels_id);
        if let Some(RObject::Integer(codes)) = heap.object(value) {
            return Ok(codes
                .iter()
                .map(|&code| {
                    if code == r_core::object::NA_INTEGER
                        || code < 1
                        || code as usize > levels.len()
                    {
                        interner.intern_string("NA")
                    } else {
                        interner.intern_string(&levels[(code - 1) as usize])
                    }
                })
                .collect());
        }
    }
    let operand = read_operand(heap, value)?;
    match operand.as_deref() {
        Some(RObject::String(values)) => Ok(values.clone()),
        Some(RObject::Nil) | None => Ok(Vec::new()),
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let logical = matches!(operand.as_deref(), Some(RObject::Logical(_)));
            Ok(values
                .iter()
                .map(|v| {
                    let text = if *v == r_core::object::NA_INTEGER {
                        "NA".to_string()
                    } else if logical {
                        if *v != 0 {
                            "TRUE".to_string()
                        } else {
                            "FALSE".to_string()
                        }
                        .to_string()
                    } else {
                        v.to_string()
                    };
                    interner.intern_string(&text)
                })
                .collect())
        }
        Some(RObject::Real(values)) => Ok(values
            .iter()
            .map(|v| interner.intern_string(&r_core::print::format_real_scalar_d(*v, 15)))
            .collect()),
        Some(RObject::Complex(values)) => Ok(values
            .iter()
            .map(|&z| interner.intern_string(&r_core::print::format_complex_scalar_d(z, 15)))
            .collect()),
        Some(RObject::Raw(values)) => Ok(values
            .iter()
            .map(|v| interner.intern_string(&format!("{v:02x}")))
            .collect()),
        // GNU's paste coercion exactly — list elements convert through
        // the same lattice one by one exactly as as.character arranges.
        Some(RObject::List(items)) => {
            let mut gathered = Vec::new();
            for item in items.clone() {
                let entries = strings_of_value(heap, interner, item)?;
                gathered.extend(entries.iter());
            }
            Ok(gathered)
        }
        _ => Err(EvalError::TypeError("cannot coerce to character")),
    }
}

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
        && let [column] = columns.as_slice()
        && column
            .iter()
            .all(|&item| interner.string_bytes(item).is_ascii())
    {
        // A single ASCII column has no separators or encoding conversions.
        // Missing values have already been rendered as "NA".
        return Ok(heap.alloc(RObject::String(columns.pop().unwrap())));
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
pub(super) fn visit_ascii_as_utf8(bytes: &[u8], mut emit: impl FnMut(&[u8]) -> bool) {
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

/// `nchar(x)` — character counts per element, integer output exactly GNU.
pub fn nchar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal contract exactly — nchar(x, type, allowNA, keepNA)
    // positional. The closure supplies the defaults; the internal arm owns
    // type resolution, scalar validation, and the keepNA lattice. nchar is
    // an internal generic exactly as GNU's .internalGenerics table arranges.
    if let Some(result) = try_method_dispatch(heap, interner, "nchar", args, caller_env)? {
        return Ok(result);
    }
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    if is_factor(heap, interner, operands[0]) {
        return Err(EvalError::TypeError("'nchar()' requires a character vector").into());
    }
    let type_len = match heap.object(operands[1]) {
        Some(RObject::String(vals)) => vals.len(),
        _ => 0,
    };
    if type_len != 1 {
        return Err(EvalError::TypeError("invalid 'type' argument").into());
    }
    let raw_type =
        string_operand(heap, interner, operands[1]).unwrap_or_else(|| "chars".to_string());
    // GNU's partial matching exactly — unique non-empty prefixes of the
    // three arrangements resolve, anything else the invalid-type error.
    let type_name = match raw_type.as_str() {
        t if !t.is_empty() && "chars".starts_with(t) => "chars",
        t if !t.is_empty() && "bytes".starts_with(t) => "bytes",
        t if !t.is_empty() && "width".starts_with(t) => "width",
        _ => return Err(EvalError::TypeError("invalid 'type' argument").into()),
    }
    .to_string();
    let allow_na = logical_or_na(heap, operands[2]).unwrap_or(false);
    let keep_raw = logical_or_na(heap, operands[3]);
    // GNU's default NA means TRUE for chars/bytes and FALSE for width;
    // explicit TRUE always preserves the missing count as NA, explicit
    // FALSE counts the two printed letters. NULL follows the type default.
    let keep_na = keep_raw.unwrap_or(type_name != "width");
    let mut strings = strings_of_value(heap, interner, operands[0]).map_err(RSignal::from)?;
    // GNU's missing lattice exactly — NA elements of any input type
    // coercing to the missing sentinel exactly as as.character arranges,
    // never the two letters exactly as the nchar arrangement requires.
    let na_positions: Vec<bool> = match heap.object(operands[0]) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| v == r_core::object::NA_INTEGER)
            .collect(),
        Some(RObject::Real(vals)) => vals.iter().map(|v| v.is_nan()).collect(),
        _ => Vec::new(),
    };
    if !na_positions.is_empty() {
        let sentinel = interner.intern_string("\0NA");
        for (i, is_na) in na_positions.iter().enumerate() {
            if *is_na && i < strings.len() {
                strings[i] = sentinel;
            }
        }
    }
    // GNU's bytes barrier errors exactly — scanning first since the
    // count closure cannot propagate, the message naming the count or
    // width arrangement with the one-based element index.
    if type_name != "bytes" && !allow_na {
        for (ei, s) in strings.iter().enumerate() {
            if interner.string_text(*s) == "\0NA" {
                continue;
            }
            let is_bytes = matches!(interner.enc_mark(*s), r_core::intern::EncMark::Bytes);
            if is_bytes {
                let what = if type_name == "width" {
                    "width is not computable"
                } else {
                    "number of characters is not computable"
                };
                return Err(EvalError::Condition(format!(
                    "{} in \"bytes\" encoding, element {}",
                    what,
                    ei + 1
                ))
                .into());
            }
            // GNU's invalid-multibyte barrier exactly — unmarked native
            // strings whose bytes are not valid UTF-8 cannot count
            // characters or width, allowNA answering NA instead. Latin1
            // marks are always countable — every byte is one character
            // exactly as GNU's latin1 lattice arranges.
            if !interner.string_is_valid_utf8(*s)
                && interner.enc_mark(*s) != r_core::intern::EncMark::Latin1
            {
                return Err(EvalError::Condition(format!(
                    "invalid multibyte string, element {}",
                    ei + 1
                ))
                .into());
            }
        }
    }
    let counts: Vec<i32> = strings
        .iter()
        .map(|s| {
            let text = interner.string_text(*s);
            // GNU: nchar of NA is NA in the character counts exactly as
            // the sentinel marks it, width answering the printed width
            // of the two letters exactly as GNU's width arrangement.
            if text == "\0NA" {
                return if keep_na {
                    r_core::object::NA_INTEGER
                } else {
                    2
                };
            }
            // GNU's bytes barrier exactly — bytes-encoded elements cannot
            // count characters or width, NA answering when allowNA
            // permits.
            let is_bytes = matches!(interner.enc_mark(*s), r_core::intern::EncMark::Bytes);
            if is_bytes && type_name != "bytes" {
                if allow_na {
                    return r_core::object::NA_INTEGER;
                }
                // GNU's bytes barrier errors exactly — the message naming
                // the count or width arrangement with the element index.
                return r_core::object::NA_INTEGER;
            }
            if type_name != "bytes"
                && !interner.string_is_valid_utf8(*s)
                && interner.enc_mark(*s) != r_core::intern::EncMark::Latin1
            {
                // allowNA reaching here exactly as GNU — the barrier
                // already errored otherwise.
                return r_core::object::NA_INTEGER;
            }
            // GNU's latin1 lattice exactly — every byte one character of
            // width one, raw 0xFF reading y-diaeresis exactly as the
            // latin1 codepage arranges.
            if type_name != "bytes" && interner.enc_mark(*s) == r_core::intern::EncMark::Latin1 {
                return interner.string_bytes(*s).len() as i32;
            }
            match type_name.as_str() {
                "bytes" => interner.string_bytes(*s).len() as i32,
                "width" => text_columns(text, heap.io.native_encoding) as i32,
                _ => text.chars().count() as i32,
            }
        })
        .collect();
    let mut result = heap.alloc(RObject::Integer(counts));
    // GNU's attribute propagation exactly — names, dimensions and
    // dimnames ride the integer result untouched.
    for attr_name in ["dim", "dimnames", "names"] {
        if let Some(av) = get_attrib(heap, interner, operands[0], attr_name) {
            result =
                copy_with_attrib(heap, interner, result, attr_name, av).map_err(RSignal::from)?;
        }
    }
    Ok(result)
}

pub fn substr_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let x = operands[0];
    if !matches!(heap.object(x), Some(RObject::String(_))) {
        return Err(EvalError::Condition(
            "replacing substrings in a non-character object".to_string(),
        )
        .into());
    }
    if !matches!(heap.object(operands[3]), Some(RObject::String(_)))
        || vector_length(heap, operands[3]).unwrap_or(0) == 0
    {
        return Err(EvalError::Condition("invalid value".to_string()).into());
    }
    let starts = numerics_of(heap, operands[1]).map_err(RSignal::from)?;
    let stops = if operands[2] != ValueId::NIL {
        numerics_of(heap, operands[2]).map_err(RSignal::from)?
    } else {
        vec![i32::MAX as f64]
    };
    if starts.is_empty() || stops.is_empty() {
        return Err(EvalError::Condition("invalid substring arguments".to_string()).into());
    }
    let texts = string_vec(heap, interner, x);
    let values = string_vec(heap, interner, operands[3]);
    let target_ids: Vec<r_core::intern::InternedStr> = match heap.object(x) {
        Some(RObject::String(ids)) => ids.clone(),
        _ => Vec::new(),
    };
    let value_ids: Vec<r_core::intern::InternedStr> = match heap.object(operands[3]) {
        Some(RObject::String(ids)) => ids.clone(),
        _ => Vec::new(),
    };
    let na_str = interner.intern_string("\0NA");
    let mut out = Vec::with_capacity(texts.len());
    for (i, text) in texts.iter().enumerate() {
        let start = starts[i % starts.len()];
        let stop = stops[i % stops.len()];
        let value = values[i % values.len()].clone();
        if text == "\0NA" || value == "\0NA" || start.is_nan() || stop.is_nan() {
            out.push(na_str);
            continue;
        }
        let target_id = target_ids.get(i).copied();
        let value_id = value_ids.get(i % values.len()).copied();
        let target_bytes = target_id
            .map(|id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
            .unwrap_or(false);
        let replacement_bytes = value_id
            .map(|id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
            .unwrap_or(false);
        let replacement_nonascii = value_id
            .map(|id| interner.string_bytes(id).iter().any(|b| *b >= 128))
            .unwrap_or_else(|| !value.is_ascii());
        // GNU's translation lattice exactly: a bytes-encoded target cannot
        // accept a non-ASCII native string, and a native target cannot
        // accept non-ASCII bytes-encoded text. ASCII payloads are
        // representable in both coordinate systems and pass through.
        if (target_bytes && !replacement_bytes && replacement_nonascii)
            || (!target_bytes && replacement_bytes && replacement_nonascii)
        {
            return Err(EvalError::Condition(
                "translating strings with \"bytes\" encoding is not allowed".to_string(),
            )
            .into());
        }
        if target_bytes {
            // Byte positions are selected by the target string's encoding,
            // never by the replacement's. Replacement bytes overwrite the
            // target slice directly without changing its length.
            let mut bytes = target_id
                .map(|id| interner.string_bytes(id).to_vec())
                .unwrap_or_else(|| text.as_bytes().to_vec());
            let vbytes: Vec<u8> = value_id
                .map(|id| interner.string_bytes(id).to_vec())
                .unwrap_or_else(|| value.as_bytes().to_vec());
            let lo = (start as isize).max(1) as usize;
            if lo <= bytes.len() {
                let width = (stop as isize - lo as isize + 1).max(0) as usize;
                let nrepl = width.min(vbytes.len());
                for j in 0..nrepl.min(bytes.len() - lo + 1) {
                    bytes[lo - 1 + j] = vbytes[j];
                }
            }
            out.push(interner.intern_bytes_marked(&bytes, r_core::intern::EncMark::Bytes));
            continue;
        }
        let mut chars: Vec<char> = text.chars().collect();
        let vchars: Vec<char> = value.chars().collect();
        let lo = (start as isize).max(1) as usize;
        if lo <= chars.len() {
            let width = (stop as isize - lo as isize + 1).max(0) as usize;
            let nrepl = width.min(vchars.len());
            for j in 0..nrepl.min(chars.len() - lo + 1) {
                chars[lo - 1 + j] = vchars[j];
            }
        }
        out.push(interner.intern_string(&chars.into_iter().collect::<String>()));
    }
    let mut result = heap.alloc(RObject::String(out));
    // GNU's shallow attribute copy — names and other attributes ride the
    // replacement result exactly as the extraction primitive arranges.
    let source_chain = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    let mut entries = Vec::new();
    let mut cursor = source_chain;
    for _ in 0..10_000 {
        if cursor == ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    for (name, value) in entries {
        result = copy_with_attrib(heap, interner, result, &name, value).map_err(RSignal::from)?;
    }
    Ok(result)
}

/// GNU's asBool2 scalar coercion exactly as the internal arguments use it:
/// logical, integer, real, complex, raw, and GNU's spelled logical strings
/// answer their truth value; every missing, NA, NaN, zero-length, or
/// otherwise invalid input is the boolean-coercion error, while length
/// greater than one carries the coercion-to-scalar error verbatim.
pub(super) fn gnu_boolean_scalar(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<bool, EvalError> {
    let len = vector_length(heap, value).unwrap_or(0);
    if len > 1 {
        return Err(EvalError::Condition(format!(
            "'length = {len}' in coercion to 'logical(1)'"
        )));
    }
    let invalid = || EvalError::Condition("NA in coercion to boolean".to_string());
    if len != 1 {
        return Err(invalid());
    }
    match heap.object(value) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            let v = vals[0];
            if v == r_core::object::NA_INTEGER {
                Err(invalid())
            } else {
                Ok(v != 0)
            }
        }
        Some(RObject::Real(vals)) => {
            let v = vals[0];
            if v.is_nan() {
                Err(invalid())
            } else {
                Ok(v != 0.0)
            }
        }
        Some(RObject::Complex(vals)) => {
            let z = vals[0];
            if z.r.is_nan() || z.i.is_nan() {
                Err(invalid())
            } else {
                Ok(z.r != 0.0 || z.i != 0.0)
            }
        }
        Some(RObject::Raw(vals)) => Ok(vals[0] != 0),
        Some(RObject::String(vals)) => {
            let text = interner.string_text(vals[0]);
            if text == "\0NA" {
                return Err(invalid());
            }
            match text.to_ascii_lowercase().as_str() {
                "true" | "t" => Ok(true),
                "false" | "f" => Ok(false),
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}

/// NA-aware string coercion for the transform family: logical and integer
/// NA positions coerce to the missing sentinel exactly as GNU's character
/// coercion — not the two-letter text — while genuine strings pass through.
pub fn transform_strings(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::intern::InternedStr>, EvalError> {
    match heap.object(value) {
        Some(RObject::Logical(vals)) => Ok(vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else if *v != 0 {
                    interner.intern_string("TRUE")
                } else {
                    interner.intern_string("FALSE")
                }
            })
            .collect()),
        Some(RObject::Integer(vals)) => Ok(vals
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&v.to_string())
                }
            })
            .collect()),
        Some(RObject::Nil) | None => Ok(Vec::new()),
        _ => strings_of_value(heap, interner, value),
    }
}

// A handler can see at most warning.length - 1 bytes. Keep the overflow
// byte so the existing condition formatter still knows when to back up
// over an incomplete final scalar. Avoid copying an unbounded input.
pub(super) fn casing_message(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    let parts: [&[u8]; 3] = [b"invalid input '", input, b"' in 'utf8towcs'"];
    let size = parts
        .iter()
        .fold(0usize, |n, part| n.saturating_add(part.len()))
        .min(8170);
    heap.check_allocation(size, 1)?;
    let mut message = Vec::new();
    message
        .try_reserve_exact(size)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for part in parts {
        message.extend_from_slice(&part[..part.len().min(size - message.len())]);
    }
    Ok(message)
}

/// toupper/tolower — GNU's simple Unicode case transform. The public
/// closure owns as.character coercion; the internal entry point requires
/// an already-character vector. UTF-8 and latin1 elements translate into
/// Unicode, map one-to-one through GNU's Ri18n tables, and answer UTF-8;
/// bytes-marked elements are a hard translation barrier exactly as GNU.
pub fn case_transform_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::EncMark;
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let input = operands[0];
    let vals = match heap.object(input) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => return Err(EvalError::Condition("non-character argument".to_string()).into()),
    };
    let upper = op == TOUPPER;
    let mut out = Vec::with_capacity(vals.len());
    for id in vals {
        if interner.enc_mark(id) == EncMark::Bytes {
            return Err(EvalError::Condition(
                "translating strings with \"bytes\" encoding is not allowed".to_string(),
            )
            .into());
        }
        if interner.string_bytes(id) == b"\0NA" {
            out.push(id);
            continue;
        }
        let text = if interner.enc_mark(id) == EncMark::Latin1 {
            interner.utf8_text(id).into_owned()
        } else {
            let bytes = interner.string_bytes(id);
            match std::str::from_utf8(bytes) {
                Ok(valid) => valid.to_owned(),
                Err(_) => {
                    // utf8towcs formats the offending input with `%s` —
                    // the bytes ride the condition verbatim, including the
                    // invalid sequence itself.
                    return Err(EvalError::ByteCondition(casing_message(heap, bytes)?).into());
                }
            }
        };
        let transformed = r_core::unicode_case::simple_case_text(&text, upper);
        out.push(interner.intern_string(&transformed));
    }
    let value = heap.alloc(RObject::String(out));
    copy_shallow_attributes(heap, input, value);
    Ok(value)
}

/// chartr(old, new, x) — character-by-character translation exactly as
/// GNU: each old character maps to its positional new partner.
/// GNU's tr_build_spec: `a-z` ranges expand, a leading or trailing `-` is
/// literal, and a decreasing range is an error.
fn chartr_spec(text: &str) -> Result<Vec<char>, RSignal> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if i + 2 < chars.len() && chars[i + 1] == '-' {
            let (lo, hi) = (chars[i], chars[i + 2]);
            if lo > hi {
                return Err(EvalError::Condition(format!(
                    "decreasing range specification ('{lo}-{hi}')"
                ))
                .into());
            }
            out.extend((lo as u32..=hi as u32).filter_map(char::from_u32));
            i += 3;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    Ok(out)
}

pub fn chartr_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 3, &roots)?;
    let mut spec = |value, label| -> Result<_, RSignal> {
        let Some(RObject::String(values)) = heap.object(value) else {
            return Err(EvalError::Condition(format!("invalid '{label}' argument")).into());
        };
        let Some(&id) = values
            .first()
            .filter(|&&id| interner.string_bytes(id) != b"\0NA")
        else {
            return Err(EvalError::Condition(format!("invalid '{label}' argument")).into());
        };
        if values.len() > 1 {
            signal_warning(
                heap,
                interner,
                &format!(
                    "argument '{label}' has length > 1 and only the first element will be used"
                ),
                caller_env,
            )?;
        }
        Ok(id)
    };
    let old = spec(operands[0], "old")?;
    let new = spec(operands[1], "new")?;
    let old_chars = chartr_spec(&interner.utf8_text(old))?;
    let new_chars = chartr_spec(&interner.utf8_text(new))?;
    if old_chars.len() > new_chars.len() {
        return Err(EvalError::Condition("'old' is longer than 'new'".to_string()).into());
    }
    // GNU fills its translation table in spec order, so a repeated `old`
    // character maps to its last partner.
    let mut table: std::collections::HashMap<char, char> = std::collections::HashMap::new();
    for (o, n) in old_chars.iter().zip(&new_chars) {
        table.insert(*o, *n);
    }
    let vals = transform_strings(heap, interner, operands[2]).map_err(RSignal::from)?;
    let out: Vec<_> = vals
        .iter()
        .map(|v| {
            let bytes = interner.string_bytes(*v);
            if bytes == b"\0NA" {
                return *v;
            }
            // A latin1-marked input translates its decoded characters and
            // answers UTF-8, exactly as GNU's chartr translates through
            // the UTF-8 lane in a UTF-8 session.
            if interner.enc_mark(*v) == r_core::intern::EncMark::Latin1 {
                let text: String = bytes
                    .iter()
                    .map(|&b| {
                        let c = b as char;
                        table.get(&c).copied().unwrap_or(c)
                    })
                    .collect();
                return interner.intern_string_marked(&text, r_core::intern::EncMark::Utf8);
            }
            let mark = interner.enc_mark(*v);
            let text = interner.string_text(*v).to_string();
            let translated: String = text
                .chars()
                .map(|c| table.get(&c).copied().unwrap_or(c))
                .collect();
            if mark == r_core::intern::EncMark::Utf8 {
                interner.intern_string_marked(&translated, mark)
            } else {
                interner.intern_string(&translated)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// trimws — whitespace stripping at both margins, NA propagating.
pub fn trimws_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let vals = transform_strings(heap, interner, operands[0]).map_err(RSignal::from)?;
    let out: Vec<_> = vals
        .iter()
        .map(|v| {
            let text = interner.string_text(*v).to_string();
            if text == "\0NA" {
                interner.intern_string("\0NA")
            } else {
                interner.intern_string(text.trim())
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// Decode one strictly valid UTF-8 scalar at `pos`. Invalid bytes answer
/// None so strwrap's invalid-input lane can spell GNU's `<xx>` byte
/// substitution instead of losing the offending byte to U+FFFD.
fn strwrap_decode_utf8(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    let b0 = *bytes.get(pos)?;
    if b0 < 0x80 {
        return Some((b0 as u32, 1));
    }
    let (len, min, mut acc) = if (0xC2..0xE0).contains(&b0) {
        (2usize, 0x80u32, (b0 & 0x1F) as u32)
    } else if (0xE0..0xF0).contains(&b0) {
        (3, 0x800, (b0 & 0x0F) as u32)
    } else if (0xF0..0xF5).contains(&b0) {
        (4, 0x10000, (b0 & 0x07) as u32)
    } else {
        return None;
    };
    for i in 1..len {
        let cont = *bytes.get(pos + i)?;
        if (cont & 0xC0) != 0x80 {
            return None;
        }
        acc = (acc << 6) | ((cont & 0x3F) as u32);
    }
    if acc < min || (0xD800..0xE000).contains(&acc) || acc > 0x10FFFF {
        return None;
    }
    Some((acc, len))
}

/// GNU's `iconv(..., sub = "byte")` rendering for invalid UTF-8 input:
/// valid sequences pass through unchanged while every invalid input byte
/// appears as lowercase hexadecimal in angle brackets.
pub(super) fn utf8_byte_substitute(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while pos < bytes.len() {
        if let Some((scalar, width)) = strwrap_decode_utf8(bytes, pos)
            && let Some(ch) = char::from_u32(scalar)
        {
            out.push(ch);
            pos += width;
            continue;
        }
        out.push_str(&format!("<{:02x}>", bytes[pos]));
        pos += 1;
    }
    out
}

/// The UTF-8 text strwrap tokenizes exactly as GNU's enc2utf8 plus
/// byte-substitution lane arranges. Latin1 marks decode through the shared
/// CHARSXP translation; invalid native input renders its bytes explicitly.
fn strwrap_input_text(interner: &SymbolInterner, id: r_core::intern::InternedStr) -> String {
    if interner.enc_mark(id) == r_core::intern::EncMark::Latin1 {
        return interner.utf8_text(id).into_owned();
    }
    if interner.string_is_valid_utf8(id) {
        interner.string_text(id).to_string()
    } else {
        utf8_byte_substitute(interner.string_bytes(id))
    }
}

/// Split into paragraphs on GNU strwrap's `\n[ \t\n]*\n` blank-line
/// separator. The greedy character class consumes a contiguous blank run
/// and backtracks to its final newline exactly as the PCRE pattern does.
fn strwrap_split_paragraphs(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let mut piece_start = 0usize;
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] != b'\n' {
            pos += 1;
            continue;
        }
        let run_start = pos;
        let mut scan = pos;
        let mut newline_count = 0usize;
        let mut last_newline = None;
        while scan < bytes.len() && matches!(bytes[scan], b' ' | b'\t' | b'\n') {
            if bytes[scan] == b'\n' {
                newline_count += 1;
                last_newline = Some(scan);
            }
            scan += 1;
        }
        if newline_count >= 2
            && let Some(end_newline) = last_newline
        {
            pieces.push(text[piece_start..run_start].to_string());
            piece_start = end_newline + 1;
            pos = end_newline + 1;
        } else {
            pos = scan.max(run_start + 1);
        }
    }
    if piece_start < text.len() {
        pieces.push(text[piece_start..].to_string());
    }
    pieces
}

/// Split one paragraph on the single-byte `[ \t\n]` delimiter exactly as
/// GNU strsplit's Perl lattice arranges: leading and interior empty fields
/// are significant, trailing empty fields and the empty input drop away.
fn strwrap_split_words(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut pieces = Vec::new();
    let mut start = 0usize;
    for (index, ch) in text.char_indices() {
        if matches!(ch, ' ' | '\t' | '\n') {
            pieces.push(text[start..index].to_string());
            start = index + ch.len_utf8();
        }
    }
    pieces.push(text[start..].to_string());
    while pieces.last().is_some_and(String::is_empty) {
        pieces.pop();
    }
    pieces
}

/// The sentence-closing probe behind GNU strwrap's extra-whitespace rule:
/// `.`, `?`, or `!` at the end, with one optional closing parenthesis or
/// quote. Empty words immediately after those tokens survive removal and
/// therefore preserve the double space when the paragraph is rejoined.
fn strwrap_sentence_end(word: &str) -> bool {
    let mut chars: Vec<char> = word.chars().collect();
    if matches!(chars.last(), Some(')' | '"' | '\'')) {
        chars.pop();
    }
    matches!(chars.last(), Some('.' | '?' | '!'))
}

/// GNU counts native ASCII one byte per column in single-byte
/// locales, including control bytes such as print.htest's tab prefix.
/// In UTF-8 those controls occupy zero display columns.
fn text_columns(text: &str, native: r_core::locale::NativeEncoding) -> usize {
    if native != r_core::locale::NativeEncoding::Utf8 && text.is_ascii() {
        text.len()
    } else {
        r_core::unicode_width::display_width(text)
    }
}

/// Wrap the filtered words of one paragraph through GNU strwrap's block
/// index recursion. `initial` and `indent` apply only to the first output
/// line; `prefix` and `exdent` apply to continuation lines.
fn strwrap_wrap_words(
    native: r_core::locale::NativeEncoding,
    words: &[String],
    width: f64,
    indent: usize,
    exdent: usize,
    initial: &str,
    prefix: &str,
) -> Vec<String> {
    let mut nc: Vec<f64> = words
        .iter()
        .map(|word| text_columns(word, native) as f64)
        .collect();
    let mut filtered = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let preserve_after_sentence = index > 0 && strwrap_sentence_end(&words[index - 1]);
        if nc[index] == 0.0 && !preserve_after_sentence {
            continue;
        }
        filtered.push((word.clone(), nc[index]));
    }
    if filtered.is_empty() {
        return Vec::new();
    }
    let words: Vec<String> = filtered.iter().map(|(word, _)| word.clone()).collect();
    nc = filtered.iter().map(|(_, width)| *width).collect();

    let mut lens: Vec<f64> = Vec::with_capacity(nc.len());
    let mut cumulative = 0.0;
    for width in &nc {
        cumulative += width + 1.0;
        lens.push(cumulative);
    }

    let mut current_index = 0usize; // Count consumed; also GNU's 1-based currentIndex.
    let mut lower_block_index = vec![0usize];
    let mut upper_block_index = Vec::new();
    let mut first = true;
    let mut max_length = width - text_columns(initial, native) as f64 - indent as f64;

    while !lens.is_empty() {
        let fitting = lens.iter().take_while(|len| **len <= max_length).count();
        let mut k = fitting.max(1);
        if first {
            first = false;
            max_length = width - text_columns(prefix, native) as f64 - exdent as f64;
        }
        current_index += k;
        let current_zero = current_index - 1;
        if nc[current_zero] == 0.0 {
            upper_block_index.push(current_zero.saturating_sub(1));
        } else {
            upper_block_index.push(current_zero);
        }
        if lens.len() > k {
            if current_index < nc.len() && nc[current_index] == 0.0 {
                current_index += 1;
                k += 1;
            }
            lower_block_index.push(current_index);
        }
        if lens.len() > k {
            let consumed = lens[k - 1];
            lens = lens[k..].iter().map(|len| len - consumed).collect();
        } else {
            lens.clear();
        }
    }

    let indent_string = " ".repeat(indent);
    let exdent_string = " ".repeat(exdent);
    let mut out = Vec::with_capacity(upper_block_index.len());
    for block in 0..upper_block_index.len() {
        let mut line = String::new();
        if block == 0 {
            line.push_str(initial);
            line.push_str(&indent_string);
        } else {
            line.push_str(prefix);
            line.push_str(&exdent_string);
        }
        let lower = lower_block_index[block];
        let upper = upper_block_index[block];
        if lower <= upper && upper < words.len() {
            line.push_str(&words[lower..=upper].join(" "));
        }
        out.push(line);
    }
    out
}

/// Encode one wrapped latin1 element back to its original byte encoding.
/// The CP1252 supplement reverses the shared decode table; content that
/// cannot have come from latin1 uses GNU-style byte markup as a conservative
/// fallback rather than silently changing character identity.
fn strwrap_encode_latin1(text: &str) -> Vec<u8> {
    fn cp1252_inverse(ch: char) -> Option<u8> {
        Some(match ch {
            '€' => 0x80,
            '‚' => 0x82,
            'ƒ' => 0x83,
            '„' => 0x84,
            '…' => 0x85,
            '†' => 0x86,
            '‡' => 0x87,
            'ˆ' => 0x88,
            '‰' => 0x89,
            'Š' => 0x8a,
            '‹' => 0x8b,
            'Œ' => 0x8c,
            'Ž' => 0x8e,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            '˜' => 0x98,
            '™' => 0x99,
            'š' => 0x9a,
            '›' => 0x9b,
            'œ' => 0x9c,
            'ž' => 0x9e,
            'Ÿ' => 0x9f,
            _ => return None,
        })
    }
    let mut out = Vec::new();
    for ch in text.chars() {
        let scalar = ch as u32;
        if scalar <= 0xff {
            out.push(scalar as u8);
        } else if let Some(byte) = cp1252_inverse(ch) {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("<U+{scalar:04X}>").as_bytes());
        }
    }
    out
}

/// strwrap(x, width, indent, exdent, prefix, simplify, initial) — GNU's
/// paragraph tokenization, sentence-space preservation, cumulative-width
/// block recursion, initial/prefix distinction, and simplify lattice. The
/// implementation lives in the primitive layer because rport's bootstrap
/// exposes strwrap as a primitive, but the line-breaking recurrence follows
/// src/library/base/R/strwrap.R statement-for-statement.
pub fn strwrap_primitive(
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
            "x", "width", "indent", "exdent", "prefix", "simplify", "initial",
        ],
    )?;
    let x = bound[0]
        .ok_or(EvalError::TypeError(
            "argument \"x\" is missing, with no default",
        ))
        .map_err(RSignal::from)?;

    let default_width = lookup_option(heap, interner, "width")
        .and_then(|value| first_real(heap, value).ok())
        .unwrap_or(80.0)
        * 0.9;
    let width = match bound[1] {
        Some(value) => first_real(heap, value).map_err(RSignal::from)?,
        None => default_width,
    };
    if width.is_nan() {
        return Err(
            EvalError::Condition("missing value where TRUE/FALSE needed".to_string()).into(),
        );
    }
    let numeric_indent = |value: Option<ValueId>| -> Result<usize, RSignal> {
        let raw = match value {
            Some(value) => first_real(heap, value).map_err(RSignal::from)?,
            None => 0.0,
        };
        if raw < 0.0 || raw.is_nan() {
            return Err(EvalError::Condition("invalid 'times' value".to_string()).into());
        }
        Ok(raw as usize)
    };
    let indent = numeric_indent(bound[2])?;
    let exdent = numeric_indent(bound[3])?;

    let mut character_scalar = |value: Option<ValueId>, default: &str| -> Result<String, RSignal> {
        let Some(value) = value else {
            return Ok(default.to_string());
        };
        let vals = strings_of_value(heap, interner, value).map_err(RSignal::from)?;
        let Some(first) = vals.first() else {
            return Ok(String::new());
        };
        let text = strwrap_input_text(interner, *first);
        Ok(if text == "\0NA" {
            "NA".to_string()
        } else {
            text
        })
    };
    let prefix = character_scalar(bound[4], "")?;
    let initial = character_scalar(bound[6], &prefix)?;

    let simplify = match bound[5] {
        Some(value) => match heap.object(value) {
            Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
                let first = vals.first().copied().unwrap_or(r_core::object::NA_INTEGER);
                if first == r_core::object::NA_INTEGER {
                    return Err(EvalError::Condition(
                        "missing value where TRUE/FALSE needed".to_string(),
                    )
                    .into());
                }
                first != 0
            }
            Some(RObject::Real(vals)) => {
                let first = vals.first().copied().unwrap_or(f64::NAN);
                if first.is_nan() {
                    return Err(EvalError::Condition(
                        "missing value where TRUE/FALSE needed".to_string(),
                    )
                    .into());
                }
                first != 0.0
            }
            _ => true,
        },
        None => true,
    };

    let vals = strings_of_value(heap, interner, x).map_err(RSignal::from)?;
    let mut elements: Vec<Vec<String>> = Vec::with_capacity(vals.len());
    let mut latin1_elements = Vec::with_capacity(vals.len());
    let mut initial_for_stream = initial;
    for id in &vals {
        let original_latin1 = interner.enc_mark(*id) == r_core::intern::EncMark::Latin1;
        latin1_elements.push(original_latin1);
        let raw_text = strwrap_input_text(interner, *id);
        let text = if raw_text == "\0NA" {
            "NA".to_string()
        } else {
            raw_text
        };
        let paragraphs = strwrap_split_paragraphs(&text);
        let mut yi: Vec<String> = Vec::new();
        for paragraph in &paragraphs {
            let words = strwrap_split_words(paragraph);
            if words.is_empty() {
                yi.push(String::new());
                yi.push(initial_for_stream.clone());
                continue;
            }
            let lines = strwrap_wrap_words(
                heap.io.native_encoding,
                &words,
                width,
                indent,
                exdent,
                &initial_for_stream,
                &prefix,
            );
            if lines.is_empty() {
                yi.push(String::new());
                yi.push(initial_for_stream.clone());
            } else {
                yi.extend(lines);
                yi.push(prefix.clone());
            }
            initial_for_stream = prefix.clone();
        }
        let element = if yi.is_empty() {
            vec![String::new()]
        } else {
            yi.pop();
            yi
        };
        elements.push(element);
    }

    let intern_element =
        |heap: &mut Heap, interner: &mut SymbolInterner, lines: &[String], latin1: bool| {
            let ids: Vec<r_core::intern::InternedStr> = lines
                .iter()
                .map(|line| {
                    if latin1 {
                        interner.intern_bytes_marked(
                            &strwrap_encode_latin1(line),
                            r_core::intern::EncMark::Latin1,
                        )
                    } else {
                        interner.intern_string(line)
                    }
                })
                .collect();
            heap.alloc(RObject::String(ids))
        };

    if simplify {
        let mut out = Vec::new();
        for (index, element) in elements.iter().enumerate() {
            for line in element {
                if latin1_elements[index] {
                    out.push(interner.intern_bytes_marked(
                        &strwrap_encode_latin1(line),
                        r_core::intern::EncMark::Latin1,
                    ));
                } else {
                    out.push(interner.intern_string(line));
                }
            }
        }
        return Ok(heap.alloc(RObject::String(out)));
    }

    let items: Vec<ValueId> = elements
        .iter()
        .enumerate()
        .map(|(index, element)| intern_element(heap, interner, element, latin1_elements[index]))
        .collect();
    Ok(heap.alloc(RObject::List(items)))
}

/// startsWith/endsWith — vectorized prefix and suffix probes.
pub fn startsendswith_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let (Some(RObject::String(xs)), Some(RObject::String(affixes))) =
        (heap.object(operands[0]), heap.object(operands[1]))
    else {
        return Err(EvalError::TypeError("non-character object(s)").into());
    };
    if xs.is_empty() || affixes.is_empty() {
        return Ok(heap.alloc(RObject::Logical(Vec::new())));
    }
    if xs
        .iter()
        .chain(affixes)
        .any(|&id| interner.enc_mark(id) == r_core::intern::EncMark::Bytes)
    {
        return Err(EvalError::TypeError(
            "translating strings with \"bytes\" encoding is not allowed",
        )
        .into());
    }
    // Neither side has priority. Recycle both, translating Latin-1
    // before comparing against an equivalent UTF-8 prefix or suffix.
    let len = xs.len().max(affixes.len());
    heap.check_allocation(len, size_of::<i32>())?;
    let out = (0..len)
        .map(|i| {
            let text = interner.utf8_text(xs[i % xs.len()]);
            let affix = interner.utf8_text(affixes[i % affixes.len()]);
            if text == "\0NA" || affix == "\0NA" {
                return r_core::object::NA_INTEGER;
            }
            i32::from(if op == STARTSWITH {
                text.starts_with(affix.as_ref())
            } else {
                text.ends_with(affix.as_ref())
            })
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

/// rawToChar — raw bytes reinterpreted as character strings exactly as
/// GNU's lattice: the single form strips trailing NULs, byte content
/// otherwise verbatim.
pub fn rawtochar_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    let bytes = match heap.object(x) {
        Some(RObject::Raw(b)) => b.clone(),
        _ => {
            return Err(
                EvalError::Condition("argument 'x' must be a raw vector".to_string()).into(),
            );
        }
    };
    let multiple_value = operands[1];
    let multiple_len = vector_length(heap, multiple_value).unwrap_or(0);
    let multiple = match heap.object(multiple_value) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) if multiple_len == 1 => {
            if vals[0] == r_core::object::NA_INTEGER {
                None
            } else {
                Some(vals[0] != 0)
            }
        }
        Some(RObject::Real(vals)) if multiple_len == 1 => {
            if vals[0].is_nan() {
                None
            } else {
                Some(vals[0] != 0.0)
            }
        }
        _ => None,
    };
    let Some(multiple) = multiple else {
        return Err(
            EvalError::Condition("argument 'multiple' must be TRUE or FALSE".to_string()).into(),
        );
    };
    if multiple {
        // GNU's multiple lattice exactly — each nonzero byte one string,
        // zero bytes mapping to the empty string.
        // GNU's unknown arrangement exactly — raw bytes never carry the
        // UTF-8 marking even when the sequence validates, the mark
        // normalizing away for pure-ASCII content exactly as GNU's
        // encoding-neutral bytes.
        let out: Vec<r_core::intern::InternedStr> = bytes
            .iter()
            .map(|b| {
                if *b == 0 {
                    interner.intern_string("")
                } else {
                    interner.intern_bytes_marked(&[*b], r_core::intern::EncMark::Unknown)
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    // The single-string form strips trailing NULs exactly as GNU while
    // internal NULs error — the bytes otherwise retain verbatim, invalid
    // UTF-8 sequences included.
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    if bytes[..end].contains(&0) {
        let escaped = super::iconv::encode_string_for_nul_diagnostic(&bytes[..end], false);
        return Err(EvalError::ByteCondition(
            format!("embedded nul in string: '{}'", escaped).into_bytes(),
        )
        .into());
    }
    let interned = interner.intern_bytes_marked(&bytes[..end], r_core::intern::EncMark::Unknown);
    Ok(heap.alloc(RObject::String(vec![interned])))
}

/// Encode one already validated Unicode scalar exactly as GNU's inttomb:
/// RFC3629's one-to-four byte lattice, with U+0000 contributing no byte in
/// the single-string arrangement.
fn encode_utf8_scalar(cp: i32, out: &mut Vec<u8>) {
    if cp == 0 {
        return;
    }
    let cp = cp as u32;
    if cp <= 0x7f {
        out.push(cp as u8);
    } else if cp <= 0x7ff {
        out.push((0xc0 | (cp >> 6)) as u8);
        out.push((0x80 | (cp & 0x3f)) as u8);
    } else if cp <= 0xffff {
        out.push((0xe0 | (cp >> 12)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3f)) as u8);
        out.push((0x80 | (cp & 0x3f)) as u8);
    } else {
        out.push((0xf0 | (cp >> 18)) as u8);
        out.push((0x80 | ((cp >> 12) & 0x3f)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3f)) as u8);
        out.push((0x80 | (cp & 0x3f)) as u8);
    }
}

fn utf8_scalar_len(cp: i32) -> usize {
    if cp == 0 {
        0
    } else if cp <= 0x7f {
        1
    } else if cp <= 0x7ff {
        2
    } else if cp <= 0xffff {
        3
    } else {
        4
    }
}

/// GNU asLogical for the intToUtf8 flag pair: the first element decides,
/// length zero or NA is the named TRUE/FALSE error rather than a generic
/// scalar coercion diagnostic.
fn inttoutf8_flag(heap: &Heap, value: ValueId, name: &str) -> Result<bool, EvalError> {
    let invalid = || EvalError::Condition(format!("argument '{name}' must be TRUE or FALSE"));
    if vector_length(heap, value).unwrap_or(0) < 1 {
        return Err(invalid());
    }
    let answer = match heap.object(value) {
        Some(RObject::Logical(vals)) | Some(RObject::Integer(vals)) => {
            let value = vals[0];
            if value == r_core::object::NA_INTEGER {
                None
            } else {
                Some(value != 0)
            }
        }
        Some(RObject::Real(vals)) => {
            let value = vals[0];
            if value.is_nan() {
                None
            } else {
                Some(value != 0.0)
            }
        }
        Some(RObject::Raw(vals)) => Some(vals[0] != 0),
        _ => None,
    };
    answer.ok_or_else(invalid)
}

/// utf8ToInt — validate the complete authoritative byte sequence before
/// decoding exactly as GNU's raw.c lattice. Overlong forms, surrogates,
/// truncated sequences, isolated continuations and pre-RFC3629 five/six
/// byte forms answer NA rather than decoding partially.
pub fn utf8toint_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands[0];
    let vals = match heap.object(x) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => {
            return Err(EvalError::Condition(
                "argument must be a character vector of length 1".to_string(),
            )
            .into());
        }
    };
    if vals.is_empty() {
        return Err(EvalError::Condition(
            "argument must be a character vector of length 1".to_string(),
        )
        .into());
    }
    if vals.len() > 1 {
        signal_warning(
            heap,
            interner,
            "argument should be a character vector of length 1\nall but the first element will be ignored",
            caller_env,
        )?;
    }
    let bytes = interner.string_bytes(vals[0]);
    if bytes == b"\0NA" {
        return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER])));
    }
    if bytes.is_empty() {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER])));
    };
    let out: Vec<i32> = text.chars().map(|ch| ch as u32 as i32).collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

/// intToUtf8 — GNU's vectorized RFC3629 encoder. multiple=TRUE returns one
/// string per input scalar; the single-string form omits U+0000, voids the
/// whole string on any invalid scalar, and combines high/low surrogate
/// pairs only under allow_surrogate_pairs=TRUE.
pub fn inttoutf8_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let coerced = coerce_integer(heap, interner, operands[0], caller_env)?;
    let cps = match heap.object(coerced) {
        Some(RObject::Integer(vals)) => vals.clone(),
        _ => {
            return Err(
                EvalError::Condition("argument 'x' must be an integer vector".to_string()).into(),
            );
        }
    };
    let multiple = inttoutf8_flag(heap, operands[1], "multiple")?;
    let surrogate_pairs = inttoutf8_flag(heap, operands[2], "allow_surrogate_pairs")?;
    let na_string = interner.intern_string("\0NA");
    if multiple {
        if surrogate_pairs {
            signal_warning(
                heap,
                interner,
                "allow_surrogate_pairs = TRUE is incompatible with multiple = TRUE and will be ignored",
                caller_env,
            )?;
        }
        let mut encoded = Vec::new();
        let out: Vec<r_core::intern::InternedStr> = cps
            .iter()
            .map(|&cp| {
                if cp == r_core::object::NA_INTEGER
                    || cp < 0
                    || (0xd800..=0xdfff).contains(&cp)
                    || cp > 0x10ffff
                {
                    na_string
                } else {
                    encoded.clear();
                    encode_utf8_scalar(cp, &mut encoded);
                    interner.intern_bytes_marked(&encoded, r_core::intern::EncMark::Utf8)
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }

    // GNU validates the complete input before encoding: any invalid scalar
    // voids the whole answer, and surrogate-pair consumption is part of the
    // validation lattice rather than a post hoc decode convenience.
    let mut valid = true;
    let mut byte_len = 0usize;
    let mut index = 0usize;
    while index < cps.len() {
        let cp = cps[index];
        if cp == r_core::object::NA_INTEGER
            || cp < 0
            || (0xdc00..=0xdfff).contains(&cp)
            || cp > 0x10ffff
        {
            valid = false;
            break;
        }
        if (0xd800..=0xdbff).contains(&cp) {
            if !surrogate_pairs || index + 1 >= cps.len() {
                valid = false;
                break;
            }
            let next = cps[index + 1];
            if !(0xdc00..=0xdfff).contains(&next) {
                valid = false;
                break;
            }
            byte_len += 4;
            index += 2;
        } else {
            byte_len += utf8_scalar_len(cp);
            index += 1;
        }
    }
    if !valid {
        return Ok(heap.alloc(RObject::String(vec![na_string])));
    }

    let mut encoded = Vec::with_capacity(byte_len);
    let mut index = 0usize;
    while index < cps.len() {
        let mut cp = cps[index];
        if surrogate_pairs && (0xd800..=0xdbff).contains(&cp) {
            let next = cps[index + 1];
            cp = 0x10000 + ((cp - 0xd800) << 10) + (next - 0xdc00);
            index += 2;
        } else {
            index += 1;
        }
        encode_utf8_scalar(cp, &mut encoded);
    }
    let text = interner.intern_bytes_marked(&encoded, r_core::intern::EncMark::Utf8);
    Ok(heap.alloc(RObject::String(vec![text])))
}

/// validUTF8/validEnc exactly as GNU's validity lattice — char vectors
/// only, one unnamed logical per element, NA answering true. validUTF8
/// runs the strict UTF-8 validator over the authoritative bytes —
/// overlong forms and surrogates rejecting exactly as std::str does;
/// validEnc answers true for every valid sequence plus the bytes and
/// latin1 marks.
pub fn validutf8_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    enc_form: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands.first().copied().unwrap_or(ValueId::NIL);
    let vals = match heap.object(x) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => {
            return Err(RSignal::Error(EvalError::Condition(
                "invalid 'x' argument".to_string(),
            )));
        }
    };
    let out: Vec<i32> = vals
        .iter()
        .map(|s| {
            let bytes = interner.string_bytes(*s);
            let is_na = bytes == b"\0NA";
            let valid = std::str::from_utf8(bytes).is_ok();
            let answer = if is_na {
                true
            } else if enc_form {
                valid
                    || matches!(
                        interner.enc_mark(*s),
                        r_core::intern::EncMark::Bytes | r_core::intern::EncMark::Latin1
                    )
            } else {
                valid
            };
            if answer { 1 } else { 0 }
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

/// Encoding exactly as GNU's mark lattice — one string per element
/// reading the interner's per-string mark, "unknown" for unmarked
/// ASCII exactly as the native arrangement.
pub fn encoding_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::EncMark;
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands.first().copied().unwrap_or(ValueId::NIL);
    let vals = match heap.object(x) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => return Ok(heap.alloc(RObject::String(Vec::new()))),
    };
    let out: Vec<r_core::intern::InternedStr> = vals
        .iter()
        .map(|s| {
            let bytes = interner.string_bytes(*s);
            let name = if bytes == b"\0NA" {
                "unknown"
            } else {
                match interner.enc_mark(*s) {
                    EncMark::Utf8 => "UTF-8",
                    EncMark::Latin1 => "latin1",
                    EncMark::Bytes => "bytes",
                    EncMark::Unknown => "unknown",
                }
            };
            interner.intern_string(name)
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// `Encoding<-(x, value)` exactly as GNU's mark lattice — each element
/// re-interns through the marked handle answering the requested encoding,
/// the value recycling across the vector. ASCII content normalizes to
/// unknown exactly as the encoding-neutral arrangement; unknown marks
/// are never assigned over a meaningful mark the way GNU keeps latin1
/// bytes legible. The copy-on-write discipline arranges the result as a
/// fresh vector — aliasing values never observe the change.
pub fn encoding_assign_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::EncMark;
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let x = operands[0];
    let marks = string_vec(heap, interner, operands[1]);
    let vals = match heap.object(x) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => return Err(EvalError::TypeError("a character vector argument expected").into()),
    };
    if marks.is_empty() {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }
    let out: Vec<r_core::intern::InternedStr> = vals
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let bytes = interner.string_bytes(*s).to_vec();
            if bytes == b"\0NA" {
                return *s;
            }
            let mark = match marks[i % marks.len()].as_str() {
                "UTF-8" => EncMark::Utf8,
                "latin1" => EncMark::Latin1,
                "bytes" => EncMark::Bytes,
                _ => EncMark::Unknown,
            };
            interner.intern_bytes_marked(&bytes, mark)
        })
        .collect();
    let bare = heap.alloc(RObject::String(out));
    // GNU's copy discipline exactly — the attribute chain of the source
    // rides the fresh vector untouched.
    let chain = heap.get(x).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(bare)
    {
        slot.attrib = chain;
    }
    Ok(bare)
}

type StripPredicate = Box<dyn Fn(&[char], usize) -> bool>;

/// abbreviate(names, minlength) — GNU's exact stripping order: spaces
/// and punctuation first, then lowercase vowels, then lowercase
/// consonants, always scanning right-to-left and never touching the
/// first character, exactly as the utils C routine.
pub fn abbreviate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "names.arg",
            "minlength",
            "use.classes",
            "dot",
            "strict",
            "method",
            "named",
        ],
    )?;
    let input = positional
        .first()
        .copied()
        .flatten()
        .unwrap_or(ValueId::NIL);
    let minlength_raw = positional
        .get(1)
        .copied()
        .flatten()
        .map(|v| {
            reals_of_value(heap, v)
                .map(|r| r.first().copied().unwrap_or(4.0))
                .unwrap_or(4.0)
        })
        .unwrap_or(4.0);
    let names = string_vec(heap, interner, input);
    // GNU's wrapper lattice exactly as character.R arranges — a nonpositive
    // minlength never reaches the stripchars primitive at all: every element
    // answers the empty string with the input carried onto the names exactly
    // as named=TRUE arranges.
    if minlength_raw <= 0.0 {
        let out: Vec<r_core::intern::InternedStr> =
            names.iter().map(|_| interner.intern_string("")).collect();
        let result = heap.alloc(RObject::String(out));
        let names_interned: Vec<r_core::intern::InternedStr> =
            names.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(names_interned));
        return copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from);
    }
    let minlength = minlength_raw as usize;
    // GNU's stripchars exactly as character.c arranges — spaces recorded
    // for removal first, then lowercase vowels at word ends, then vowels
    // not word-initial, then lowercase letters in the same arrangement,
    // then brute force — every pass scanning right-to-left with the
    // length check counting pending spaces exactly as the C arranges.
    let stripchars = |name: &str, minlen: usize| -> String {
        let mut chars: Vec<char> = name.chars().collect();
        let is_space = |c: char| c.is_whitespace();
        let lc_vowel = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u');
        if chars.len() < minlen {
            // short already — the donesc space arrangement still applies below
        } else {
            // Record spaces: trailing spaces truncate, internal count as
            // pending removal exactly as the nspace arrangement arranges.
            let mut nspace = 0usize;
            let mut j = 1usize;
            if chars.len() > 1 {
                let mut i = chars.len() - 1;
                loop {
                    if is_space(chars[i]) {
                        if j != 0 {
                            chars.remove(i);
                        } else {
                            nspace += 1;
                        }
                    } else {
                        j = 0;
                    }
                    if chars.len().saturating_sub(nspace) <= minlen {
                        break;
                    }
                    if i <= 1 {
                        break;
                    }
                    i -= 1;
                }
            }
            let first_char = move |chars: &[char], i: usize| i > 0 && is_space(chars[i - 1]);
            let last_char = move |chars: &[char], i: usize| {
                !(i > 0 && is_space(chars[i - 1]))
                    && (i + 1 >= chars.len() || is_space(chars[i + 1]))
            };
            if chars.len().saturating_sub(nspace) > minlen {
                let passes: Vec<StripPredicate> = vec![
                    Box::new(move |c: &[char], i: usize| lc_vowel(c[i]) && last_char(c, i)),
                    Box::new(move |c: &[char], i: usize| lc_vowel(c[i]) && !first_char(c, i)),
                    Box::new(move |c: &[char], i: usize| {
                        c[i].is_ascii_lowercase() && last_char(c, i)
                    }),
                    Box::new(move |c: &[char], i: usize| {
                        c[i].is_ascii_lowercase() && !first_char(c, i)
                    }),
                    Box::new(move |c: &[char], i: usize| !first_char(c, i) && !is_space(c[i])),
                ];
                for pred in &passes {
                    if chars.len().saturating_sub(nspace) <= minlen {
                        break;
                    }
                    if chars.len() > 1 {
                        let mut i = chars.len() - 1;
                        while i >= 1 {
                            if i < chars.len() && pred(&chars, i) {
                                chars.remove(i);
                            }
                            if chars.len().saturating_sub(nspace) <= minlen {
                                break;
                            }
                            i -= 1;
                        }
                    }
                }
            }
        }
        // donesc — internal spaces drop when still over length exactly as
        // the C arrangement arranges.
        if chars.len() > minlen && chars.len() > 1 {
            let mut i = chars.len() - 1;
            while i >= 1 {
                if i < chars.len() && is_space(chars[i]) {
                    chars.remove(i);
                }
                if i == 0 {
                    break;
                }
                i -= 1;
            }
        }
        chars.iter().collect()
    };
    // GNU's wrapper lattice exactly — duplicates removed before stripping,
    // uniqueness expanding minlength exactly as the repeat arrangement
    // arranges.
    let mut seen: Vec<&str> = Vec::new();
    let mut unique_idx: Vec<usize> = Vec::new();
    let mut dup_map: Vec<usize> = Vec::new();
    for name in names.iter() {
        if let Some(pos) = seen.iter().position(|s| *s == name.as_str()) {
            dup_map.push(pos);
        } else {
            seen.push(name.as_str());
            unique_idx.push(seen.len() - 1);
            dup_map.push(seen.len() - 1);
        }
    }
    let mut work_minlen = minlength;
    let mut stripped: Vec<String> = seen.iter().map(|n| stripchars(n, work_minlen)).collect();
    // uniqueness expansion exactly as GNU's repeat arrangement arranges;
    // work_minlen is the algorithmic width parameter, not a bare counter.
    #[allow(clippy::explicit_counter_loop)]
    for _ in 0..64 {
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for st in stripped.iter() {
            *counts.entry(st.as_str()).or_insert(0) += 1;
        }
        if counts.values().all(|&c| c <= 1) {
            break;
        }
        work_minlen += 1;
        stripped = seen
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if counts.get(stripped[i].as_str()).copied().unwrap_or(1) > 1 {
                    stripchars(n, work_minlen)
                } else {
                    stripped[i].clone()
                }
            })
            .collect();
    }
    let out: Vec<r_core::intern::InternedStr> = dup_map
        .iter()
        .map(|&di| interner.intern_string(&stripped[di]))
        .collect();
    let result = heap.alloc(RObject::String(out));
    // GNU's named arrangement exactly — the result named after the input
    // values themselves exactly as the named=TRUE default arranges.
    {
        let names_interned: Vec<r_core::intern::InternedStr> =
            names.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(names_interned));
        copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
    }
}

/// strsplit(x, split, fixed) — GNU's list-of-pieces exactly: empty
/// split explodes into characters, fixed splits literally, otherwise
/// successive non-overlapping regex matches delimit the pieces.
pub fn strsplit_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "split", "fixed", "perl", "useBytes"],
    )?;
    use r_core::intern::EncMark;
    let roots = heap.eval.eval_roots.frame();
    for &id in slots.iter().flatten() {
        roots.protect(id);
    }
    let flag = |slot: Option<ValueId>| {
        slot.map(|v| gnu_boolean_scalar(heap, interner, v))
            .transpose()
            .map(|v| v.unwrap_or(false))
    };
    let fixed = flag(slots[2])?;
    let perl = flag(slots[3])?;
    let use_bytes = flag(slots[4])?;
    let (_, perl) = regex::fixed_flags(heap, interner, caller_env, fixed, false, perl)?;
    let Some(Some(RObject::String(values))) = slots[0].map(|v| heap.object(v)) else {
        return Err(EvalError::TypeError("non-character argument").into());
    };
    let originals = values.clone();
    // The public wrapper coerces split to character, including logical NA.
    let mut delimiters = transform_strings(heap, interner, slots[1].unwrap_or(ValueId::NIL))?;
    if delimiters.is_empty() {
        delimiters.push(interner.intern_string(""));
    }
    let have_bytes = originals
        .iter()
        .chain(&delimiters)
        .any(|&id| interner.enc_mark(id) == EncMark::Bytes);
    use r_core::locale::NativeEncoding;
    let native = heap.io.native_encoding;
    // GNU chooses one encoding for the entire call, including delimiters.
    // A single-byte native locale must not decode unknown bytes as UTF-8.
    let utf8 = (!fixed && native == NativeEncoding::Utf8)
        || originals
            .iter()
            .chain(&delimiters)
            .any(|&id| match interner.enc_mark(id) {
                EncMark::Utf8 => true,
                EncMark::Latin1 => native != NativeEncoding::Latin1,
                _ => false,
            });
    let use_bytes = use_bytes || have_bytes || (!utf8 && native != NativeEncoding::Utf8);
    let wide = !use_bytes && !fixed && !perl;
    let mut warnings = 0;
    if !use_bytes {
        for (index, &id) in delimiters.iter().enumerate() {
            if interner.enc_mark(id) == EncMark::Latin1 || interner.string_is_valid_utf8(id) {
                continue;
            }
            let reason = if wide {
                regex::invalid_wide_input(heap, interner, id, caller_env)?;
                "invalid"
            } else if utf8 {
                "invalid UTF-8"
            } else {
                "invalid in this locale"
            };
            return Err(
                EvalError::Condition(format!("'split' string {} is {reason}", index + 1)).into(),
            );
        }
    }
    let decode = |&id| {
        if use_bytes {
            regex::bytes_as_regex_text(interner.string_bytes(id))
        } else {
            interner.utf8_text(id).into_owned()
        }
    };
    let texts: Vec<_> = originals.iter().map(decode).collect();
    let splits: Vec<_> = delimiters.iter().map(decode).collect();
    if !fixed && !perl {
        // GNU compiles every delimiter, including a delimiter recycled
        // against no text or a missing text. Preserve warning order.
        for split in &splits {
            if !split.is_empty() && split != "\0NA" {
                regex_workspace_guard(split)?;
                regex::validate_tre_pattern(heap, interner, split, caller_env)?;
            }
        }
    }
    if texts.is_empty() || splits.is_empty() {
        return Ok(heap.alloc(RObject::List(Vec::new())));
    }
    let pcre_bytes = use_bytes || splits.iter().chain(&texts).all(|s| s.is_ascii());
    let regexes = if perl && !fixed {
        splits
            .iter()
            .map(|s| {
                if s == "\0NA" {
                    Ok(None)
                } else {
                    regex::compile_perl_with_report(
                        heap, interner, s, false, pcre_bytes, caller_env,
                    )
                    .map(Some)
                }
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    let mut elements = Vec::with_capacity(texts.len());
    for (i, text) in texts.iter().enumerate() {
        let split = &splits[i % splits.len()];
        if text == "\0NA" || split == "\0NA" {
            elements.push(roots.protect(heap.alloc(RObject::String(vec![originals[i]]))));
            continue;
        }
        if !use_bytes
            && interner.enc_mark(originals[i]) != EncMark::Latin1
            && !interner.string_is_valid_utf8(originals[i])
        {
            let reason = if wide && !split.is_empty() {
                regex::invalid_wide_input(heap, interner, originals[i], caller_env)?;
                "invalid"
            } else if utf8 {
                "invalid UTF-8"
            } else {
                "invalid in this locale"
            };
            if warnings < 5 {
                signal_warning(
                    heap,
                    interner,
                    &format!("input string {} is {reason}", i + 1),
                    caller_env,
                )?;
                warnings += 1;
            }
            let missing = interner.intern_string("\0NA");
            elements.push(roots.protect(heap.alloc(RObject::String(vec![missing]))));
            continue;
        }
        let pieces: Vec<String> = if split.is_empty() {
            text.chars().map(|c| c.to_string()).collect()
        } else if let Some(Some(re)) = regexes.get(i % splits.len()) {
            if let Some(ids) = re.split_code_units(text, i, heap, interner, caller_env)? {
                elements.push(roots.protect(heap.alloc(RObject::String(ids))));
                continue;
            }
            // GNU passes the remaining suffix as a fresh subject. A
            // lookbehind cannot inspect bytes consumed by a previous match.
            let mut out = Vec::new();
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let Some(m) = re.find_delimiter(rest, i, heap, interner, caller_env)? else {
                    out.push(rest.to_owned());
                    break;
                };
                if m.end() == 0 {
                    let size = rest.chars().next().unwrap().len_utf8();
                    out.push(rest[..size].to_owned());
                    rest = &rest[size..];
                } else {
                    out.push(rest[..m.start()].to_owned());
                    rest = &rest[m.end()..];
                }
            }
            out
        } else if fixed {
            let mut out: Vec<String> = text.split(split.as_str()).map(|s| s.to_string()).collect();
            if out.last().is_some_and(|s| s.is_empty()) {
                out.pop();
            }
            out
        } else {
            // Each remaining suffix is a fresh input for ^. Reuse the
            // compiled automaton and the original character buffer.
            let pattern = r_core::regex::SessionPattern::search(heap, split)?;
            let chars: Vec<char> = text.chars().collect();
            let mut rest = chars.as_slice();
            let mut out = Vec::new();
            while !rest.is_empty() {
                match pattern.find(rest, 0) {
                    Some((0, 0)) => {
                        // Empty separators at the cursor consume and emit
                        // one full character, guaranteeing progress.
                        out.push(rest[0].to_string());
                        rest = &rest[1..];
                    }
                    Some((start, end)) => {
                        out.push(rest[..start].iter().collect());
                        rest = &rest[end..];
                    }
                    None => {
                        out.push(rest.iter().collect());
                        break;
                    }
                }
            }
            out
        };
        let ids = pieces
            .iter()
            .map(|s| {
                if use_bytes {
                    // The regex subject above maps one input byte to one scalar.
                    let bytes: Vec<_> = s.chars().map(|ch| ch as u8).collect();
                    let mark = if have_bytes {
                        EncMark::Bytes
                    } else {
                        EncMark::Unknown
                    };
                    interner.intern_bytes_marked(&bytes, mark)
                } else {
                    interner.intern_string_marked(
                        s,
                        if utf8 {
                            EncMark::Utf8
                        } else {
                            EncMark::Unknown
                        },
                    )
                }
            })
            .collect();
        elements.push(roots.protect(heap.alloc(RObject::String(ids))));
    }
    Ok(heap.alloc(RObject::List(elements)))
}

/// The .Internal receives the already-dispatched character vector and
/// allow_ flag. The R wrapper handles ordering and calls make.unique.
pub fn make_names_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let Some(RObject::String(inputs)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("non-character names").into());
    };
    let len = inputs.len();
    let allow = super::coercion::scalar_as_logical(heap, interner, operands[1]);
    if allow == r_core::object::NA_INTEGER {
        return Err(EvalError::TypeError("invalid 'allow_' value").into());
    }
    let (mut out, reservation) = super::coercion::label_buffer(heap, len)?;
    for i in 0..len {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let Some(RObject::String(inputs)) = heap.object(operands[0]) else {
            return Err(EvalError::TypeError("non-character names").into());
        };
        let text = interner.string_text(inputs[i]);
        heap.check_allocation(text.len().saturating_add(2), 1)?;
        let name = make_one_name_allow(text, allow != 0);
        out.push(interner.intern_owned_text(heap, name)?);
    }
    drop(reservation);
    Ok(heap.alloc(RObject::String(out)))
}

/// Data-frame construction has already decoded its column names. Follow
/// the same stable ordering as order(names != names2), putting NA last.
pub fn make_names_texts(originals: &[String], unique: bool, allow_underscore: bool) -> Vec<String> {
    let mut transformed: Vec<String> = originals
        .iter()
        .map(|t| make_one_name_allow(t, allow_underscore))
        .collect();
    if unique {
        let mut order: Vec<_> = (0..originals.len()).collect();
        order.sort_by_key(|&i| (originals[i] == "\0NA", originals[i] != transformed[i]));
        let sorted: Vec<_> = order
            .iter()
            .map(|&i| std::mem::take(&mut transformed[i]))
            .collect();
        for (i, name) in order
            .into_iter()
            .zip(super::subset::make_unique_names(&sorted))
        {
            transformed[i] = name;
        }
    }
    transformed
}

pub fn make_one_name(input: &str) -> String {
    make_one_name_allow(input, true)
}

pub fn make_one_name_allow(input: &str, allow_underscore: bool) -> String {
    // GNU tests the original first character before mapping punctuation
    // to dots. translateChar(NA_STRING) yields the literal "NA".
    let input = if input == "\0NA" { "NA" } else { input };
    let mut chars = input.chars();
    let prefix = match chars.next() {
        Some('.') => chars.next().is_some_and(|c| c.is_ascii_digit()),
        Some(first) => !first.is_alphabetic(),
        None => true,
    };
    let mut name = String::with_capacity(input.len().saturating_add(2));
    if prefix {
        name.push('X');
    }
    for c in input.chars() {
        name.push(
            if c.is_alphanumeric() || c == '.' || (c == '_' && allow_underscore) {
                c
            } else {
                '.'
            },
        );
    }
    // GNU's reserved words gain a trailing dot exactly.
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "repeat",
        "while",
        "function",
        "for",
        "in",
        "next",
        "break",
        "TRUE",
        "FALSE",
        "NULL",
        "Inf",
        "NaN",
        "NA",
        "NA_integer_",
        "NA_real_",
        "NA_complex_",
        "NA_character_",
    ];
    if RESERVED.contains(&name.as_str()) {
        name.push('.');
    }
    name
}

/// GNU unique.c reserves every original spelling before assigning suffixes.
/// Store the next suffix at the first occurrence, so a long run of the same
/// row name never rescans earlier candidates.
pub fn make_unique_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::intern::{EncMark, InternedStr};
    use std::collections::HashMap;
    use std::io::Write;

    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let Some(RObject::String(names)) = heap.object(values[0]) else {
        return Err(EvalError::TypeError("'names' must be a character vector").into());
    };
    let sep = match heap.object(values[1]) {
        Some(RObject::String(v)) if v.len() == 1 => v[0],
        _ => return Err(EvalError::TypeError("'sep' must be a character string").into()),
    };
    let native = heap.io.native_encoding;
    let translate = |interner: &SymbolInterner, id: InternedStr| {
        let bytes = interner.string_bytes(id);
        let bytes = if bytes == b"\0NA" { b"NA" } else { bytes };
        native_encoding::translate_char_to_native(bytes, interner.enc_mark(id), native)
            .map_err(EvalError::TypeError)
    };
    let sep = translate(interner, sep)?;
    let too_large = |_| EvalError::TypeError("allocation is too large");
    heap.check_allocation(names.len(), 8 + size_of::<(InternedStr, usize)>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(names.len()).map_err(too_large)?;
    let mut next = HashMap::new();
    next.try_reserve(names.len()).map_err(too_large)?;
    // Keep NA distinct from the literal "NA". For non-ASCII comparisons
    // normalize to native bytes, retaining the input handle on first use.
    let key = |interner: &mut SymbolInterner, id: InternedStr| -> Result<_, EvalError> {
        if interner.enc_mark(id) == EncMark::Unknown {
            Ok(id)
        } else {
            let bytes = translate(interner, id)?;
            Ok(native_encoding::intern_native_copyback(interner, &bytes))
        }
    };
    for &id in names {
        next.insert(key(interner, id)?, 0usize);
    }
    for (i, &id) in names.iter().enumerate() {
        if i.is_multiple_of(16384) {
            heap.check_numerical_limits()?;
        }
        let base = key(interner, id)?;
        let mut suffix = next[&base];
        if suffix == 0 {
            next.insert(base, 1);
            out.push(id);
            continue;
        }
        let mut bytes = translate(interner, id)?;
        let reserve = sep.len().saturating_add(20);
        heap.check_allocation(bytes.len().saturating_add(reserve), 1)?;
        bytes.try_reserve_exact(reserve).map_err(too_large)?;
        bytes.extend_from_slice(&sep);
        let prefix = bytes.len();
        loop {
            bytes.truncate(prefix);
            write!(&mut bytes, "{suffix}")
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            suffix += 1;
            let candidate = native_encoding::intern_native_copyback(interner, &bytes);
            if let std::collections::hash_map::Entry::Vacant(slot) = next.entry(candidate) {
                slot.insert(1);
                next.insert(base, suffix);
                out.push(candidate);
                break;
            }
        }
    }
    Ok(heap.alloc(RObject::String(out)))
}

/// GNU's char.expand engine exactly: exact matches answer first, then
/// unique prefix expansion, then the nomatch fallback — duplicated
/// prefixes never expand.
pub fn char_expand_impl(input: &str, target: &[String], nomatch: &str) -> String {
    // GNU's charmatch discipline exactly: exact matches answer first;
    // a unique prefix expands; ambiguity is charmatch's zero — the
    // empty string the primitive reads as character(0); absence is
    // nomatch.
    if let Some(pos) = target.iter().position(|t| t == input) {
        return target[pos].clone();
    }
    let prefixes: Vec<&String> = target
        .iter()
        .filter(|t| !input.is_empty() && t.starts_with(input))
        .collect();
    if prefixes.len() == 1 {
        return prefixes[0].clone();
    }
    if prefixes.len() > 1 {
        return String::new();
    }
    // GNU's nomatch is charmatch's index discipline exactly — it reads as
    // a positional index into the target, so non-numeric text coerces to
    // the NA index and answers NA exactly as the golden edges arrange.
    match nomatch.parse::<i32>() {
        Ok(index) if index >= 1 && (index as usize) <= target.len() => {
            target[(index - 1) as usize].clone()
        }
        _ => "\0NA".to_string(),
    }
}

/// `char.expand` — the vectorized engine exactly as GNU: inputs expand
/// elementwise against the target table.
pub fn charexpand_primitive(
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
        &["input", "target", "nomatch"],
    )?;
    let inputs: Vec<String> = match bound[0] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let target: Vec<String> = match bound[1] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let nomatch = match bound[2] {
        Some(v) => {
            let vals = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            vals.first()
                .map(|s| interner.string_text(*s).to_string())
                .unwrap_or_else(|| "\0NA".to_string())
        }
        None => "\0NA".to_string(),
    };
    let expanded: Vec<String> = inputs
        .iter()
        .map(|i| {
            if i == "\0NA" {
                "\0NA".to_string()
            } else {
                char_expand_impl(i, &target, &nomatch)
            }
        })
        .collect();
    // Ambiguity reads target[0] exactly as GNU — the empty expansion
    // drops from the result vector entirely.
    let out: Vec<r_core::intern::InternedStr> = expanded
        .iter()
        .filter(|e| !e.is_empty())
        .map(|e| interner.intern_string(e))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn substr_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() < 2 || raw.len() > 3 {
        return Err(EvalError::UnsupportedForm("wrong argument count").into());
    }
    use r_core::intern::{EncMark, InternedStr};
    use r_core::locale::NativeEncoding;
    let roots = heap.eval.eval_roots.frame();
    let mut operands = Vec::new();
    for expr in &raw {
        let v = roots.protect(eval(heap, interner, *expr, caller_env)?);
        operands.push(roots.protect(force_if_promise(heap, interner, v)?));
    }
    let count = match heap.object(operands[0]) {
        Some(RObject::String(ids)) => ids.len(),
        _ => 0,
    };
    let starts = numerics_of(heap, operands[1]).map_err(RSignal::from)?;
    // GNU drops a NULL stop in the closure; the two-argument
    // internal form uses INT_MAX as the end exactly as do_substr.
    let stops = if operands.len() == 3 && operands[2] != ValueId::NIL {
        numerics_of(heap, operands[2]).map_err(RSignal::from)?
    } else {
        vec![i32::MAX as f64]
    };
    if starts.is_empty() || stops.is_empty() {
        return Err(EvalError::TypeError("invalid substring arguments").into());
    }
    let too_large = |_| EvalError::TypeError("allocation is too large");
    heap.check_allocation(count, size_of::<InternedStr>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(too_large)?;
    let shape = heap.reserve_diagnostic(out.capacity() * size_of::<InternedStr>())?;
    let na = interner.intern_string("\0NA");
    let limit = lookup_option(heap, interner, "warning.length")
        .and_then(|v| match heap.object(v) {
            Some(RObject::Integer(v)) => v.first().copied(),
            _ => None,
        })
        .unwrap_or(1000)
        .clamp(100, 8170) as usize
        - 1;
    for index in 0..count {
        let Some(RObject::String(ids)) = heap.object(operands[0]) else {
            unreachable!()
        };
        let id = ids[index];
        let start = starts[index % starts.len()];
        let stop = stops[index % stops.len()];
        if id == na || start.is_nan() || stop.is_nan() {
            out.push(na);
            continue;
        }
        let lo = (start as usize).saturating_sub(1);
        let hi = stop as usize;
        if lo >= hi {
            out.push(interner.intern_string(""));
            continue;
        }
        let mark = interner.enc_mark(id);
        let bytes = interner.string_bytes(id);
        // regmatches uses these offsets to feed gregexec. In a single-byte
        // locale an unmarked native string is indexed by byte even when its
        // storage also happens to be valid UTF-8.
        let multibyte = mark == EncMark::Utf8
            || (mark == EncMark::Unknown && heap.io.native_encoding == NativeEncoding::Utf8);
        let slice = if multibyte {
            let text = match std::str::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) if mark == EncMark::Utf8 => {
                    return Err(EvalError::Condition(format!(
                        "invalid multibyte string, element {}",
                        index + 1
                    ))
                    .into());
                }
                Err(_) => {
                    let first = bytes
                        .utf8_chunks()
                        .next()
                        .expect("invalid UTF-8 has a chunk")
                        .valid();
                    if first.chars().count() < hi {
                        return Err(strtrim::malformed(heap, &bytes[first.len()..], limit).into());
                    }
                    first
                }
            };
            let boundary = |n| {
                text.char_indices()
                    .nth(n)
                    .map_or(text.len(), |(offset, _)| offset)
            };
            &bytes[boundary(lo)..boundary(hi)]
        } else {
            &bytes[lo.min(bytes.len())..hi.min(bytes.len())]
        };
        if slice.len() == bytes.len() {
            out.push(id);
            continue;
        }
        // Only copy the selected span, never the whole source or a vector
        // of every character. Admit the copy while the interner retains it.
        heap.check_allocation(slice.len(), 1)?;
        let mut piece = Vec::new();
        piece.try_reserve_exact(slice.len()).map_err(too_large)?;
        piece.extend_from_slice(slice);
        out.push(interner.intern_bytes_marked_checked(heap, &piece, mark, piece.capacity())?);
    }
    drop(shape);
    let mut result = heap.alloc(RObject::String(out));
    // GNU's attribute propagation exactly — the whole attribute
    // chain rides the extraction untouched, the encoding marks
    // carried per-element on the CHARSXPs themselves.
    let source_chain = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut chain_entries: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = source_chain;
    for _ in 0..10_000 {
        if cursor == ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    chain_entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    for (attr_name, av) in chain_entries {
        result = copy_with_attrib(heap, interner, result, &attr_name, av).map_err(RSignal::from)?;
    }
    Ok(result)
}

pub(super) fn nzchar_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's do_nzchar: factors are rejected, other vectors coerce to
    // character (lists elementwise), names are dropped, and NA answers TRUE
    // unless keepNA = TRUE, which keeps it NA.
    let tagged = raw_args_tagged(heap, args);
    let mut x = ValueId::NIL;
    let mut keep_na = false;
    let mut position = 0usize;
    for (expr, tag) in tagged {
        let value = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        let tag_name = pairlist_tag_text(heap, interner, tag);
        if tag_name == "keepNA" || (tag_name.is_empty() && position == 1) {
            keep_na =
                matches!(heap.object(value), Some(RObject::Logical(v)) if v.first() == Some(&1));
        } else if tag_name.is_empty() || tag_name == "x" {
            x = value;
        }
        if tag_name.is_empty() {
            position += 1;
        }
    }
    if class_contains(heap, interner, x, "factor") {
        return Err(
            EvalError::Condition("'nzchar()' requires a character vector".to_string()).into(),
        );
    }
    let texts: Vec<Option<bool>> = match heap.object(x).cloned() {
        Some(RObject::List(items)) => items
            .iter()
            .map(|&item| {
                strings_of_value(heap, interner, item)
                    .ok()
                    .and_then(|v| v.first().copied())
                    .map(|s| {
                        let bytes = interner.string_bytes(s);
                        (bytes != b"\0NA").then_some(!bytes.is_empty())
                    })
                    .unwrap_or(Some(true))
            })
            .collect(),
        Some(RObject::Nil) | None => Vec::new(),
        // Atomic NA coerces to NA_STRING (NaN stays the text "NaN").
        Some(RObject::Logical(v) | RObject::Integer(v)) => v
            .iter()
            .map(|&x| (x != r_core::object::NA_INTEGER).then_some(true))
            .collect(),
        Some(RObject::Real(v)) => v
            .iter()
            .map(|&x| (x.to_bits() != r_core::object::NA_REAL_BITS).then_some(true))
            .collect(),
        _ => strings_of_value(heap, interner, x)
            .map_err(RSignal::from)?
            .iter()
            .map(|&s| {
                let bytes = interner.string_bytes(s);
                (bytes != b"\0NA").then_some(!bytes.is_empty())
            })
            .collect(),
    };
    let out: Vec<i32> = texts
        .into_iter()
        .map(|t| match t {
            Some(nonempty) => nonempty as i32,
            None if keep_na => r_core::object::NA_INTEGER,
            None => 1,
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(super) fn char_to_raw_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The authoritative bytes exactly as GNU's CHAR lattice — raw
    // invalid sequences round-tripping byte-for-byte; the NA
    // sentinel converting as the literal bytes of "NA" exactly as
    // GNU's NA_STRING renders.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let (id, multiple) = match heap.object(operands[0]) {
        Some(RObject::String(vals)) if !vals.is_empty() => (vals[0], vals.len() > 1),
        _ => {
            return Err(
                EvalError::TypeError("argument must be a character vector of length 1").into(),
            );
        }
    };
    if multiple {
        signal_warning(
            heap,
            interner,
            "argument should be a character vector of length 1\nall but the first element will be ignored",
            caller_env,
        )?;
    }
    let bytes = interner.string_bytes(id).to_vec();
    let bytes = if bytes == b"\0NA" {
        b"NA".to_vec()
    } else {
        bytes
    };
    Ok(heap.alloc(RObject::Raw(bytes)))
}

pub(super) fn charmatch_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's exact-then-prefix matrix: a unique exact match wins;
    // duplicate exacts and ambiguous prefixes are 0; misses are
    // nomatch. NA matches NA positionally.
    let operands = eval_args(heap, interner, args, caller_env, 3).unwrap_or_else(|_| {
        let arity = raw_args(heap, args).len();
        eval_args(heap, interner, args, caller_env, arity).unwrap_or_default()
    });
    if operands.len() < 2 {
        return Err(EvalError::TypeError("charmatch requires arguments").into());
    }
    let xs = string_vec(heap, interner, operands[0]);
    let table = string_vec(heap, interner, operands[1]);
    let nomatch = if operands.len() > 2 {
        match heap.object(operands[2]) {
            Some(RObject::Integer(v)) => v.first().copied().unwrap_or(r_core::object::NA_INTEGER),
            Some(RObject::Real(v)) => v
                .first()
                .map(|x| *x as i32)
                .unwrap_or(r_core::object::NA_INTEGER),
            _ => r_core::object::NA_INTEGER,
        }
    } else {
        r_core::object::NA_INTEGER
    };
    let out: Vec<i32> = xs
        .iter()
        .map(|x| {
            let exacts: Vec<usize> = table
                .iter()
                .enumerate()
                .filter(|(_, entry)| *entry == x)
                .map(|(i, _)| i)
                .collect();
            if exacts.len() == 1 {
                return (exacts[0] + 1) as i32;
            }
            if exacts.len() > 1 {
                return 0;
            }
            if x == "\0NA" {
                return nomatch;
            }
            let prefixes: Vec<usize> = table
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.starts_with(x.as_str()) && *entry != "\0NA")
                .map(|(i, _)| i)
                .collect();
            if prefixes.len() == 1 {
                (prefixes[0] + 1) as i32
            } else if prefixes.len() > 1 {
                0
            } else {
                nomatch
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

#[cfg(test)]
mod casing_tests {
    use super::*;

    #[test]
    fn malformed_input_only_allocates_the_visible_diagnostic_and_overflow_byte() {
        let mut session = crate::session::Session::new();
        let input = [0xff; 32_768];
        let base = session.heap.payload_bytes();
        session.heap.limits.memory_cap_bytes = Some(base + 8169);
        assert!(casing_message(&session.heap, &input).is_err());
        session.heap.limits.memory_cap_bytes = Some(base + 8170);
        let msg = casing_message(&session.heap, &input).unwrap();
        assert_eq!(msg.len(), 8170);
        assert!(msg.starts_with(b"invalid input '"));
        assert_eq!(msg.last(), Some(&0xff));
        assert_eq!(
            casing_message(&session.heap, b"a\xff").unwrap(),
            b"invalid input 'a\xff' in 'utf8towcs'"
        );
    }
}
