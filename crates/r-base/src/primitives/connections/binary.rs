//! Typed records used by base::readBin and base::writeBin. Their R closures
//! handle filenames, argument matching, prototype conversion, and endian names.
use super::*;
use r_core::intern::EncMark;
use r_core::object::{NA_INTEGER, RComplex};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Integer,
    Logical,
    Double,
    Complex,
    Raw,
    Character,
}

impl Kind {
    fn width(self, size: i32) -> Result<usize, EvalError> {
        let default = match self {
            Self::Integer | Self::Logical => 4,
            Self::Double => 8,
            Self::Complex => 16,
            _ => 1,
        };
        let size = if size == NA_INTEGER { default } else { size };
        match (self, size) {
            (Self::Integer | Self::Logical, 1 | 2 | 4 | 8)
            | (Self::Double, 4 | 8)
            | (Self::Complex, 16)
            | (Self::Raw, 1) => Ok(size as usize),
            (Self::Character, _) => Ok(1),
            (Self::Raw, _) => Err(EvalError::TypeError("raw is always of size 1")),
            (Self::Complex, _) => Err(EvalError::TypeError(
                "size changing is not supported for complex vectors",
            )),
            _ => Err(EvalError::Condition(format!(
                "size {size} is unknown on this machine"
            ))),
        }
    }
}

fn int_arg(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Integer(v) | RObject::Logical(v)) => v.first().copied().unwrap_or(NA_INTEGER),
        Some(RObject::Real(v)) => v
            .first()
            .filter(|n| n.is_finite())
            .map_or(NA_INTEGER, |n| *n as i32),
        _ => NA_INTEGER,
    }
}

fn check_binary(heap: &Heap, con: ValueId, write: bool) -> Result<(), EvalError> {
    if matches!(heap.object(con), Some(RObject::Raw(_))) {
        return Ok(());
    }
    let text_error = if write {
        "can only write to a binary connection"
    } else {
        "can only read from a binary connection"
    };
    if connection_index(heap, con).is_some_and(|index| index < 3) {
        return Err(EvalError::TypeError(text_error));
    }
    with_conn(heap, con, |s| {
        if !s.binary() {
            return Err(EvalError::TypeError(text_error));
        }
        if write && !s.writable() {
            return Err(EvalError::TypeError("cannot write to this connection"));
        }
        if !write && !s.readable {
            return Err(EvalError::TypeError("cannot read from this connection"));
        }
        Ok(())
    })
    .ok_or(EvalError::TypeError("invalid connection"))?
}

fn string_record(
    interner: &SymbolInterner,
    id: r_core::intern::InternedStr,
    use_bytes: bool,
) -> std::borrow::Cow<'_, [u8]> {
    let bytes = interner.string_bytes(id);
    if bytes == b"\0NA" {
        return std::borrow::Cow::Borrowed(b"NA");
    }
    if !use_bytes && interner.enc_mark(id) == EncMark::Latin1 {
        return std::borrow::Cow::Owned(
            bytes
                .iter()
                .map(|&b| char::from(b))
                .collect::<String>()
                .into_bytes(),
        );
    }
    std::borrow::Cow::Borrowed(bytes)
}

pub fn writebin_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let args = eval_args(heap, interner, args, caller, 5)?;
    let con = args[1];
    check_binary(heap, con, true)?;
    let source = heap
        .object(args[0])
        .ok_or(EvalError::TypeError("'x' is not an atomic vector type"))?;
    let kind = match source {
        RObject::Integer(_) => Kind::Integer,
        RObject::Logical(_) => Kind::Logical,
        RObject::Real(_) => Kind::Double,
        RObject::Raw(_) => Kind::Raw,
        RObject::Complex(_) => Kind::Complex,
        RObject::String(_) => Kind::Character,
        _ => return Err(EvalError::TypeError("'x' is not an atomic vector type").into()),
    };
    let len = r_core::altrep::vector_len(source).unwrap_or(0);
    let requested = int_arg(heap, args[2]);
    if len != 0 && kind == Kind::Raw && !matches!(requested, 1 | NA_INTEGER) {
        return Err(EvalError::TypeError("size changing is not supported for raw vectors").into());
    }
    let size = if len == 0 { 1 } else { kind.width(requested)? };
    let swap = coerce_logical_scalar(heap, args[3])?
        .ok_or(EvalError::TypeError("invalid 'swap' argument"))?;
    let use_bytes = coerce_logical_scalar(heap, args[4])?
        .ok_or(EvalError::TypeError("invalid 'useBytes' argument"))?;
    let length = if let RObject::String(v) = source {
        v.iter().try_fold(0usize, |total, &id| {
            total
                .checked_add(string_record(interner, id, use_bytes).len())?
                .checked_add(1)
        })
    } else {
        len.checked_mul(size)
    }
    .ok_or(EvalError::TypeError("allocation is too large"))?;
    heap.check_allocation(length, 1)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let mut number = |bits: u64, width: usize| {
        let array = bits.to_le_bytes();
        if swap == cfg!(target_endian = "little") {
            bytes.extend(array[..width].iter().rev());
        } else {
            bytes.extend_from_slice(&array[..width]);
        }
    };
    match source {
        RObject::Integer(v) | RObject::Logical(v) => {
            for &n in v {
                number(n as i64 as u64, size);
            }
        }
        RObject::Real(v) => {
            for &n in v {
                number(
                    if size == 4 {
                        (n as f32).to_bits() as u64
                    } else {
                        n.to_bits()
                    },
                    size,
                );
            }
        }
        RObject::Complex(v) => {
            for z in v {
                number(z.r.to_bits(), 8);
                number(z.i.to_bits(), 8);
            }
        }
        RObject::Raw(v) => bytes.extend_from_slice(v),
        RObject::String(v) => {
            for &id in v {
                bytes.extend_from_slice(&string_record(interner, id, use_bytes));
                bytes.push(0);
            }
        }
        _ => return Err(EvalError::TypeError("'x' is not an atomic vector type").into()),
    }
    if matches!(heap.object(con), Some(RObject::Raw(_))) {
        heap.eval.visible = true;
        Ok(heap.alloc(RObject::Raw(bytes)))
    } else {
        connection_write(heap, interner, con, &bytes)?;
        heap.eval.visible = false;
        Ok(ValueId::NIL)
    }
}

fn bits(record: &[u8], big: bool) -> u64 {
    if big {
        record.iter().fold(0, |n, &b| n << 8 | b as u64)
    } else {
        record.iter().rev().fold(0, |n, &b| n << 8 | b as u64)
    }
}

pub fn readbin_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let args = eval_args(heap, interner, args, caller, 6)?;
    let con = args[0];
    check_binary(heap, con, false)?;
    let kind = match string_operand(heap, interner, args[1]).as_deref() {
        Some("integer" | "int") => Kind::Integer,
        Some("logical") => Kind::Logical,
        Some("double" | "numeric") => Kind::Double,
        Some("raw") => Kind::Raw,
        Some("complex") => Kind::Complex,
        Some("character") => Kind::Character,
        _ => return Err(EvalError::TypeError("invalid 'what' argument").into()),
    };
    let n = r_core::prim::reals_of_value(heap, args[2])?
        .first()
        .copied()
        .filter(|n| n.is_finite() && *n >= 0.0 && *n < usize::MAX as f64)
        .ok_or(EvalError::TypeError("invalid 'n' argument"))? as usize;
    let size = kind.width(int_arg(heap, args[3]))?;
    let signed = coerce_logical_scalar(heap, args[4])?
        .ok_or(EvalError::TypeError("invalid 'signed' argument"))?;
    let big = coerce_logical_scalar(heap, args[5])?
        .ok_or(EvalError::TypeError("invalid 'swap' argument"))?
        == cfg!(target_endian = "little");
    let raw = matches!(heap.object(con), Some(RObject::Raw(_)));
    if !signed && (!matches!(kind, Kind::Integer | Kind::Logical) || size > 2) {
        signal_warning(
            heap,
            interner,
            "'signed = FALSE' is only valid for integers of sizes 1 and 2",
            caller,
        )?;
    }
    let request = if kind == Kind::Character {
        Request::Strings(n)
    } else {
        Request::Bytes(n.saturating_mul(size))
    };
    let window = if raw {
        None
    } else {
        read_window(heap, con, request)?
    };
    let mut warning = None;
    let mut decode = |src: &[u8]| -> Result<(RObject, usize), EvalError> {
        let used = src.len().min(n.saturating_mul(size));
        let chunks = src[..used].chunks_exact(size);
        let count = used / size;
        let element_size = match kind {
            Kind::Integer | Kind::Logical => size_of::<i32>(),
            Kind::Double => size_of::<f64>(),
            Kind::Complex => size_of::<RComplex>(),
            Kind::Raw => 1,
            Kind::Character => size_of::<r_core::intern::InternedStr>(),
        };
        if kind != Kind::Character || raw {
            heap.check_allocation(
                if raw && kind == Kind::Character {
                    n
                } else {
                    count
                },
                element_size,
            )?;
        }
        let value = match kind {
            Kind::Integer | Kind::Logical => {
                let values = chunks
                    .map(|b| {
                        let v = bits(b, big);
                        match (signed, size) {
                            (true, 1) => v as i8 as i32,
                            (true, 2) => v as i16 as i32,
                            _ => v as i32,
                        }
                    })
                    .collect();
                if kind == Kind::Logical {
                    RObject::Logical(values)
                } else {
                    RObject::Integer(values)
                }
            }
            Kind::Double => RObject::Real(
                chunks
                    .map(|b| {
                        if size == 4 {
                            f32::from_bits(bits(b, big) as u32) as f64
                        } else {
                            f64::from_bits(bits(b, big))
                        }
                    })
                    .collect(),
            ),
            Kind::Complex => RObject::Complex(
                chunks
                    .map(|b| RComplex {
                        r: f64::from_bits(bits(&b[..8], big)),
                        i: f64::from_bits(bits(&b[8..], big)),
                    })
                    .collect(),
            ),
            Kind::Raw => RObject::Raw(src[..used].to_vec()),
            Kind::Character => {
                let mut strings = Vec::new();
                let mut used = 0;
                while strings.len() < n && used < src.len() {
                    let rest = &src[used..];
                    let window = if raw {
                        rest
                    } else {
                        &rest[..rest.len().min(10_000)]
                    };
                    let end = window.iter().position(|&b| b == 0);
                    let len = end.unwrap_or(window.len());
                    used += len + usize::from(end.is_some());
                    if end.is_none() && !raw {
                        if len < 10_000 {
                            warning = Some("incomplete string at end of file has been discarded");
                            break;
                        }
                        warning = Some("null terminator not found: breaking string at 10000 bytes");
                    }
                    if !raw {
                        heap.check_allocation(strings.len() + 1, element_size)?;
                    }
                    strings.push(interner.intern_bytes_marked(&window[..len], EncMark::Unknown));
                }
                if raw && strings.len() < n {
                    strings
                        .try_reserve_exact(n - strings.len())
                        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                    strings.resize(n, interner.intern_string(""));
                }
                return Ok((RObject::String(strings), used));
            }
        };
        Ok((value, used))
    };
    let value = if let Some(RObject::Raw(src)) = heap.object(con) {
        decode(src)?.0
    } else {
        with_conn(heap, con, |s| {
            s.begin_read();
            let (value, used) = decode(s.remaining(&window))?;
            s.cursor += used;
            Ok::<_, EvalError>(value)
        })
        .ok_or(EvalError::TypeError("invalid connection"))??
    };
    if let Some(message) = warning {
        signal_warning(heap, interner, message, caller)?;
    }
    Ok(heap.alloc(value))
}
