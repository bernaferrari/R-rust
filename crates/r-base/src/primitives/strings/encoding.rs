//! Raw byte conversion, UTF-8 encoding/validation, and `Encoding` primitives.

use super::super::*;

/// `rawToChar` — reinterpret raw bytes as character strings. The single-string
/// form strips trailing NULs and preserves all other bytes verbatim.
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
        // With multiple = TRUE, each nonzero byte becomes a one-byte string and
        // zero bytes become "". Leave encoding marks as Unknown even when bytes
        // happen to be valid UTF-8, matching GNU R.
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
        let escaped = super::super::iconv::encode_string_for_nul_diagnostic(&bytes[..end], false);
        return Err(EvalError::ByteCondition(
            format!("embedded nul in string: '{}'", escaped).into_bytes(),
        )
        .into());
    }
    let interned = interner.intern_bytes_marked(&bytes[..end], r_core::intern::EncMark::Unknown);
    Ok(heap.alloc(RObject::String(vec![interned])))
}

/// Encode a validated Unicode scalar as 1–4 UTF-8 bytes (RFC 3629),
/// omitting U+0000 in the single-string form to match GNU R's `inttomb`.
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

/// `utf8ToInt` — validate the entire byte sequence before decoding, matching
/// GNU R's `raw.c`. Overlong encodings, surrogates, truncated sequences,
/// stray continuation bytes, and 5/6-byte forms return NA rather than
/// decoding partially.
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

    // Validate the entire input before encoding: any invalid code point
    // turns the whole result into NA, and surrogate pairs are validated
    // during this pass when allow_surrogate_pairs is TRUE.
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

/// `validUTF8` / `validEnc` — accept character vectors only and return
/// an unnamed logical vector with NA mapped to TRUE. `validUTF8` enforces
/// strict UTF-8 validation (rejecting overlong forms and surrogates);
/// `validEnc` also accepts elements marked as bytes or latin1.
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
            return Err(RSignal::error(EvalError::Condition(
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

/// `Encoding` — return one encoding label per element from the interner's
/// encoding mark, reporting "unknown" for NA and unmarked strings.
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

/// `Encoding<-(x, value)` — recycle `value` across `x` and re-intern each
/// non-NA element with the requested encoding mark, leaving NA unchanged.
/// Allocates a fresh vector so aliases of `x` are not mutated.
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

pub(in crate::primitives) fn char_to_raw_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Return raw bytes verbatim, preserving invalid UTF-8 sequences;
    // convert the NA sentinel to the literal bytes of "NA".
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
