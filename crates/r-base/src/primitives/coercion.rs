use super::*;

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
    let out: Vec<i32> = match heap.object(value) {
        Some(RObject::Logical(values)) => values.clone(),
        Some(RObject::Integer(values)) => values.clone(),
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
                "TRUE" | "T" | "true" => 1,
                "FALSE" | "F" | "false" => 0,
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
        Some(RObject::List(items)) => {
            let items = items.clone();
            let mut res = Vec::with_capacity(items.len());
            for item in items {
                let coerced = coerce_logical(heap, interner, item)?;
                match heap.object(coerced) {
                    Some(RObject::Logical(v)) if v.len() == 1 => res.push(v[0]),
                    _ => {
                        return Err(EvalError::Condition(
                            "'list' object cannot be coerced to type 'logical'".to_string(),
                        )
                        .into());
                    }
                }
            }
            res
        }
        _ => return Err(EvalError::TypeError("cannot coerce to logical").into()),
    };
    Ok(heap.alloc(RObject::Logical(out)))
}

/// One element of GNU's list/pairlist character coercion: length-one
/// atomics coerce through the ordinary scalar lattice, while everything
/// else contributes its one-line deparsed object representation.
fn list_character_element_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<String, RSignal> {
    // GNU's elementwise lattice exactly as coerce.c arranges — character
    // elements coerce elementwise at any length exactly as the identity
    // conversion arranges, while the converting types answer their
    // scalar only when a single unnamed element carries nothing the
    // conversion would drop, every other shape deparsing whole.
    let scalar_atomic = if matches!(heap.object(value), Some(RObject::String(_))) {
        vector_length(heap, value) == Some(1)
    } else {
        matches!(
            heap.object(value),
            Some(
                RObject::Integer(_)
                    | RObject::Logical(_)
                    | RObject::Real(_)
                    | RObject::Complex(_)
                    | RObject::Raw(_)
            )
        ) && vector_length(heap, value) == Some(1)
            && get_attrib(heap, interner, value, "names").is_none()
    };
    if scalar_atomic {
        let coerced = coerce_character(heap, interner, value)?;
        if let Some(RObject::String(values)) = heap.object(coerced)
            && let Some(first) = values.first()
        {
            return Ok(interner.string_text(*first).to_string());
        }
    }
    Ok(r_core::print::deparse(heap, interner, value)
        .lines()
        .next()
        .unwrap_or("")
        .to_string())
}

/// GNU's character coercion — integers and logicals render as decimal and
/// TRUE/FALSE exactly as paste does, real NA becomes the sentinel.
pub fn coerce_character(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    // GNU's expression lattice exactly as coerce.c arranges — each
    // element of the expression deparsing whole exactly as
    // as.character(<expression>) arranges.
    if let Some(RObject::Expression(items)) = heap.object(value).cloned() {
        let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
        for item in items {
            let text = r_core::print::deparse(heap, interner, item);
            out.push(interner.intern_string(&text));
        }
        return Ok(heap.alloc(RObject::String(out)));
    }
    // GNU's language lattice exactly — calls coercing elementwise exactly
    // as as.character arranges, every element deparsing exactly as the
    // string arrangement arranges.
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(value).cloned() {
        let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
        // GNU's head quirk exactly: the call head deparses without the
        // non-syntactic-symbol backticks the argument positions carry.
        let head_text = match heap.object(car) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => r_core::print::deparse(heap, interner, car),
        };
        out.push(interner.intern_string(&head_text));
        let mut cursor = cdr;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr: next, .. }) => {
                    out.push(interner.intern_string(&r_core::print::deparse(heap, interner, *car)));
                    cursor = *next;
                }
                _ => break,
            }
        }
        return Ok(heap.alloc(RObject::String(out)));
    }
    // Pairlists coerce one top-level cell at a time exactly as GNU's
    // vectorizable-list lattice: scalar atoms render as scalars, while
    // multi-element or non-atomic payloads contribute their deparsed form.
    if matches!(heap.object(value), Some(RObject::Pairlist { .. })) {
        let mut cells = Vec::new();
        let mut cursor = value;
        for _ in 0..100_000 {
            if cursor == ValueId::NIL {
                break;
            }
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr: next, .. }) => {
                    cells.push(*car);
                    cursor = *next;
                }
                _ => break,
            }
        }
        let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
        for cell in cells {
            let text = list_character_element_text(heap, interner, cell)?;
            out.push(interner.intern_string(&text));
        }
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
    // Factor-classed input coerces through its level labels exactly as
    // as.character.factor — the integer codes index the levels, missing
    // codes yielding NA.
    if is_factor(heap, interner, value)
        && let Some(levels_id) = get_attrib(heap, interner, value, "levels")
    {
        let levels = string_vec(heap, interner, levels_id);
        if let Some(RObject::Integer(codes)) = heap.object(value) {
            let out: Vec<r_core::intern::InternedStr> = codes
                .iter()
                .map(|&code| {
                    if code == r_core::object::NA_INTEGER
                        || code < 1
                        || code as usize > levels.len()
                    {
                        interner.intern_string("\0NA")
                    } else {
                        interner.intern_string(&levels[(code - 1) as usize])
                    }
                })
                .collect();
            return Ok(heap.alloc(RObject::String(out)));
        }
    }
    // Symbols coerce to their print name exactly as as.character of a
    // name object does in GNU.
    if let Some(RObject::Symbol { name, .. }) = heap.object(value) {
        let text = interner.symbol_name(*name).to_string();
        return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])));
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
    // factor input decodes through its levels first — as.character(factor)
    // yields the labels exactly as GNU.
    let factor_classed = get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "factor"))
            }
            _ => None,
        })
        .unwrap_or(false);
    if factor_classed && let Some(RObject::Integer(codes)) = heap.object(value) {
        let levels = get_attrib(heap, interner, value, "levels")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(vals)) => Some(vals.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let out: Vec<r_core::intern::InternedStr> = codes
            .iter()
            .map(|&code| {
                if code == r_core::object::NA_INTEGER {
                    interner.intern_string("\0NA")
                } else {
                    levels
                        .get((code - 1).max(0) as usize)
                        .copied()
                        .unwrap_or_else(|| interner.intern_string(""))
                }
            })
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
    }
    // Complex input renders elementwise exactly as as.character of a
    // complex vector — the same formatting print uses.
    if let Some(RObject::Complex(values)) = heap.object(value) {
        let out: Vec<r_core::intern::InternedStr> = values
            .iter()
            .map(|&z| interner.intern_string(&r_core::print::format_complex(z)))
            .collect();
        return Ok(heap.alloc(RObject::String(out)));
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
        Some(RObject::Real(values)) => {
            let out_dec =
                lookup_option(heap, interner, "OutDec").and_then(|opt| match heap.object(opt) {
                    Some(RObject::String(s)) if !s.is_empty() => {
                        let text = interner.string_text(s[0]);
                        (!text.is_empty() && text != ".").then(|| text.to_string())
                    }
                    _ => None,
                });
            values
                .iter()
                .map(|&v| {
                    if v.to_bits() == r_core::object::NA_REAL_BITS {
                        interner.intern_string("\0NA")
                    } else {
                        // GNU pins R_print.digits to DBL_DIG around
                        // StringFromReal exactly as coerce.c — as.character
                        // renders 15 significant digits regardless of
                        // options("digits"), honoring OutDec.
                        let mut text = r_core::print::format_real_scalar_d(v, 15);
                        if let Some(ref dec) = out_dec {
                            text = text.replace('.', dec);
                        }
                        interner.intern_string(&text)
                    }
                })
                .collect()
        }
        // Raw renders as hex pairs exactly as GNU's as.character.raw.
        Some(RObject::Raw(values)) => values
            .iter()
            .map(|&v| interner.intern_string(&format!("{v:02x}")))
            .collect(),
        // GNU's list coercion exactly — one output string per top-level
        // element: length-one atomics render as scalars while larger or
        // nested payloads contribute their deparsed object representation.
        Some(RObject::List(items)) => {
            let mut gathered: Vec<r_core::intern::InternedStr> = Vec::new();
            for item in items.clone() {
                let text = list_character_element_text(heap, interner, item)?;
                gathered.push(interner.intern_string(&text));
            }
            return Ok(heap.alloc(RObject::String(gathered)));
        }
        _ => Vec::new(),
    };
    Ok(heap.alloc(RObject::String(out)))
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
    const WARN_NA: u32 = 1;
    const WARN_INT_NA: u32 = 2;
    const WARN_IMAG: u32 = 4;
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
    let out: Vec<i32> = match heap.object(value) {
        Some(RObject::Integer(values)) => values.clone(),
        Some(RObject::Logical(values)) => values.clone(),
        Some(RObject::Real(values)) => values
            .iter()
            .map(|v| double_to_int(*v, &mut warn))
            .collect(),
        Some(RObject::String(values)) => values
            .iter()
            .map(|v| {
                let text = interner.string_text(*v);
                if text == "\0NA" || text.trim().is_empty() {
                    r_core::object::NA_INTEGER
                } else {
                    match parse_gnu_double(text) {
                        Some(x) if !x.is_nan() => double_to_int(x, &mut warn),
                        _ => {
                            warn |= WARN_NA;
                            r_core::object::NA_INTEGER
                        }
                    }
                }
            })
            .collect(),
        Some(RObject::Raw(values)) => values.iter().map(|v| *v as i32).collect(),
        // Complex drops the imaginary part exactly as GNU's coercion —
        // the warning fires for every nonzero imaginary component while
        // the real payload still converts.
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|z| {
                if z.r.is_nan() || z.i.is_nan() {
                    return r_core::object::NA_INTEGER;
                }
                if z.r >= 2147483648.0 || z.r <= -2147483648.0 {
                    warn |= WARN_INT_NA;
                    return r_core::object::NA_INTEGER;
                }
                if z.i != 0.0 {
                    warn |= WARN_IMAG;
                }
                z.r.trunc() as i32
            })
            .collect(),
        _ => Vec::new(),
    };
    // CoercionWarning's emission order exactly: the plain coercion warning
    // first, integer-range second, imaginary parts last.
    if warn & WARN_NA != 0 {
        crate::primitives::conditions::signal_warning(
            heap,
            interner,
            "NAs introduced by coercion",
            caller_env,
        )?;
    }
    if warn & WARN_INT_NA != 0 {
        crate::primitives::conditions::signal_warning(
            heap,
            interner,
            "NAs introduced by coercion to integer range",
            caller_env,
        )?;
    }
    if warn & WARN_IMAG != 0 {
        crate::primitives::conditions::signal_warning(
            heap,
            interner,
            "imaginary parts discarded in coercion",
            caller_env,
        )?;
    }
    Ok(heap.alloc(RObject::Integer(out)))
}

/// as.numeric/as.double coercion — the real lattice exactly as GNU: logical
/// and integer lift directly, strings parse with NA fallback.
pub fn coerce_real(heap: &mut Heap, interner: &mut SymbolInterner, value: ValueId) -> EvalResult {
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
                let text = interner.string_text(*v);
                if text == "\0NA" {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    parse_gnu_double(text)
                        .unwrap_or_else(|| f64::from_bits(r_core::object::NA_REAL_BITS))
                }
            })
            .collect(),
        Some(RObject::Raw(values)) => values.iter().map(|v| *v as f64).collect(),
        Some(RObject::Complex(values)) => values
            .iter()
            .map(|z| {
                if z.r.to_bits() == r_core::object::NA_REAL_BITS
                    || z.i.to_bits() == r_core::object::NA_REAL_BITS
                {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    z.r
                }
            })
            .collect(),
        // GNU's list coercion exactly — elements convert one by one
        // through the same lattice exactly as as.double arranges.
        Some(RObject::List(items)) => {
            let mut gathered = Vec::new();
            for item in items.clone() {
                let entries = coerce_real(heap, interner, item)?;
                if let Some(RObject::Real(vals)) = heap.object(entries) {
                    gathered.extend(vals.iter());
                }
            }
            return Ok(heap.alloc(RObject::Real(gathered)));
        }
        _ => Vec::new(),
    };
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

pub(super) fn as_list_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // Language and pairlist chains flatten to their node cars with
    // names carried from the tags exactly as GNU's as.list; lists
    // pass through and atomic vectors become element lists.
    let v = operands[0];
    let mut items: Vec<ValueId> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut is_chain = false;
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
                    names.push(interner.symbol_name(*name).to_string());
                } else {
                    names.push(String::new());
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
        let all_empty = names.iter().all(|n| n.is_empty());
        if !all_empty {
            let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
            let names_obj = heap.alloc(RObject::String(interned));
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
    if let Some(RObject::Primitive(builtin)) = heap.object(v).cloned() {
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
            let cloned: Vec<ValueId> = items.clone();
            let result = heap.alloc(RObject::List(cloned));
            if let Some(names_id) = get_attrib(heap, interner, v, "names") {
                return copy_with_attrib(heap, interner, result, "names", names_id)
                    .map_err(Into::into);
            }
            Ok(result)
        }
        _ => {
            let len = vector_length(heap, v).unwrap_or(0);
            let mut out = Vec::new();
            for i in 0..len {
                let idx = heap.alloc(RObject::Real(vec![(i + 1) as f64]));
                let inner = heap.alloc(RObject::Pairlist {
                    car: idx,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let call_args = heap.alloc(RObject::Pairlist {
                    car: v,
                    cdr: inner,
                    tag: ValueId::NIL,
                });
                if let Ok(elem) = extract_primitive(heap, interner, call_args, caller_env) {
                    // Classed vectors preserve their class on each
                    // element exactly as GNU's extraction arranges.
                    let elem = match get_attrib(heap, interner, v, "class") {
                        Some(class_id) if class_id != ValueId::NIL => {
                            copy_with_attrib(heap, interner, elem, "class", class_id)
                                .unwrap_or(elem)
                        }
                        _ => elem,
                    };
                    out.push(elem);
                }
            }
            let result = heap.alloc(RObject::List(out));
            // Element names ride the list exactly as GNU — the
            // vector's names attribute transfers positionally.
            if let Some(names_id) = get_attrib(heap, interner, v, "names") {
                return copy_with_attrib(heap, interner, result, "names", names_id)
                    .map_err(Into::into);
            }
            Ok(result)
        }
    }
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
    // as.vector strips every attribute — the bare vector remains.
    // The optional mode argument coerces exactly as GNU.
    let raw = raw_args(heap, probe.promised_args);
    let first = eval(heap, interner, raw[0], caller_env)?;
    let first = force_if_promise(heap, interner, first)?;
    let stripped = match heap.object(first) {
        Some(RObject::Nil) | None => ValueId::NIL,
        Some(object) => heap.alloc(object.clone()),
    };
    if let Some(mode_expr) = raw.get(1).copied() {
        let evaluated = eval(heap, interner, mode_expr, caller_env)?;
        let mode_v = force_if_promise(heap, interner, evaluated)?;
        if let Some(mode) = string_operand(heap, interner, mode_v) {
            if mode == "logical" {
                return coerce_logical(heap, interner, stripped);
            }
            if mode == "character" {
                return coerce_character(heap, interner, stripped);
            }
            if mode == "expression" {
                if let Some(RObject::Expression(items)) = heap.object(stripped) {
                    let items = items.clone();
                    return Ok(heap.alloc(RObject::Expression(items)));
                }
                if let Some(RObject::List(items)) = heap.object(stripped) {
                    let items = items.clone();
                    return Ok(heap.alloc(RObject::Expression(items)));
                }
                let len = vector_length(heap, stripped).unwrap_or(0);
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    let item = match heap.object(stripped) {
                        Some(RObject::Logical(values)) => {
                            heap.alloc(RObject::Logical(vec![values[i]]))
                        }
                        Some(RObject::Integer(values)) => {
                            heap.alloc(RObject::Integer(vec![values[i]]))
                        }
                        Some(RObject::Real(values)) => heap.alloc(RObject::Real(vec![values[i]])),
                        Some(RObject::Complex(values)) => {
                            heap.alloc(RObject::Complex(vec![values[i]]))
                        }
                        Some(RObject::String(values)) => {
                            heap.alloc(RObject::String(vec![values[i]]))
                        }
                        Some(RObject::Raw(values)) => heap.alloc(RObject::Raw(vec![values[i]])),
                        // GNU's non-atomic payloads enter the expression as
                        // their whole object exactly as as.expression arranges.
                        _ => stripped,
                    };
                    out.push(item);
                    if matches!(
                        heap.object(stripped),
                        Some(
                            RObject::Language { .. }
                                | RObject::Symbol { .. }
                                | RObject::Closure { .. }
                                | RObject::Primitive(_)
                                | RObject::Environment { .. }
                        )
                    ) {
                        break;
                    }
                }
                return Ok(heap.alloc(RObject::Expression(out)));
            }
            if mode == "list" {
                let type_name = match heap.object(first) {
                    Some(RObject::Closure { .. }) => Some("closure"),
                    Some(RObject::Primitive(_)) => Some("builtin"),
                    Some(RObject::Environment { .. }) => Some("environment"),
                    _ => None,
                };
                if let Some(type_name) = type_name {
                    return Err(EvalError::Condition(format!(
                        "cannot coerce type '{type_name}' to vector of type 'list'"
                    ))
                    .into());
                }
                // as_list_builtin expects the primitive's unevaluated argument
                // lattice. A pre-forced promise carries the already evaluated
                // value transparently, preventing language objects from being
                // invoked while letting the shared conversion lattice answer.
                let cell = heap.alloc(RObject::Promise {
                    expr: first,
                    env: caller_env,
                    value: first,
                });
                let node = heap.alloc(RObject::Pairlist {
                    car: cell,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                return as_list_builtin(heap, interner, node, caller_env);
            }
        }
    }
    Ok(stripped)
}

pub(super) fn as_raw_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "as.raw", args, caller_env)?;
    if let Some(dispatched) = probe.dispatched {
        return Ok(dispatched);
    }
    let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
    if let Some(dispatched) = s4::dispatch_primitive(
        heap,
        interner,
        AS_RAW,
        operands[0],
        probe.promised_args,
        caller_env,
    )? {
        return Ok(dispatched);
    }
    let out: Vec<u8> = match heap.object(operands[0]) {
        Some(RObject::Real(vals)) => vals
            .iter()
            .map(|v| {
                if v.is_nan() || *v < 0.0 || *v > 255.0 {
                    0u8
                } else {
                    *v as u8
                }
            })
            .collect(),
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER || !(0..=255).contains(&v) {
                    0u8
                } else {
                    v as u8
                }
            })
            .collect(),
        Some(RObject::Raw(vals)) => vals.clone(),
        Some(RObject::Complex(vals)) => vals
            .iter()
            .map(|z| {
                if z.r.is_nan() || z.r < 0.0 || z.r > 255.0 {
                    0u8
                } else {
                    z.r as u8
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(heap.alloc(RObject::Raw(out)))
}
