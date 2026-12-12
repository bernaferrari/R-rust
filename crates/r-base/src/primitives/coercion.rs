use super::*;

/// GNU builtin.c::asVecSize reads one element. A negative result is
/// interpreted by the caller (readLines accepts it, rowSums does not).
pub(super) fn vector_size(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> Result<i64, RSignal> {
    use r_core::object::{AltrepLogicalType, NA_INTEGER};
    let Some(object) = heap.object(value) else {
        return Ok(-999);
    };
    if matches!(object, RObject::Integer(_))
        || matches!(object, RObject::Altrep(p) if p.logical_type() == AltrepLogicalType::Integer)
    {
        return match r_core::altrep::int_elt(object, 0) {
            Some(NA_INTEGER) => Err(EvalError::TypeError("vector size cannot be NA").into()),
            Some(size) => Ok(i64::from(size)),
            None => Ok(-999),
        };
    }
    let size = match object {
        RObject::String(v) if !v.is_empty() => {
            let text = numeric_text(interner.string_text(v[0]));
            if text == "\0NA" || text.is_empty() {
                f64::NAN
            } else if let Some(size) = parse_gnu_double(text) {
                size
            } else {
                numeric_warning(heap, interner, "NAs introduced by coercion", caller_env)?;
                f64::NAN
            }
        }
        _ => match r_core::altrep::real_elt(object, 0) {
            Some(size) => size,
            None => return Ok(-999),
        },
    };
    if size.is_nan() {
        return Err(EvalError::TypeError("vector size cannot be NA/NaN").into());
    }
    if size.is_infinite() {
        return Err(EvalError::TypeError("vector size cannot be infinite").into());
    }
    if size > 4_503_599_627_370_496.0 {
        return Err(EvalError::TypeError("vector size specified is too large").into());
    }
    Ok(size as i64)
}

pub(super) use r_core::prim::scalar_as_logical;

pub(super) fn as_character_factor_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    call: ValueId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_internal_args(heap, interner, args, caller_env)?;
    let &[value] = operands.as_slice() else {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to .Internal(asCharacterFactor) which requires 1",
            operands.len()
        ))
        .into());
    };
    if let Err(error) = check_primitive_arg_names(heap, interner, AS_CHARACTER, args) {
        r_core::eval::set_error_call(heap, interner, call);
        return Err(error);
    }
    if !is_factor(heap, interner, value) {
        return Err(EvalError::TypeError("attempting to coerce non-factor").into());
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let value = materialize_operand(heap, value)?;
    factor_labels(heap, interner, value)
}

// Both direct factor calls and native coercions reject invalid level
// codes. The output has no dimensions, names or factor attributes.
pub(super) fn factor_labels(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let malformed = || EvalError::TypeError("malformed factor");
    let Some(RObject::String(levels)) =
        get_attrib(heap, interner, value, "levels").and_then(|id| heap.object(id))
    else {
        return Err(malformed().into());
    };
    let Some(RObject::Integer(codes)) = heap.object(value) else {
        return Err(malformed().into());
    };
    let na = interner.intern_string("\0NA");
    heap.check_allocation(codes.len(), size_of::<r_core::intern::InternedStr>())?;
    let mut labels = Vec::with_capacity(codes.len());
    for &code in codes {
        labels.push(if code == r_core::object::NA_INTEGER {
            na
        } else {
            if code < 1 {
                return Err(malformed().into());
            }
            *levels.get(code as usize - 1).ok_or_else(malformed)?
        });
    }
    Ok(heap.alloc(RObject::String(labels)))
}

pub(super) fn copy_shallow_attributes(heap: &mut Heap, source: ValueId, target: ValueId) {
    let attrib = heap
        .get(source)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = attrib;
    }
}

pub(super) fn scalar_logical_value(heap: &Heap, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) != 0,
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(0) != 0,
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(0.0) != 0.0,
        _ => false,
    }
}

pub(super) fn matrix_rows_cols(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<(usize, usize)> {
    let dim = get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim) {
        Some(RObject::Integer(values)) if values.len() == 2 => {
            Some((values[0].max(0) as usize, values[1].max(0) as usize))
        }
        Some(RObject::Real(values)) if values.len() == 2 => {
            Some((values[0].max(0.0) as usize, values[1].max(0.0) as usize))
        }
        _ => None,
    }
}

pub(super) fn first_as_logical(heap: &Heap, value: ValueId) -> Option<i32> {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied(),
        Some(RObject::Integer(values)) => values.first().copied(),
        Some(RObject::Real(values)) => values.first().map(|x| {
            if x.is_nan() {
                r_core::object::NA_INTEGER
            } else if *x == 0.0 {
                0
            } else {
                1
            }
        }),
        _ => None,
    }
}

pub(super) fn first_as_integer(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Integer(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Logical(values)) => values
            .first()
            .copied()
            .unwrap_or(r_core::object::NA_INTEGER),
        Some(RObject::Real(values)) => values
            .first()
            .map(|x| {
                if x.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    *x as i32
                }
            })
            .unwrap_or(r_core::object::NA_INTEGER),
        _ => r_core::object::NA_INTEGER,
    }
}

pub(super) fn numeric_as_complex(
    heap: &Heap,
    value: ValueId,
) -> Option<Vec<r_core::object::RComplex>> {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    match heap.object(value) {
        Some(RObject::Complex(values)) => Some(values.clone()),
        Some(RObject::Real(values)) => Some(
            values
                .iter()
                .map(|&r| r_core::object::RComplex { r, i: 0.0 })
                .collect(),
        ),
        Some(RObject::Integer(values)) => Some(
            values
                .iter()
                .map(|&x| {
                    if x == r_core::object::NA_INTEGER {
                        r_core::object::RComplex { r: na, i: 0.0 }
                    } else {
                        r_core::object::RComplex {
                            r: x as f64,
                            i: 0.0,
                        }
                    }
                })
                .collect(),
        ),
        Some(RObject::Logical(values)) => Some(
            values
                .iter()
                .map(|&x| {
                    if x == r_core::object::NA_INTEGER {
                        r_core::object::RComplex { r: na, i: 0.0 }
                    } else {
                        r_core::object::RComplex {
                            r: x as f64,
                            i: 0.0,
                        }
                    }
                })
                .collect(),
        ),
        _ => None,
    }
}

pub(super) fn integer_dim_vector(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<Vec<i32>> {
    let dim = get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        _ => None,
    }
}

pub(super) fn complex_output(heap: &mut Heap, source: ValueId, data: &[f64]) -> ValueId {
    let values: Vec<r_core::object::RComplex> = data
        .chunks(2)
        .map(|z| r_core::object::RComplex { r: z[0], i: z[1] })
        .collect();
    let out = heap.alloc(RObject::Complex(values));
    copy_shallow_attributes(heap, source, out);
    out
}

/// `as.logical(x)` — numeric nonzero is true, NA propagates, strings parse
/// the T/F/TRUE/FALSE spellings exactly as GNU.
pub fn coerce_logical(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let value = atomic_source(heap, interner, value, "logical")?;
    let out: Vec<i32> = match heap.object(value) {
        _ if value == ValueId::NIL => Vec::new(),
        Some(RObject::Logical(values)) => values.clone(),
        Some(RObject::Integer(values)) => values
            .iter()
            .map(|&v| if v == i32::MIN { v } else { i32::from(v != 0) })
            .collect(),
        Some(RObject::Real(values)) => values
            .iter()
            .map(|v| {
                if v.is_nan() {
                    r_core::object::NA_INTEGER
                } else if *v != 0.0 {
                    1
                } else {
                    0
                }
            })
            .collect(),
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| match interner.string_text(*v) {
                "TRUE" | "T" | "True" | "true" => 1,
                "FALSE" | "F" | "False" | "false" => 0,
                _ => r_core::object::NA_INTEGER,
            })
            .collect(),
        Some(RObject::Raw(values)) => values.iter().map(|v| if *v == 0 { 0 } else { 1 }).collect(),
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|z| {
                if z.r.is_nan() || z.i.is_nan() {
                    r_core::object::NA_INTEGER
                } else if z.r != 0.0 || z.i != 0.0 {
                    1
                } else {
                    0
                }
            })
            .collect(),
        Some(RObject::List(_) | RObject::Expression(_)) => numeric_list(
            heap,
            interner,
            value,
            "logical",
            i32::MIN,
            |heap, interner, id| {
                // List elements are coerced as scalars. A nested
                // list is not itself a logical vector, even at length one.
                Ok(match scalar_as_logical(heap, interner, id) {
                    0 => 0,
                    r_core::object::NA_INTEGER => r_core::object::NA_INTEGER,
                    _ => 1,
                })
            },
        )?,
        _ => return Err(EvalError::TypeError("cannot coerce to logical").into()),
    };
    Ok(heap.alloc(RObject::Logical(out)))
}

/// coerceVectorList preserves each scalar CHARSXP, including its
/// encoding and bytes. Only non-strings need a fresh deparse buffer.
fn list_character_element(
    control: u32,
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<r_core::intern::InternedStr, EvalError> {
    if let Some(RObject::String(values)) = heap.object(value)
        && let [text] = values.as_slice()
    {
        return Ok(*text);
    }
    let text =
        r_core::print::try_deparse_with_width_control(heap, interner, value, true, 500, control)?;
    interner.intern_owned_text(heap, text)
}

// STRSXP payloads use the heap's eight-byte accounting per label. Admit
// the complete result before inspecting any deferred elements.
pub(super) fn label_buffer(
    heap: &mut Heap,
    len: usize,
) -> Result<
    (
        Vec<r_core::intern::InternedStr>,
        r_core::heap::DiagnosticCharge,
    ),
    EvalError,
> {
    let bytes = len
        .checked_mul(8)
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    let reservation = heap.reserve_diagnostic(bytes)?;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok((out, reservation))
}

/// GNU's character coercion — integers and logicals render as decimal and
/// TRUE/FALSE exactly as paste does, real NA becomes the sentinel.
pub fn coerce_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    // Validate the complete spine without retaining a second vector of
    // cell IDs. The heap is read-only throughout both passes. No acyclic
    // chain can contain more cells than the live heap.
    if matches!(
        heap.object(value),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        let mut cursor = value;
        let mut len = 0;
        while let Some(RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. }) =
            heap.object(cursor)
        {
            if len == heap.live_object_count() {
                return Err(EvalError::TypeError("cannot coerce a cyclic pairlist").into());
            }
            len += 1;
            cursor = *cdr;
        }
        let (mut out, reservation) = label_buffer(heap, len)?;
        cursor = value;
        while let Some(RObject::Pairlist { car, cdr, .. } | RObject::Language { car, cdr, .. }) =
            heap.object(cursor)
        {
            let (car, next) = (*car, *cdr);
            // A call head is printed without argument-position backticks.
            let label = if cursor == value
                && matches!(heap.object(value), Some(RObject::Language { .. }))
                && let Some(RObject::Symbol { name, .. }) = heap.object(car)
            {
                let name = interner.symbol_name(*name);
                heap.check_allocation(name.len(), 1)?;
                let text = name.to_owned();
                interner.intern_owned_text(heap, text)?
            } else {
                list_character_element(0, heap, interner, car)?
            };
            cursor = next;
            out.push(label);
        }
        drop(reservation);
        return Ok(heap.alloc(RObject::String(out)));
    }
    // octmode-classed integers render their octal digits exactly as
    // as.character.octmode — no leading zeros.
    if get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "octmode"))
            }
            _ => None,
        })
        .unwrap_or(false)
        && let Some(RObject::Integer(vals)) = heap.object(value)
    {
        let out: Vec<r_core::intern::InternedStr> = vals
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&format!("{:o}", v))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    if is_factor(heap, interner, value) {
        return factor_labels(heap, interner, value);
    }
    // Symbols coerce to their print name exactly as as.character of a
    // name object does in GNU.
    if let Some(RObject::Symbol { name, .. }) = heap.object(value) {
        heap.check_allocation(1, 8)?;
        let label = interner.symbol_print_name(*name);
        return Ok(heap.alloc(RObject::String(vec![label])));
    }
    // POSIXct-classed input renders the datetime exactly as
    // as.character.POSIXct — no timezone suffix.
    if is_posixct_classed(heap, interner, value) {
        let secs = numeric_vector(heap, value);
        let out: Vec<r_core::intern::InternedStr> = secs
            .iter()
            .map(|&s| {
                if s.is_nan() {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::civil::format_iso_datetime(s as i64))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    // Date-classed input renders ISO exactly as as.character.Date.
    if is_date_classed(heap, interner, value) {
        let days = numeric_vector(heap, value);
        let out: Vec<r_core::intern::InternedStr> = days
            .iter()
            .map(|&d| {
                if d.is_nan() {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&r_core::civil::format_iso(d as i64))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    coerce_character_storage(heap, interner, value)
}

/// graphics/src/plot.c coerces ordinary annotation vectors to character
/// after as.graphicsAnnot has handled class dispatch. Keep language objects
/// intact for plotmath, and distinguish NULL (one missing label) from an
/// empty character vector.
pub(super) fn graphics_annotation(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let value = materialize_operand(heap, value)?;
    match heap.object(value) {
        _ if value == ValueId::NIL => {
            Ok(heap.alloc(RObject::String(vec![interner.intern_string("\0NA")])))
        }
        Some(
            RObject::String(_)
            | RObject::Expression(_)
            | RObject::Language { .. }
            | RObject::Symbol { .. },
        ) => Ok(value),
        Some(RObject::Pairlist { .. }) => {
            let roots = heap.eval.eval_roots.frame();
            let list = roots.protect(as_list_value(heap, interner, value)?);
            coerce_character_storage(heap, interner, list)
        }
        object
            if value == ValueId::EMPTY_ENV
                || matches!(object, Some(RObject::Environment { .. })) =>
        {
            Err(EvalError::TypeError("environments cannot be coerced to other types").into())
        }
        Some(
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::Raw(_)
            | RObject::List(_),
        ) => coerce_character_storage(heap, interner, value),
        object => {
            let source = if matches!(object, Some(RObject::Primitive(id)) if id.is_special()) {
                "special"
            } else {
                r_core::prim::type_name(heap, value)
            };
            Err(EvalError::Condition(format!(
                "cannot coerce type '{source}' to vector of type 'character'"
            ))
            .into())
        }
    }
}

pub(super) fn coerce_character_storage(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    let labels = character_labels(heap, interner, value)?;
    Ok(heap.alloc(RObject::String(labels)))
}

/// Both paste and character coercion need these labels. Return the
/// buffer directly so paste can reuse it without a second allocation.
pub(super) fn character_labels(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    // Character coercion uses DBL_DIG precision. Preserve NA as a
    // missing string until an output operation explicitly renders it.
    // GNU records the active formatting options at coercion time, including
    // when the returned character vector is first read after options change.
    if let Some(body @ (RObject::Real(_) | RObject::Complex(_))) = heap.object(value) {
        let scipen = lookup_option(heap, interner, "scipen")
            .and_then(|id| match heap.object(id) {
                Some(RObject::Integer(v)) => v.first().copied(),
                Some(RObject::Real(v)) => v
                    .first()
                    .copied()
                    .filter(|v| v.is_finite())
                    .map(|v| v as i32),
                _ => None,
            })
            .filter(|&v| v != r_core::object::NA_INTEGER)
            .unwrap_or(0);
        let out_dec =
            lookup_option(heap, interner, "OutDec").and_then(|opt| match heap.object(opt) {
                Some(RObject::String(s)) if !s.is_empty() => {
                    let text = interner.string_text(s[0]);
                    (!text.is_empty() && text != ".").then(|| text.to_owned())
                }
                _ => None,
            });
        let mut intern = |text: Option<String>| {
            let Some(mut text) = text else {
                return interner.intern_string("\0NA");
            };
            if let Some(dec) = &out_dec {
                text = text.replace('.', dec);
            }
            interner.intern_string(&text)
        };
        let out = match body {
            RObject::Real(values) => values
                .iter()
                .map(|&x| {
                    intern(
                        (!r_core::object::is_na_real(x))
                            .then(|| r_core::print::format_real_scalar_with_scipen(x, 15, scipen)),
                    )
                })
                .collect(),
            RObject::Complex(values) => values
                .iter()
                .map(|&z| {
                    intern(
                        (!r_core::object::is_na_real(z.r) && !r_core::object::is_na_real(z.i))
                            .then(|| {
                                r_core::print::format_complex_scalar_with_scipen(z, 15, scipen)
                            }),
                    )
                })
                .collect(),
            _ => unreachable!(),
        };
        return Ok(out);
    }
    let out: Vec<r_core::intern::InternedStr> = match heap.object(value) {
        Some(RObject::String(values)) => values.clone(),
        Some(RObject::Integer(values)) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(&v.to_string())
                }
            })
            .collect(),
        // GNU's logical lattice exactly — the TRUE/FALSE character
        // arrangement rather than the integer coding.
        Some(RObject::Logical(values)) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    interner.intern_string(if v != 0 { "TRUE" } else { "FALSE" })
                }
            })
            .collect(),
        // Raw renders as hex pairs exactly as GNU's as.character.raw.
        Some(RObject::Raw(values)) => values
            .iter()
            .map(|&v| interner.intern_string(&format!("{v:02x}")))
            .collect(),
        // Lists and expressions produce one string per top-level
        // element, retaining names in nested calls and atomic vectors.
        Some(RObject::List(items) | RObject::Expression(items)) => {
            let len = items.len();
            let (mut gathered, reservation) = label_buffer(heap, len)?;
            for index in 0..len {
                let Some(RObject::List(items) | RObject::Expression(items)) = heap.object(value)
                else {
                    return Err(EvalError::TypeError("invalid list").into());
                };
                let item = items[index];
                gathered.push(list_character_element(
                    r_core::print::NICE_NAMES,
                    heap,
                    interner,
                    item,
                )?);
            }
            drop(reservation);
            gathered
        }
        _ => Vec::new(),
    };
    Ok(out)
}

// GNU accepts trailing wide spaces, but C numeric conversion itself
// consumes only leading ASCII whitespace. Nonbreaking spaces are data.
fn numeric_text(text: &str) -> &str {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}')
    })
}

pub(super) fn complex_from_text(text: &str, invalid: &mut bool) -> r_core::object::RComplex {
    use r_core::object::{NA_REAL_BITS, RComplex};
    use r_core::support::number_parse::parse_number;
    let na = f64::from_bits(NA_REAL_BITS);
    let text = numeric_text(text);
    if text != "\0NA" && !text.is_empty() {
        let bytes = text.as_bytes();
        let first = parse_number(bytes, b'.', false, 0);
        let rest = &bytes[first.consumed..];
        match rest {
            [] => {
                return RComplex {
                    r: first.value,
                    i: 0.0,
                };
            }
            // A lone i retains the rejected prefix's quiet NA payload.
            b"i" => {
                return RComplex {
                    r: 0.0,
                    i: first.value,
                };
            }
            [b'+' | b'-', ..] if first.consumed > 0 => {
                let second = parse_number(rest, b'.', false, 0);
                if &rest[second.consumed..] == b"i" {
                    return RComplex {
                        r: first.value,
                        i: second.value,
                    };
                }
            }
            _ => {}
        }
        *invalid = true;
    }
    RComplex { r: na, i: na }
}

/// Preserve the original source type in diagnostics before flattening a
/// pairlist. Calls are language objects even though they share its storage.
fn atomic_source(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target: &str,
) -> EvalResult {
    Ok(match heap.object(value) {
        Some(RObject::Language { .. }) => {
            return Err(EvalError::Condition(format!(
                "'language' object cannot be coerced to type '{target}'"
            ))
            .into());
        }
        Some(RObject::Pairlist { .. }) => {
            let list = as_list_value(heap, interner, value)?;
            if let Some(RObject::List(items)) = heap.object(list)
                && !items.iter().all(|&id| {
                    matches!(
                        heap.object(id).and_then(r_core::altrep::vector_len),
                        Some(0 | 1)
                    )
                })
            {
                let source = types::type_name(heap, value);
                return Err(EvalError::Condition(format!(
                    "'{source}' object cannot be coerced to type '{target}'"
                ))
                .into());
            }
            list
        }
        _ if value != ValueId::NIL && vector_length(heap, value).is_none() => {
            let source = types::type_name(heap, value);
            return Err(EvalError::Condition(format!(
                "cannot coerce type '{source}' to vector of type '{target}'"
            ))
            .into());
        }
        _ => value,
    })
}

/// coerceVectorList validates every element before converting any of
/// them. Each scalar conversion can call an R warning handler, so keep
/// the list rooted and release the borrow before delivering the warning.
fn numeric_list<T: Copy>(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    target: &str,
    missing: T,
    mut convert: impl FnMut(&mut Heap, &mut SymbolInterner, ValueId) -> Result<T, RSignal>,
) -> Result<Vec<T>, RSignal> {
    let incompatible = || {
        EvalError::Condition(format!(
            "'list' object cannot be coerced to type '{target}'"
        ))
    };
    let Some(RObject::List(items)) = heap.object(value) else {
        return Err(incompatible().into());
    };
    if !items.iter().all(|&id| {
        matches!(
            heap.object(id).and_then(r_core::altrep::vector_len),
            Some(0 | 1)
        )
    }) {
        return Err(incompatible().into());
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let count = items.len();
    heap.check_allocation(count, size_of::<T>())?;
    let mut values = Vec::with_capacity(count);
    for i in 0..count {
        let Some(RObject::List(items)) = heap.object(value) else {
            return Err(incompatible().into());
        };
        let id = items.get(i).copied().ok_or_else(incompatible)?;
        let body = heap.object(id);
        let scalar = match body.and_then(r_core::altrep::vector_len) {
            Some(0) => missing,
            Some(1) if matches!(body, Some(RObject::List(_) | RObject::Expression(_))) => missing,
            Some(1) => {
                r_core::prim::materialize_operand(heap, id)?;
                if vector_length(heap, id) != Some(1) {
                    return Err(incompatible().into());
                }
                convert(heap, interner, id)?
            }
            _ => return Err(incompatible().into()),
        };
        values.push(scalar);
    }
    Ok(values)
}

fn numeric_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    message: &str,
    env: ValueId,
) -> Result<(), RSignal> {
    // GNU's as.vector closure and replacement context are visible to
    // conditionCall. Other primitive coercions inherit the caller's frame.
    let current = heap.eval.primitive_call;
    let call = if let Some((setter, assignment)) = heap.eval.replacement_call
        && setter == current
    {
        assignment
    } else if let Some(RObject::Language { car, .. }) = heap.object(current)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
        && interner.symbol_name(*name) == "as.vector"
    {
        current
    } else {
        ValueId::NIL
    };
    signal_warning_with_call(heap, interner, message, env, call)
}

pub(super) fn coerce_complex(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = atomic_source(heap, interner, value, "complex")?;
    if matches!(
        heap.object(value),
        Some(RObject::List(_) | RObject::Expression(_))
    ) {
        let na = f64::from_bits(r_core::object::NA_REAL_BITS);
        let missing = r_core::object::RComplex { r: na, i: na };
        let vals = numeric_list(
            heap,
            interner,
            value,
            "complex",
            missing,
            |heap, interner, id| {
                if matches!(heap.object(id), Some(RObject::Raw(_))) {
                    return Err(
                        EvalError::TypeError("unimplemented type 'raw' in 'asComplex'\n").into(),
                    );
                }
                let mut invalid = false;
                let vals =
                    super::arithmetic::as_complex_vec_checked(heap, interner, id, &mut invalid)?;
                if invalid {
                    numeric_warning(heap, interner, "NAs introduced by coercion", caller_env)?;
                }
                Ok(vals.first().copied().unwrap_or(missing))
            },
        )?;
        return Ok(heap.alloc(RObject::Complex(vals)));
    }
    let mut invalid = false;
    let vals = super::arithmetic::as_complex_vec_checked(heap, interner, value, &mut invalid)?;
    if invalid {
        numeric_warning(heap, interner, "NAs introduced by coercion", caller_env)?;
    }
    Ok(heap.alloc(RObject::Complex(vals)))
}

/// as.integer coercion — GNU's IntegerFromReal/Complex/String lattice exactly:
/// NaN collapses to NA silently, magnitudes at or beyond INT_MAX+1 (and any
/// value at or below INT_MIN, which is NA_integer_ itself) collapse with the
/// integer-range warning, unparseable strings with the plain coercion
/// warning, nonzero imaginary parts with the imaginary-discarded warning.
/// The warn bits accumulate across elements exactly as GNU's warn mask
/// arranges, so one warning per class fires per coercion call regardless
/// of how many elements trip it.
pub fn coerce_integer(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    coerce_integer_at(heap, interner, value, caller_env, None)
}

/// Native implementations of R methods can supply the call that GNU
/// would expose to warning handlers during integer coercion.
pub(super) fn coerce_integer_at(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
    call: Option<ValueId>,
) -> EvalResult {
    let value = atomic_source(heap, interner, value, "integer")?;
    let values = integer_values(heap, interner, value, caller_env, "integer", call)?;
    Ok(heap.alloc(RObject::Integer(values)))
}

fn integer_values(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
    target: &str,
    call: Option<ValueId>,
) -> Result<Vec<i32>, RSignal> {
    const WARN_NA: u32 = 1;
    const WARN_INT_NA: u32 = 2;
    const WARN_IMAG: u32 = 4;
    let emit_warnings =
        |heap: &mut Heap, interner: &mut SymbolInterner, warn: u32| -> Result<(), RSignal> {
            // CoercionWarning's emission order exactly: the plain coercion warning
            // first, integer-range second, imaginary parts last.
            for (flag, text) in [
                (WARN_NA, "NAs introduced by coercion"),
                (WARN_INT_NA, "NAs introduced by coercion to integer range"),
                (WARN_IMAG, "imaginary parts discarded in coercion"),
            ] {
                if warn & flag == 0 {
                    continue;
                }
                if let Some(call) = call {
                    signal_warning_with_call(heap, interner, text, caller_env, call)?;
                } else {
                    numeric_warning(heap, interner, text, caller_env)?;
                }
            }
            Ok(())
        };
    let mut warn: u32 = 0;
    // GNU tests the untruncated magnitude exactly as IntegerFromReal arranges:
    // 2147483647.99 stays in range and truncates in, while 2147483648.0 and
    // every infinity collapses — ISNAN answers before the range probe so
    // NaN never warns.
    let double_to_int = |v: f64, warn: &mut u32| -> i32 {
        if v.is_nan() {
            return r_core::object::NA_INTEGER;
        }
        if v >= 2147483648.0 || v <= -2147483648.0 {
            *warn |= WARN_INT_NA;
            return r_core::object::NA_INTEGER;
        }
        v.trunc() as i32
    };
    let string_to_int = |interner: &SymbolInterner, v, warn: &mut u32| {
        let text = numeric_text(interner.string_text(v));
        if text == "\0NA" || text.is_empty() {
            return r_core::object::NA_INTEGER;
        }
        match parse_gnu_double(text) {
            // IntegerFromString casts a parsed NaN without warning.
            // The pinned arm64 build returns zero, unlike an input NA.
            Some(x) if x.is_nan() => {
                if cfg!(target_arch = "x86_64") {
                    r_core::object::NA_INTEGER
                } else {
                    0
                }
            }
            Some(x) => double_to_int(x, warn),
            _ => {
                *warn |= WARN_NA;
                r_core::object::NA_INTEGER
            }
        }
    };
    let complex_to_int = |z: r_core::object::RComplex, warn: &mut u32| {
        if z.r.is_nan() || z.i.is_nan() {
            return r_core::object::NA_INTEGER;
        }
        let n = double_to_int(z.r, warn);
        if n != r_core::object::NA_INTEGER && z.i != 0.0 {
            *warn |= WARN_IMAG;
        }
        n
    };
    let out: Vec<i32> = match heap.object(value) {
        Some(RObject::Integer(values) | RObject::Logical(values)) => values.clone(),
        Some(RObject::Real(values)) => values
            .iter()
            .map(|v| double_to_int(*v, &mut warn))
            .collect(),
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| string_to_int(interner, *v, &mut warn))
            .collect(),
        Some(RObject::Raw(values)) => values.iter().map(|v| *v as i32).collect(),
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|z| complex_to_int(*z, &mut warn))
            .collect(),
        Some(RObject::List(_) | RObject::Expression(_)) => numeric_list(
            heap,
            interner,
            value,
            target,
            r_core::object::NA_INTEGER,
            |heap, interner, id| {
                let mut warn = 0;
                let val = match heap.object(id) {
                    Some(RObject::Integer(v) | RObject::Logical(v)) => v[0],
                    Some(RObject::Real(v)) => double_to_int(v[0], &mut warn),
                    Some(RObject::Complex(v)) => complex_to_int(v[0], &mut warn),
                    Some(RObject::String(v)) => string_to_int(interner, v[0], &mut warn),
                    Some(RObject::Raw(v)) => i32::from(v[0]),
                    _ => r_core::object::NA_INTEGER,
                };
                emit_warnings(heap, interner, warn)?;
                Ok(val)
            },
        )?,
        _ => Vec::new(),
    };
    emit_warnings(heap, interner, warn)?;
    Ok(out)
}

/// as.numeric/as.double coercion — the real lattice exactly as GNU: logical
/// and integer lift directly, strings parse with NA fallback.
pub fn coerce_real(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId) -> EvalResult {
    coerce_double(heap, interner, value, None)
}

pub(super) fn coerce_double(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: Option<ValueId>,
) -> EvalResult {
    let value = atomic_source(heap, interner, value, "double")?;
    let mut invalid = false;
    let mut imaginary = false;
    if let Some(result) = heap.widen_known_sequence(value)? {
        return Ok(result);
    }
    let out: Vec<f64> = match heap.object(value) {
        Some(RObject::Real(values)) => values.clone(),
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => values
            .iter()
            .map(|v| {
                if *v == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    *v as f64
                }
            })
            .collect(),
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| {
                let text = numeric_text(interner.string_text(*v));
                if text == "\0NA" || text.is_empty() {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    parse_gnu_double(text).unwrap_or_else(|| {
                        invalid = true;
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    })
                }
            })
            .collect(),
        Some(RObject::Raw(values)) => values.iter().map(|v| *v as f64).collect(),
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|z| {
                if z.r.is_nan() || z.i.is_nan() {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    imaginary |= z.i != 0.0;
                    z.r
                }
            })
            .collect(),
        Some(RObject::List(_) | RObject::Expression(_)) => {
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            numeric_list(heap, interner, value, "double", na, |heap, interner, id| {
                if matches!(heap.object(id), Some(RObject::Raw(_))) {
                    return Err(
                        EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into(),
                    );
                }
                let entries = coerce_double(heap, interner, id, caller_env)?;
                match heap.object(entries) {
                    Some(RObject::Real(v)) => Ok(v.first().copied().unwrap_or(na)),
                    _ => Ok(na),
                }
            })?
        }
        _ => Vec::new(),
    };
    if let Some(env) = caller_env {
        if invalid {
            numeric_warning(heap, interner, "NAs introduced by coercion", env)?;
        }
        if imaginary {
            numeric_warning(heap, interner, "imaginary parts discarded in coercion", env)?;
        }
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// Allocate cells back into an atomic vector when homogeneous — the
/// inverse of sequence_elements exactly as expand.grid's output shape.
pub fn alloc_homogeneous(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    cells: Vec<RObject>,
) -> ValueId {
    let _ = interner;
    let mut reals: Vec<f64> = Vec::new();
    let mut ints: Vec<i32> = Vec::new();
    let mut strings: Vec<r_core::intern::InternedStr> = Vec::new();
    let mut logicals: Vec<i32> = Vec::new();
    let mut mode = 0u8;
    for (index, cell) in cells.iter().enumerate() {
        match cell {
            RObject::Real(v) if v.len() == 1 => {
                if index == 0 {
                    mode = 1;
                }
                reals.push(v[0]);
            }
            RObject::Integer(v) if v.len() == 1 => {
                if index == 0 {
                    mode = 2;
                }
                ints.push(v[0]);
            }
            RObject::String(v) if v.len() == 1 => {
                if index == 0 {
                    mode = 3;
                }
                strings.push(v[0]);
            }
            RObject::Logical(v) if v.len() == 1 => {
                if index == 0 {
                    mode = 4;
                }
                logicals.push(v[0]);
            }
            _ => {
                let mut ids: Vec<ValueId> = Vec::with_capacity(cells.len());
                for cell in cells.iter() {
                    ids.push(heap.alloc(cell.clone()));
                }
                return heap.alloc(RObject::List(ids));
            }
        }
    }
    match mode {
        1 => heap.alloc(RObject::Real(reals)),
        2 => heap.alloc(RObject::Integer(ints)),
        3 => heap.alloc(RObject::String(strings)),
        4 => heap.alloc(RObject::Logical(logicals)),
        _ => heap.alloc(RObject::List(Vec::new())),
    }
}

/// Gather single-element extraction results into the unified vector the
/// slice represents — the highest lattice rank deciding storage exactly
/// as c() unification arranges.
pub fn unify_slice_elements(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    elements: Vec<ValueId>,
) -> ValueId {
    let mut rank = 0u8;
    for v in &elements {
        rank = rank.max(match heap.object(*v) {
            Some(RObject::Logical(_)) => 1,
            Some(RObject::Integer(_)) => 2,
            Some(RObject::Real(_)) => 3,
            Some(RObject::Complex(_)) => 4,
            Some(RObject::String(_)) => 5,
            _ => 0,
        });
    }
    match rank {
        5 => {
            let mut out = Vec::with_capacity(elements.len());
            for v in &elements {
                match heap.object(*v) {
                    Some(RObject::String(vals)) => out.push(
                        vals.first()
                            .copied()
                            .unwrap_or_else(|| interner.intern_string("")),
                    ),
                    _ => out.push(interner.intern_string("NA")),
                }
            }
            heap.alloc(RObject::String(out))
        }
        4 => {
            let mut out = Vec::with_capacity(elements.len());
            for v in &elements {
                let cx = as_complex_vec(heap, interner, *v).unwrap_or_default();
                out.push(
                    cx.first()
                        .copied()
                        .unwrap_or(r_core::object::RComplex { r: 0.0, i: 0.0 }),
                );
            }
            heap.alloc(RObject::Complex(out))
        }
        3 => {
            let mut out = Vec::with_capacity(elements.len());
            for v in &elements {
                let rs = reals_of_value(heap, *v).unwrap_or_default();
                out.push(
                    rs.first()
                        .copied()
                        .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS)),
                );
            }
            heap.alloc(RObject::Real(out))
        }
        2 | 1 => {
            let mut out = Vec::with_capacity(elements.len());
            for v in &elements {
                match heap.object(*v) {
                    Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                        out.push(vals.first().copied().unwrap_or(r_core::object::NA_INTEGER))
                    }
                    _ => out.push(r_core::object::NA_INTEGER),
                }
            }
            if rank == 1 {
                heap.alloc(RObject::Logical(out))
            } else {
                heap.alloc(RObject::Integer(out))
            }
        }
        _ => heap.alloc(RObject::Logical(Vec::new())),
    }
}

/// Admit the entire expansion before allocating the first scalar. Heap::alloc
/// records pressure, but the evaluator cannot check it inside this loop.
pub(super) fn scalar_items(
    heap: &mut Heap,
    source: ValueId,
    named: bool,
) -> Result<Vec<ValueId>, RSignal> {
    let len = vector_length(heap, source).unwrap_or(0);
    // copy_with_attrib creates a symbol, an attribute cell and a second list.
    let nodes = len.saturating_add(if named { 4 } else { 1 });
    if heap
        .limits
        .node_cap
        .is_some_and(|cap| nodes > cap.saturating_sub(heap.live_count()))
    {
        return Err(EvalError::Condition("arena node limit exceeded".into()).into());
    }
    if let Some(body) = heap.object(source) {
        let scalars = match body {
            // extract_element_at reads compact integer providers directly.
            RObject::Altrep(_) => len.saturating_mul(size_of::<i32>()),
            _ => r_core::heap::payload_estimate(body),
        };
        let handles = len
            .saturating_mul(size_of::<ValueId>())
            .saturating_mul(if named { 2 } else { 1 });
        heap.check_allocation(scalars.saturating_add(handles), 1)?;
    }
    heap.check_numerical_limits()?;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for index in 0..len {
        if index % 1024 == 1023 {
            heap.check_numerical_limits()?;
        }
        out.push(subset::extract_element_at(heap, source, index)?);
    }
    Ok(out)
}

pub(super) fn as_list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    as_list_value(heap, interner, operands[0])
}

pub(super) fn as_list_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    v: ValueId,
) -> EvalResult {
    if heap.is_dots(v) {
        return Err(
            EvalError::TypeError("cannot coerce type '...' to vector of type 'list'").into(),
        );
    }
    // Language and pairlist chains flatten to their node cars with
    // names carried from the tags exactly as GNU's as.list; lists
    // pass through and atomic vectors become element lists.
    let mut items: Vec<ValueId> = Vec::new();
    let mut names = Vec::new();
    let mut is_chain = false;
    if matches!(
        heap.object(v),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        let len = attributes::names_target_length(heap, v)?;
        heap.check_allocation(len, 24)?;
        items
            .try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        names
            .try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    }
    let mut cursor = v;
    loop {
        let triple = match heap.object(cursor) {
            Some(RObject::Language { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        match triple {
            Some((car, cdr, tag)) => {
                is_chain = true;
                // Missing slots canonicalize to GNU's empty-name
                // missing symbol exactly as formals() reports them
                // — one representation for the missing argument
                // across every conversion path.
                let car = if car == ValueId::MISSING {
                    let empty = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol {
                        name: empty,
                        value: ValueId::UNBOUND,
                        internal: ValueId::NIL,
                    })
                } else {
                    car
                };
                items.push(car);
                if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                    names.push(interner.symbol_print_name(*name));
                } else {
                    names.push(interner.intern_string(""));
                }
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            None => break,
        }
    }
    if is_chain {
        let result = heap.alloc(RObject::List(items));
        if names
            .iter()
            .any(|&name| !interner.string_bytes(name).is_empty())
        {
            let names_obj = heap.alloc(RObject::String(names));
            return copy_with_attrib(heap, interner, result, "names", names_obj)
                .map_err(Into::into);
        }
        return Ok(result);
    }
    // GNU's as.list.function exactly — closures and primitives
    // read as c(formals(x), list(body(x))) exactly as the method
    // arranges; primitive formals absent means the single body
    // element exactly as the NULL-body lattice arranges.
    let closure_parts = match heap.object(v) {
        Some(RObject::Closure { formals, body, .. }) => Some((*formals, *body)),
        _ => None,
    };
    if let Some((formals, body)) = closure_parts {
        let mut out: Vec<ValueId> = Vec::new();
        let mut fnames: Vec<String> = Vec::new();
        let mut cursor = formals;
        while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
            let (car, cdr, tag) = (*car, *cdr, *tag);
            let entry = if car == ValueId::MISSING {
                let empty = interner.intern_symbol("");
                heap.alloc(RObject::Symbol {
                    name: empty,
                    value: ValueId::UNBOUND,
                    internal: ValueId::NIL,
                })
            } else {
                car
            };
            out.push(entry);
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                fnames.push(interner.symbol_name(*name).to_string());
            } else {
                fnames.push(String::new());
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        out.push(body);
        fnames.push(String::new());
        let result = heap.alloc(RObject::List(out));
        if fnames.iter().any(|n| !n.is_empty()) {
            let interned: Vec<_> = fnames.iter().map(|n| interner.intern_string(n)).collect();
            let names_obj = heap.alloc(RObject::String(interned));
            return copy_with_attrib(heap, interner, result, "names", names_obj)
                .map_err(Into::into);
        }
        return Ok(result);
    }
    // GNU's as.list default exactly — a bare symbol reads as the
    // one-element list carrying the symbol itself.
    if matches!(heap.object(v), Some(RObject::Symbol { .. })) {
        return Ok(heap.alloc(RObject::List(vec![v])));
    }
    if let Some(&RObject::Primitive(builtin)) = heap.object(v) {
        // GNU's generic materialization exactly — primitives that
        // are genuine closure generics in GNU decompose into their
        // formals plus the UseMethod body exactly as the closure
        // lattice arranges; plain primitives read the NULL body.
        if builtin == AS_LIST {
            let empty = interner.intern_symbol("");
            let missing_sym = heap.alloc(RObject::Symbol {
                name: empty,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            let um = interner.intern_symbol("UseMethod");
            let um_sym = heap.alloc(RObject::Symbol {
                name: um,
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            let arg_str = heap.alloc(RObject::String(vec![interner.intern_string("as.list")]));
            let um_args = heap.alloc(RObject::Pairlist {
                car: arg_str,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            let body_call = heap.alloc(RObject::Language {
                car: um_sym,
                cdr: um_args,
                tag: ValueId::NIL,
            });
            let result = heap.alloc(RObject::List(vec![missing_sym, missing_sym, body_call]));
            let names_obj = heap.alloc(RObject::String(vec![
                interner.intern_string("x"),
                interner.intern_string("..."),
                interner.intern_string(""),
            ]));
            return copy_with_attrib(heap, interner, result, "names", names_obj)
                .map_err(Into::into);
        }
        return Ok(heap.alloc(RObject::List(vec![ValueId::NIL])));
    }
    match heap.object(v) {
        Some(RObject::List(_)) => Ok(v),
        Some(RObject::Expression(items)) => {
            heap.check_allocation(items.len(), size_of::<ValueId>())?;
            let result = heap.alloc(RObject::List(items.clone()));
            copy_shallow_attributes(heap, v, result);
            Ok(result)
        }
        _ => {
            let names = get_attrib(heap, interner, v, "names");
            let out = scalar_items(heap, v, names.is_some())?;
            let result = heap.alloc(RObject::List(out));
            if let Some(names_id) = names {
                return copy_with_attrib(heap, interner, result, "names", names_id)
                    .map_err(Into::into);
            }
            Ok(result)
        }
    }
}

/// GNU do_asatomic/do_asvector reuse unadorned vectors. An attributed
/// value needs one admitted copy; never clear metadata on the input.
pub(super) fn same_atomic(heap: &mut Heap, value: ValueId, mode: &str) -> Option<EvalResult> {
    let kind = types::type_name(heap, value);
    if !matches!(
        kind,
        "integer" | "double" | "logical" | "complex" | "raw" | "character"
    ) || !(mode == "any" || kind == mode || (mode == "numeric" && kind == "double"))
    {
        return None;
    }
    let slot = heap.get(value)?;
    if slot.attrib == ValueId::NIL && !slot.flags.s4 {
        return Some(Ok(value));
    }
    if let Err(err) = heap.check_allocation(r_core::heap::payload_estimate(&slot.body), 1) {
        return Some(Err(err.into()));
    }
    Some(Ok(strip_all_attributes(heap, value)))
}

fn vector_function(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    env: ValueId,
) -> EvalResult {
    if matches!(
        heap.object(value),
        Some(RObject::Closure { .. } | RObject::Primitive(_))
    ) {
        return Ok(value);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let mut formals = ValueId::NIL;
    let mut tail = ValueId::NIL;
    let mut body = value;
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        let n = attributes::names_target_length(heap, value)?;
        for _ in 1..n {
            let (arg, next, tag) =
                pairlist_parts(heap, body).ok_or(EvalError::TypeError("invalid pairlist"))?;
            let (car, tag) = if tag == ValueId::NIL {
                let tag = match heap.object(arg) {
                    Some(RObject::Nil | RObject::Symbol { .. }) | None => arg,
                    _ => {
                        let name = match heap.object(arg) {
                            Some(RObject::String(vals))
                                if vals
                                    .first()
                                    .is_some_and(|&id| !interner.string_bytes(id).is_empty()) =>
                            {
                                vals[0]
                            }
                            _ => {
                                let text = r_core::print::try_deparse_with_control(
                                    heap, interner, arg, 0,
                                )?;
                                interner.intern_owned_text(heap, text)?
                            }
                        };
                        let sym = attributes::install_tag(heap, interner, name, env)?;
                        heap.install_symbol_object(sym, ValueId::UNBOUND, ValueId::NIL)
                    }
                };
                (ValueId::MISSING, tag)
            } else {
                (arg, tag)
            };
            let node = heap.alloc(RObject::Pairlist {
                car,
                cdr: ValueId::NIL,
                tag,
            });
            if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(tail) {
                *cdr = node;
            } else {
                formals = roots.protect(node);
            }
            tail = node;
            body = next;
        }
        body = pairlist_parts(heap, body)
            .ok_or(EvalError::TypeError("invalid pairlist"))?
            .0;
    }
    let env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    Ok(heap.alloc(RObject::Closure { formals, body, env }))
}

pub(super) fn as_vector_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal as.vector generic probes as.vector.<class> before the
    // mode lattice, forwarding the complete original argument lattice —
    // mode included — exactly as as.vector.factor and user methods expect.
    let probe = dispatch_or_eval_probe(heap, interner, "as.vector", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(probe.promised_args);
    let first = roots.protect(probe.object);
    let raw = raw_args(heap, probe.promised_args);
    let [_, mode] = raw.as_slice() else {
        return Err(EvalError::TypeError("invalid 'mode' argument").into());
    };
    let mode = force_if_promise(heap, interner, *mode)?;
    let Some(RObject::String(mode)) = heap.object(mode) else {
        return Err(EvalError::TypeError("invalid 'mode' argument").into());
    };
    let [mode] = mode.as_slice() else {
        return Err(EvalError::TypeError("invalid 'mode' argument").into());
    };
    // Restrict matching to known spellings before any allocation based on
    // user text. str2type aliases name/symbol and numeric/double.
    let mode = match interner.string_text(*mode) {
        "integer" => "integer",
        "numeric" | "double" => "double",
        "logical" => "logical",
        "complex" => "complex",
        "character" => "character",
        "raw" => "raw",
        "list" => "list",
        "expression" => "expression",
        "symbol" | "name" => "symbol",
        "function" | "closure" => "closure",
        "pairlist" => "pairlist",
        "any" => "any",
        _ => return Err(EvalError::TypeError("invalid 'mode' argument").into()),
    };
    let first = if matches!(heap.object(first), Some(RObject::S4Object)) {
        roots.protect(
            get_attrib(heap, interner, first, ".Data")
                .or_else(|| get_attrib(heap, interner, first, ".xData"))
                .filter(|&id| id != ValueId::NIL)
                .ok_or(EvalError::TypeError(
                    "no method for coercing this S4 class to a vector",
                ))?,
        )
    } else {
        first
    };
    if let Some(result) = same_atomic(heap, first, mode) {
        return result;
    }
    if mode == "symbol" {
        return coerce_symbol(heap, interner, first, caller_env);
    }
    if mode == "closure" {
        return vector_function(heap, interner, first, caller_env);
    }
    let source = types::type_name(heap, first);
    if matches!(
        source,
        "closure" | "builtin" | "environment" | "externalptr" | "weakref"
    ) || (source == "symbol" && !matches!(mode, "character" | "expression" | "list"))
    {
        return Err(EvalError::Condition(format!(
            "cannot coerce type '{source}' to vector of type '{mode}'"
        ))
        .into());
    }
    if mode == "any" && matches!(source, "NULL" | "language" | "pairlist") {
        return Ok(first);
    }
    materialize_operand(heap, first)?;
    match mode {
        "double" => return coerce_double(heap, interner, first, Some(caller_env)),
        "raw" => return coerce_raw(heap, interner, first, caller_env),
        "integer" => return coerce_integer(heap, interner, first, caller_env),
        "complex" => return coerce_complex(heap, interner, first, caller_env),
        "logical" => return coerce_logical(heap, interner, first),
        "character" => {
            if heap
                .object(first)
                .and_then(r_core::altrep::vector_len)
                .is_some()
            {
                return coerce_character_storage(heap, interner, first);
            }
            return coerce_character(heap, interner, first);
        }
        "pairlist" if source == "language" => {
            return Err(EvalError::TypeError(
                "'language' object cannot be coerced to type 'pairlist'",
            )
            .into());
        }
        "pairlist" => return evaluation::as_pairlist_value(heap, interner, first),
        _ => {}
    }
    // GNU do_asvector keeps list/expression attributes when no storage
    // conversion is requested. The optional experiment drops all but names
    // for non-object vectors, without changing the original object.
    if matches!(
        (heap.object(first), mode),
        (Some(RObject::List(_)), "any" | "list")
            | (Some(RObject::Expression(_)), "any" | "expression")
    ) {
        let experiment = match heap.io.as_vector_experiments {
            Some(flag) => flag,
            None => {
                let flag = matches!(
                    heap.io
                        .environment_value("_R_IS_AS_VECTOR_EXPERIMENTS_")
                        .as_deref(),
                    Some("T" | "True" | "TRUE" | "true")
                );
                heap.io.as_vector_experiments = Some(flag);
                flag
            }
        };
        if !experiment || get_attrib(heap, interner, first, "class").is_some() {
            return Ok(first);
        }
        let names = get_attrib(heap, interner, first, "names");
        let bare = strip_all_attributes(heap, first);
        return if let Some(names) = names {
            copy_with_attrib(heap, interner, bare, "names", names).map_err(Into::into)
        } else {
            Ok(bare)
        };
    }
    if mode == "list" {
        return as_list_value(heap, interner, first);
    }
    if mode == "expression" {
        let items = match heap.object(first) {
            Some(RObject::Expression(items) | RObject::List(items)) => {
                heap.check_allocation(items.len(), size_of::<ValueId>())?;
                items.clone()
            }
            Some(
                RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_),
            ) => scalar_items(heap, first, false)?,
            _ => vec![first],
        };
        let result = heap.alloc(RObject::Expression(items));
        if matches!(heap.object(first), Some(RObject::List(_))) {
            copy_shallow_attributes(heap, first, result);
        }
        return Ok(result);
    }
    Err(EvalError::TypeError("invalid 'mode' argument").into())
}

pub(super) fn as_raw_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch::probe_primitive_methods(
        heap,
        interner,
        "as.raw",
        args,
        caller_env,
        Some(AS_RAW),
    )?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    if probe.argc != 1 {
        return Err(EvalError::Condition(format!(
            "{} arguments passed to 'as.raw' which requires 1",
            probe.argc
        ))
        .into());
    }
    if let Some(result) = same_atomic(heap, probe.object, "raw") {
        return result;
    }
    coerce_raw(heap, interner, probe.object, caller_env)
}

/// Raw conversion truncates through GNU's integer conversion first. Emit
/// one additional warning for the whole vector if any byte is out of range,
/// including missing integers. Neither as.raw nor as.vector keeps attributes.
pub(super) fn coerce_raw(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    materialize_operand(heap, value)?;
    if let Some(RObject::Raw(bytes)) = heap.object(value) {
        heap.check_allocation(bytes.len(), 1)?;
        return Ok(heap.alloc(RObject::Raw(bytes.clone())));
    }
    let value = roots.protect(atomic_source(heap, interner, value, "raw")?);
    heap.check_allocation(
        vector_length(heap, value).unwrap_or_default(),
        size_of::<i32>() + 1,
    )?;
    let values = integer_values(heap, interner, value, caller_env, "raw", None)?;
    let mut invalid = false;
    let bytes = values
        .into_iter()
        .map(|v| {
            u8::try_from(v).unwrap_or_else(|_| {
                invalid = true;
                0
            })
        })
        .collect();
    if invalid {
        numeric_warning(
            heap,
            interner,
            "out-of-range values treated as 0 in coercion to raw",
            caller_env,
        )?;
    }
    Ok(heap.alloc(RObject::Raw(bytes)))
}

/// as.name uses only the first atomic element. Avoid materializing a
/// character vector for the unused tail, especially on wasm.
pub(super) fn coerce_symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mode = types::type_name(heap, value);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    let text = match heap.object(value) {
        Some(RObject::Symbol { .. }) => return Ok(value),
        Some(RObject::String(_)) => value,
        Some(RObject::Altrep(provider)) => {
            let provider = std::rc::Rc::clone(provider);
            heap.check_allocation(1, 16)?;
            if provider.is_empty() {
                return Err(EvalError::Condition(format!(
                    "invalid data of mode '{mode}' (too short)"
                ))
                .into());
            }
            let invalid = EvalError::TypeError("invalid ALTREP representation");
            let scalar = match provider.logical_type() {
                r_core::object::AltrepLogicalType::Integer => {
                    RObject::Integer(vec![provider.elt_int(0).ok_or(invalid)?])
                }
                r_core::object::AltrepLogicalType::Logical => {
                    RObject::Logical(vec![provider.elt_int(0).ok_or(invalid)?])
                }
                r_core::object::AltrepLogicalType::Real => {
                    RObject::Real(vec![provider.elt_real(0).ok_or(invalid)?])
                }
                _ => return Err(invalid.into()),
            };
            let scalar = heap.alloc(scalar);
            coerce_character_storage(heap, interner, scalar)?
        }
        Some(
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::Raw(_),
        ) => {
            if vector_length(heap, value) == Some(0) {
                return Err(EvalError::Condition(format!(
                    "invalid data of mode '{mode}' (too short)"
                ))
                .into());
            }
            let width = match mode {
                "complex" => 16,
                "double" => 8,
                "raw" => 1,
                _ => 4,
            };
            heap.check_allocation(1, width + 8)?;
            let first = subset::extract_element_at(heap, value, 0)?;
            coerce_character(heap, interner, first)?
        }
        None | Some(RObject::Nil | RObject::List(_) | RObject::Pairlist { .. }) => {
            let n = if mode == "pairlist" {
                attributes::names_target_length(heap, value)?
            } else {
                vector_length(heap, value).unwrap_or(0)
            };
            return Err(EvalError::Condition(format!(
                "invalid type/length (symbol/{n}) in vector allocation"
            ))
            .into());
        }
        Some(RObject::Language { .. } | RObject::Expression(_)) => {
            let kind = if mode == "expression" { "list" } else { mode };
            return Err(EvalError::Condition(format!(
                "'{kind}' object cannot be coerced to type 'symbol'"
            ))
            .into());
        }
        _ => {
            return Err(EvalError::Condition(format!(
                "cannot coerce type '{mode}' to vector of type 'symbol'"
            ))
            .into());
        }
    };
    roots.protect(text);
    let Some(RObject::String(values)) = heap.object(text) else {
        return Err(EvalError::TypeError("invalid data of mode 'character' (too short)").into());
    };
    let &name = values.first().ok_or(EvalError::TypeError(
        "invalid data of mode 'character' (too short)",
    ))?;
    let symbol = match interner.string_bytes(name) {
        b"" => return Err(EvalError::TypeError("attempt to use zero-length variable name").into()),
        b"\0NA" => interner.intern_symbol("NA"),
        _ => attributes::install_tag(heap, interner, name, caller_env)?,
    };
    Ok(heap.install_symbol_object(symbol, ValueId::NIL, ValueId::NIL))
}

#[cfg(test)]
mod list_character_tests {
    use super::*;
    use r_core::intern::EncMark;

    #[test]
    fn same_atomic_reuses_unadorned_storage_and_checks_alias_copies() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let value = heap.alloc(RObject::Integer(vec![3, 5]));
        let marker = heap.alloc(RObject::Logical(vec![1]));
        let tagged = copy_with_attrib(&mut heap, &mut names, value, "marker", marker).unwrap();
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert_eq!(same_atomic(&mut heap, value, "integer"), Some(Ok(value)));
        assert!(matches!(
            same_atomic(&mut heap, tagged, "any"),
            Some(Err(RSignal::Error(EvalError::TypeError(
                "memory limit exceeded"
            ))))
        ));
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = Some(before + 8);
        let copy = same_atomic(&mut heap, tagged, "integer").unwrap().unwrap();
        assert_ne!(copy, tagged);
        assert_eq!(heap.payload_bytes(), before + 8);
        assert_eq!(get_attrib(&heap, &names, tagged, "marker"), Some(marker));
        assert_eq!(get_attrib(&heap, &names, copy, "marker"), None);
    }

    #[test]
    fn scalar_expansion_checks_both_caps_before_allocating_elements() {
        let mut heap = Heap::new();
        let compact = r_core::altrep::CompactSeq::int_range(1, 4).unwrap();
        let source = heap.alloc(RObject::Altrep(std::rc::Rc::new(compact)));
        let baseline = heap.live_count();
        heap.limits.node_cap = Some(baseline + 4);
        assert!(scalar_items(&mut heap, source, false).is_err());
        assert_eq!(heap.live_count(), baseline);
        heap.limits.node_cap = Some(baseline + 5);
        let required = heap.payload_bytes() + 4 * (size_of::<i32>() + size_of::<ValueId>());
        heap.limits.memory_cap_bytes = Some(required - 1);
        assert!(scalar_items(&mut heap, source, false).is_err());
        assert_eq!(heap.live_count(), baseline);
        heap.limits.memory_cap_bytes = Some(required);
        assert_eq!(scalar_items(&mut heap, source, false).unwrap().len(), 4);
    }

    #[test]
    fn scalar_strings_reuse_their_exact_handles_with_only_output_space() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let bytes = interner.intern_bytes_marked(&[0xe9, 0xff], EncMark::Bytes);
        let latin = interner.intern_bytes_marked(&[0xe9, 0xff], EncMark::Latin1);
        let long = interner.intern_string(&"x".repeat(4096));
        let na = interner.intern_string("\0NA");
        for id in [bytes, latin, long, na] {
            let scalar = heap.alloc(RObject::String(vec![id]));
            for body in [
                RObject::List(vec![scalar]),
                RObject::Expression(vec![scalar]),
                RObject::Pairlist {
                    car: scalar,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                },
            ] {
                let value = heap.alloc(body);
                let before = heap.payload_bytes();
                heap.limits.memory_cap_bytes = Some(before + 7);
                assert!(matches!(
                    coerce_character(&mut heap, &mut interner, value),
                    Err(RSignal::Error(EvalError::TypeError(
                        "memory limit exceeded"
                    )))
                ));
                assert_eq!(heap.payload_bytes(), before);
                heap.limits.memory_cap_bytes = Some(before + 8);
                let output = coerce_character(&mut heap, &mut interner, value).unwrap();
                assert!(
                    matches!(heap.object(output),Some(RObject::String(v)) if v.as_slice()==[id])
                );
                assert_eq!(heap.payload_bytes(), before + 8);
                heap.limits.memory_cap_bytes = None;
            }
        }
    }
}
